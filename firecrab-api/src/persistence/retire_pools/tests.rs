use std::path::Path;

use rusqlite::Connection;
use tempfile::tempdir;

use crate::model::{VmPurpose, VmState};
use crate::persistence::Store;

fn old_store(path: &Path) -> Connection {
    let db = Connection::open(path).unwrap();
    db.execute_batch(include_str!("0.5.3.sql")).unwrap();
    db
}

fn count(db: &Connection, query: &str) -> i64 {
    db.query_row(query, [], |row| row.get(0)).unwrap()
}

// Later upgrades add columns. The ones that the old store had must keep their values.
fn changed(db: &Connection, copy: &str, table: &str) -> i64 {
    let columns: String = db
        .query_row(
            "SELECT group_concat(name) FROM pragma_table_info(?1)",
            [copy],
            |row| row.get(0),
        )
        .unwrap();
    count(
        db,
        &format!(
            "SELECT COUNT(*) FROM (SELECT {columns} FROM {copy} EXCEPT SELECT {columns} FROM {table})"
        ),
    )
}

#[test]
fn opening_the_old_store_only_changes_the_purpose_of_its_members() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.db");
    let db = old_store(&path);
    db.execute_batch(
        "CREATE TEMP TABLE original AS SELECT * FROM vms;
         UPDATE original SET purpose = 'instance';
         CREATE TEMP TABLE addresses AS SELECT * FROM network_leases;",
    )
    .unwrap();
    for _ in 0..2 {
        let store = Store::open(&path).unwrap();
        let vms = store.load_all().unwrap();
        assert_eq!(vms.len(), 4);
        for vm in vms.values() {
            assert_eq!(vm.purpose, VmPurpose::Instance);
            assert!(store.is_user_vm(vm).unwrap());
            assert!(store.active_lease(vm.id).unwrap().is_some());
        }
        assert_eq!(changed(&db, "original", "vms"), 0);
        assert_eq!(changed(&db, "addresses", "network_leases"), 0);
        assert_eq!(
            count(
                &db,
                "SELECT COUNT(*) FROM sqlite_schema WHERE name GLOB 'vm_pool*'"
            ),
            0
        );
    }
}

#[test]
fn a_stopped_member_without_membership_tables_is_kept_and_other_purposes_are_unchanged() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.db");
    let store = Store::open(&path).unwrap();
    let mut vm = crate::handlers::vms::test_support::record("offline", uuid::Uuid::new_v4());
    vm.state = VmState::Stopped;
    store.insert(&vm).unwrap();
    store
        .lock()
        .execute("UPDATE vms SET purpose = 'pool'", [])
        .unwrap();
    let mut queue = crate::handlers::vms::test_support::record("engine", uuid::Uuid::new_v4());
    queue.purpose = VmPurpose::Queue;
    store.insert(&queue).unwrap();
    drop(store);
    let vms = Store::open(&path).unwrap().load_all().unwrap();
    assert_eq!(vms[&vm.id], vm);
    assert_eq!(vms[&queue.id], queue);
}

#[test]
fn a_failure_after_dropping_leases_rolls_back_data_tables_and_indexes() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("state.db");
    let db = old_store(&path);
    db.execute_batch(
        "ALTER TABLE vm_pool_members RENAME TO members;
         CREATE VIEW vm_pool_members AS SELECT * FROM members;",
    )
    .unwrap();
    assert!(Store::open(&path).is_err());
    assert_eq!(
        count(&db, "SELECT COUNT(*) FROM vms WHERE purpose = 'pool'"),
        4
    );
    assert_eq!(count(&db, "SELECT COUNT(*) FROM vm_pool_leases"), 2);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM vm_pool_members"), 4);
    assert_eq!(count(&db, "SELECT COUNT(*) FROM vm_pools"), 1);
    assert_eq!(
        count(
            &db,
            "SELECT COUNT(*) FROM sqlite_schema WHERE name GLOB 'vm_pool_leases_*'"
        ),
        2
    );
    db.execute_batch(
        "DROP VIEW vm_pool_members;
         ALTER TABLE members RENAME TO vm_pool_members;",
    )
    .unwrap();
    assert_eq!(Store::open(&path).unwrap().load_all().unwrap().len(), 4);
}
