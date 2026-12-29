use super::{Connection, PersistenceError, Store};

pub(super) fn migrate(conn: &Connection) -> Result<(), PersistenceError> {
    for column in ["kernel", "kernel_next", "kernel_refused"] {
        if !conn
            .prepare("SELECT 1 FROM pragma_table_info('vms') WHERE name = ?1")?
            .exists([column])?
        {
            conn.execute(&format!("ALTER TABLE vms ADD COLUMN {column} TEXT"), [])?;
        }
    }
    conn.execute(
        "CREATE TABLE IF NOT EXISTS kernel_settings (
        key TEXT PRIMARY KEY, value INTEGER NOT NULL CHECK(value IN (0, 1))
    ) STRICT",
        [],
    )?;
    Ok(())
}

impl Store {
    pub(crate) fn kernel_auto_update(&self) -> Result<bool, PersistenceError> {
        Ok(self.lock().query_row(
            "SELECT COALESCE((SELECT value FROM kernel_settings WHERE key='kernels.auto_update'), 1)",
            [], |row| row.get(0),
        )?)
    }

    pub(crate) fn set_kernel_auto_update(&self, enabled: bool) -> Result<(), PersistenceError> {
        self.lock().execute(
            "INSERT INTO kernel_settings VALUES ('kernels.auto_update', ?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [enabled],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::KernelRefusal;
    use uuid::Uuid;

    // Keep the schema and column order used by 0.5.3 independent of future migrations.
    const CREATE_TABLE_SQL: &str = "CREATE TABLE IF NOT EXISTS vms (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    state TEXT NOT NULL,
    template TEXT NOT NULL,
    template_version TEXT NOT NULL,
    template_kernel_sha256 TEXT NOT NULL,
    template_rootfs_sha256 TEXT NOT NULL,
    template_boot_args_sha256 TEXT NOT NULL,
    cpu INTEGER NOT NULL,
    ram INTEGER NOT NULL,
    disk_gb INTEGER NOT NULL DEFAULT 2,
    egress_policy TEXT NOT NULL DEFAULT 'internet',
    micro_network_id TEXT,
    storage_root TEXT NOT NULL DEFAULT 'default',
    disk_generation TEXT,
    last_runtime_id TEXT,
    purpose TEXT NOT NULL DEFAULT 'instance',
    env TEXT NOT NULL DEFAULT '{}',
    security_group_id TEXT
) STRICT";
    const SELECT_ALL_SQL: &str = "SELECT id, name, state, template, template_version, \
    template_kernel_sha256, template_rootfs_sha256, template_boot_args_sha256, cpu, ram, disk_gb, \
    egress_policy, micro_network_id, storage_root, disk_generation, last_runtime_id, purpose, env, security_group_id FROM vms";
    #[test]
    fn a_053_store_upgrades_and_the_old_service_can_still_boot_the_image() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let id = Uuid::new_v4();
        let old = Connection::open(&db).unwrap();
        old.execute(CREATE_TABLE_SQL, []).unwrap();
        old.execute(
            "INSERT INTO vms (id, name, state, template, template_version,
            template_kernel_sha256, template_rootfs_sha256, template_boot_args_sha256,
            cpu, ram, micro_network_id) VALUES (?1, 'dev', 'stopped', 'base', 'v1',
            'original', 'disk', 'args', 1, 512, ?2)",
            [id.to_string(), Uuid::new_v4().to_string()],
        )
        .unwrap();
        drop(old);
        let store = Store::open(&db).unwrap();
        let mut vm = store.load_all().unwrap().remove(&id).unwrap();
        assert!(store.kernel_auto_update().unwrap());
        assert_eq!(
            (&vm.kernel, &vm.kernel_next, &vm.kernel_refused),
            (&None, &None, &None)
        );
        vm.kernel = Some("7.4".into());
        vm.kernel_next = Some("7.4.1".into());
        vm.kernel_refused = Some(KernelRefusal {
            version: "7.4.2".into(),
            reason: "guest_ended".into(),
            at_ms: 1,
            runtime_id: Uuid::new_v4(),
        });
        store.update(&vm).unwrap();
        store.set_kernel_auto_update(false).unwrap();
        drop(store);
        let old = Connection::open(&db).unwrap();
        old.execute(CREATE_TABLE_SQL, []).unwrap();
        old.query_row(SELECT_ALL_SQL, [], |row| {
            assert_eq!(row.as_ref().column_count(), 19);
            assert_eq!(row.get::<_, String>(3)?, "base");
            assert_eq!(row.get::<_, String>(4)?, "v1");
            assert_eq!(row.get::<_, String>(5)?, "original");
            Ok(())
        })
        .unwrap();
        old.execute("UPDATE vms SET ram = 768 WHERE id = ?1", [id.to_string()])
            .unwrap();
        drop(old);
        vm.ram = 768;
        let store = Store::open(&db).unwrap();
        assert_eq!(store.load_all().unwrap()[&id], vm);
        assert!(!store.kernel_auto_update().unwrap());
        store.set_kernel_auto_update(true).unwrap();
        assert!(store.kernel_auto_update().unwrap());
    }
}
