use super::*;
use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
use std::sync::Arc;

fn setup(mock: &Mock, store: Store) -> Session {
    let mut s = Session::new(Arc::new(mock.clone()), Jobs::Inline, Words::EN);
    s.restore_selection(&store);
    let _ = s.refresh();
    let _ = s.watch_networks("1", Instant::now());
    s
}

#[test]
fn each_network_is_used_once_and_the_last_one_can_only_be_replaced() {
    let mut s = setup(&Mock::sample(), Store::sample());
    let id = "1";
    let _ = s.remove_network(id, "n1");
    assert!(!s.pending_edit(id));
    let mut f = s.network_form(id, None).unwrap();
    f.network = "n1".into();
    assert!(s.network_problem(id, &f).is_some());
    f.network = "n2".into();
    for ip in ["127.0.0.1", "::1", "10.20.0.0", "10.20.0.1", "10.20.0.255"] {
        f.address = ip.into();
        assert!(s.network_problem(id, &f).is_some(), "{ip}");
    }
    f.address = "10.20.0.5".into();
    assert!(s.network_problem(id, &f).is_none());
    let _ = s.save_network(id, f);
    let _ = s.remove_network(id, "n1");
    let rows = s.network_view(s.vm(id).unwrap()).rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, "n2");
    assert_eq!(rows[0].address, "10.20.0.5");
    assert!(rows[0].pending);
    assert_eq!(s.vm(id).unwrap().micro_network_id, "n1");
    let _ = s.restart_edit(id);
    assert_eq!(s.vm(id).unwrap().micro_network_id, "n2");
    assert!(!s.pending_edit(id));
}

#[test]
fn one_restart_applies_only_the_requested_fields_even_after_reopening_the_app() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::at(file.clone()));
    let mut edit = s.network_form("1", Some("n1")).unwrap();
    edit.internet = false;
    let _ = s.save_network("1", edit);
    let mut form = s.draft(s.vm("1").unwrap());
    form.cpu = 8;
    let _ = s.save_edit(form);
    let mut add = s.network_form("1", None).unwrap();
    add.network = "n2".into();
    add.internet = false;
    let _ = s.save_network("1", add);
    drop(s);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.contains("n2") && !text.contains("lab") && !text.contains("172.31."));
    {
        let mut guard = mock.state.lock().unwrap();
        let vm = &mut guard.as_mut().unwrap().vms[0];
        vm.networks.as_mut().unwrap()[0].ipv4 = Some("172.31.240.27".into());
        vm.ram = 2048;
    }
    let mut s = setup(&mock, Store::at(file));
    let change = super::super::edit::Change {
        wish: s.edits.pending["1"].clone(),
        restart: true,
        ..Default::default()
    };
    assert_eq!(
        change.args("1"),
        [
            "vm",
            "update",
            "1",
            "--cpu",
            "8",
            "--network",
            "n1,internet=off",
            "--network",
            "n2,internet=off",
            "--restart"
        ]
    );
    let _ = s.restart_edit("1");
    let vm = s.vm("1").unwrap();
    assert_eq!((vm.cpu, vm.ram), (8, 2048));
    let rows = s.network_view(vm).rows;
    assert_eq!(rows[0].address, "172.31.240.27");
    assert_eq!(rows.len(), 2);
    assert!(!rows[0].internet && !rows[1].internet);
}

#[test]
fn stopped_networks_apply_now_and_a_new_network_only_needs_a_name() {
    let mut s = setup(&Mock::sample(), Store::sample());
    let mut f = s.network_form("2", None).unwrap();
    f.network = String::new();
    f.name = "bench".into();
    let _ = s.save_network("2", f);
    let rows = s.network_view(s.vm("2").unwrap()).rows;
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].name, "bench");
    assert!(!s.pending_edit("2"));
}

#[test]
fn a_missing_network_can_be_undone_and_locked_or_legacy_sandboxes_have_no_controls() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let f = s.network_form("1", None).unwrap();
    let _ = s.save_network("1", f);
    s.networks.list.retain(|n| n.id == "n1");
    assert!(s.network_view(s.vm("1").unwrap()).error.is_some());
    s.undo_edit("1");
    assert!(s.network_view(s.vm("1").unwrap()).error.is_none());
    for kind in ["setup", "stack", "firecrab", "future", "old"] {
        {
            let mut guard = mock.state.lock().unwrap();
            let vm = &mut guard.as_mut().unwrap().vms[0];
            vm.network_lock = Some(Lock {
                kind: kind.into(),
                name: Some("web".into()),
            });
            vm.guest_ipv4 = Some("172.31.240.15".into());
            if kind == "old" {
                vm.network_lock = None;
                vm.networks = None;
                vm.max_networks = None;
            }
        }
        let _ = s.refresh();
        let view = s.network_view(s.vm("1").unwrap());
        assert_eq!(view.rows.len(), 1);
        assert!(!view.editable && !view.add);
        assert!(
            view.error
                .as_ref()
                .is_some_and(|e| e.contains("172.31.240.15"))
        );
        if kind == "stack" {
            assert!(view.reason.unwrap().contains("web"));
        }
        assert!(s.network_form("1", None).is_none());
    }
}

#[test]
fn an_offline_network_is_dim_even_if_the_sandbox_allows_internet_and_four_is_the_limit() {
    let mut s = setup(&Mock::sample(), Store::sample());
    for id in ["n2", "n3", "n4"] {
        let mut f = s.network_form("1", None).unwrap();
        f.network = id.into();
        f.internet = true;
        let _ = s.save_network("1", f);
    }
    let view = s.network_view(s.vm("1").unwrap());
    assert!(!view.add);
    assert_eq!(view.rows.len(), 4);
    assert!(view.rows[2].offline && !view.rows[2].internet);
    assert!(s.network_form("1", None).is_none());
}
