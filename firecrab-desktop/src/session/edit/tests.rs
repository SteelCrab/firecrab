use super::*;
use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
use std::sync::Arc;

fn setup(mock: &Mock, store: Store) -> Session {
    let mut s = Session::new(Arc::new(mock.clone()), Jobs::Inline, Words::EN);
    s.restore_selection(&store);
    let _ = s.refresh();
    let _ = s.load_limits();
    s
}

#[test]
fn a_late_limit_keeps_previous_numbers_but_blocks_new_values_above_it() {
    let mut s = setup(&Mock::sample(), Store::sample());
    let mut draft = s.draft(s.vm("1").unwrap());
    draft.name = "renamed".into();
    s.edited(Reply::Limits(Some(Resources {
        cpu: 2,
        memory_mib: 1024,
        disk_gib: 10,
    })));
    assert!(s.can_save_edit(&draft));
    draft.cpu = 3;
    assert!(!s.can_save_edit(&draft));
    draft.cpu = 2;
    draft.ram = 768;
    assert!(s.can_save_edit(&draft));
    draft.ram = 769;
    assert!(!s.can_save_edit(&draft));
}

#[test]
fn editing_only_cpu_keeps_the_exact_memory_from_an_older_host() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].ram = 8000;
    let s = setup(&mock, Store::sample());
    let mut d = s.draft(s.vm("1").unwrap());
    d.cpu = 3;
    assert!(s.can_save_edit(&d));
    let mut wish = Wish::default();
    d.merge(s.vm("1").unwrap(), &mut wish);
    assert_eq!(wish.ram, None);
}

#[test]
fn invalid_and_unchanged_values_do_nothing() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let mut d = s.draft(s.vm("1").unwrap());
    assert!(!s.can_save_edit(&d));
    for name in ["", "-bad", "legacy", "x y"] {
        d.name = name.into();
        assert!(!s.can_save_edit(&d));
        assert!(s.edit_problem(&d).is_some());
    }
    d.name = "ok".into();
    for (field, value) in [
        (Field::Ram, 8192),
        (Field::Disk, 8),
        (Field::Disk, 128),
        (Field::Cpu, 0),
    ] {
        let mut other = d.clone();
        other.set(field, value);
        let _ = s.save_edit(other);
        assert_eq!(s.vm("1").unwrap().name, "dev");
    }
}

#[test]
fn stopped_applies_directly_running_renames_only_and_undo_keeps_the_name() {
    let mut s = setup(&Mock::sample(), Store::sample());
    for id in ["1", "2"] {
        let mut d = s.draft(s.vm(id).unwrap());
        d.name = format!("new-{id}");
        d.cpu = 2;
        let _ = s.save_edit(d);
        let vm = s.vm(id).unwrap();
        assert_eq!(vm.name, format!("new-{id}"));
        assert_eq!(vm.cpu, if id == "1" { 4 } else { 2 });
        assert_eq!(s.draft(vm).cpu, 2);
        assert_eq!(s.pending_edit(id), id == "1");
    }
    s.undo_edit("1");
    let vm = s.vm("1").unwrap();
    assert_eq!(s.draft(vm).cpu, 4);
    assert_eq!(vm.name, "new-1");
}

#[test]
fn only_changed_fields_survive_relaunch_and_apply_when_stopped() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::at(file.clone()));
    let mut d = s.draft(s.vm("1").unwrap());
    d.cpu = 2;
    let _ = s.save_edit(d);
    drop(s);
    let data = std::fs::read_to_string(&file).unwrap();
    for word in ["ram", "dev", "env", "disk"] {
        assert!(!data.contains(word));
    }
    let mut s = setup(&mock, Store::at(file.clone()));
    assert_eq!(s.draft(s.vm("1").unwrap()).cpu, 2);
    {
        let mut guard = mock.state.lock().unwrap();
        let vm = &mut guard.as_mut().unwrap().vms[0];
        vm.ram = 12288;
        vm.state = VmState::Stopped;
    }
    let _ = s.refresh();
    let vm = s.vm("1").unwrap();
    assert_eq!((vm.cpu, vm.ram, vm.state), (2, 12288, VmState::Stopped));
    assert!(!setup(&mock, Store::at(file)).pending_edit("1"));
}

#[test]
fn restart_applies_the_combined_wish_and_failure_keeps_it() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    for (field, value) in [(Field::Disk, 64), (Field::Cpu, 8)] {
        let mut d = s.draft(s.vm("1").unwrap());
        d.set(field, value);
        let _ = s.save_edit(d);
    }
    *mock.failure.lock().unwrap() = Some("unavailable".into());
    let _ = s.restart_edit("1");
    assert!(s.pending_edit("1"));
    assert_eq!(s.edit_error("1"), Some("unavailable"));
    assert_eq!(s.vm("1").unwrap().cpu, 4);
    *mock.failure.lock().unwrap() = None;
    let _ = s.restart_edit("1");
    let vm = s.vm("1").unwrap();
    assert_eq!((vm.cpu, vm.disk_gb, vm.state), (8, 64, VmState::Running));
    assert!(!s.pending_edit("1"));
    assert!(s.edit_error("1").is_none());
}

#[test]
fn an_open_card_does_not_rename_a_sandbox_back_after_an_external_rename() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let mut draft = s.draft(s.vm("1").unwrap());
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].name = "api".into();
    let _ = s.refresh();
    let untouched = s.can_save_edit(&draft);
    draft.cpu = 2;
    let _ = s.save_edit(draft);
    let vm = s.vm("1").unwrap();
    assert_eq!(vm.name, "api");
    assert_eq!(s.draft(vm).cpu, 2);
    assert!(!untouched);
}

#[test]
fn changing_only_cpu_keeps_the_memory_another_editor_saved_while_off() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let mut draft = s.draft(s.vm("2").unwrap());
    mock.state.lock().unwrap().as_mut().unwrap().vms[1].ram = 8192;
    let _ = s.refresh();
    draft.cpu = 2;
    let _ = s.save_edit(draft);
    let vm = s.vm("2").unwrap();
    assert_eq!((vm.cpu, vm.ram), (2, 8192));
}

#[test]
fn a_second_form_keeps_new_pending_fields_and_wins_for_its_own_field() {
    let mut s = setup(&Mock::sample(), Store::sample());
    let mut a = s.draft(s.vm("1").unwrap());
    let mut b = a.clone();
    b.cpu = 2;
    b.disk_gb = 32;
    let _ = s.save_edit(b);
    a.ram = 2048;
    a.disk_gb = 64;
    let _ = s.save_edit(a);
    let draft = s.draft(s.vm("1").unwrap());
    assert_eq!((draft.cpu, draft.ram, draft.disk_gb), (2, 2048, 64));
}

#[test]
fn reading_an_undo_from_another_session_clears_only_finished_errors() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut s = setup(&Mock::sample(), Store::at(file.clone()));
    let mut d = s.draft(s.vm("1").unwrap());
    d.cpu = 2;
    let _ = s.save_edit(d);
    s.edits
        .errors
        .insert("1".into(), "network is not attached".into());
    s.edits.errors.insert("2".into(), "busy".into());
    s.edits.working.insert("2".into(), Instant::now());
    Store::at(file).remember_edit("1", None).unwrap();
    let _ = s.sync_edits();
    assert!(!s.pending_edit("1"));
    assert_eq!(s.edit_error("1"), None);
    assert_eq!(s.edit_error("2"), Some("busy"));
}

#[test]
fn a_stack_owns_name_and_disk_but_allows_cpu_and_memory_edits() {
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].network_lock =
        Some(crate::session::networks::Lock {
            kind: "stack".into(),
            name: Some("web".into()),
        });
    let s = setup(&mock, Store::sample());
    let vm = s.vm("1").unwrap();
    let mut draft = s.draft(vm);
    draft.cpu = 2;
    draft.ram = 2048;
    assert!(s.can_save_edit(&draft));
    draft.name = "other".into();
    assert!(!s.can_save_edit(&draft));
    draft.name = vm.name.clone();
    draft.disk_gb = 32;
    assert!(!s.can_save_edit(&draft));
}

#[test]
fn saving_before_the_next_refresh_keeps_another_sessions_wish() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mock = Mock::sample();
    let mut first = setup(&mock, Store::at(file.clone()));
    let mut second = setup(&mock, Store::at(file.clone()));
    let mut a = first.draft(first.vm("1").unwrap());
    let mut b = second.draft(second.vm("1").unwrap());
    a.cpu = 2;
    b.ram = 2048;
    let _ = first.save_edit(a);
    let _ = second.save_edit(b);
    let reopened = setup(&mock, Store::at(file));
    let draft = reopened.draft(reopened.vm("1").unwrap());
    assert_eq!((draft.cpu, draft.ram), (2, 2048));
}

#[test]
fn a_restart_question_does_not_approve_an_edit_added_by_another_session() {
    use crate::{
        nav::Tab,
        session::inside::{Look, What},
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mock = Mock::sample();
    let mut first = setup(&mock, Store::at(file.clone()));
    let mut second = setup(&mock, Store::at(file));
    first.inside.frame(
        Instant::now(),
        &[Look {
            vm: "1",
            what: What::Podbag(Tab::Containers),
        }],
    );
    let _ = first.restart_sandbox("1");
    let number = first.stop_prompt().unwrap().0;
    let mut draft = second.draft(second.vm("1").unwrap());
    draft.cpu = 2;
    let _ = second.save_edit(draft);
    let _ = first.refresh();
    let news = first.answer_stop(number, true);
    let changed = Words::EN.fill("stop.changed", &[("sandbox", "dev")]);
    assert!(matches!(&news[..], [News::Said(text, true)] if text == &changed));
    assert!(first.pending_edit("1"));
    assert_eq!(first.vm("1").unwrap().cpu, 4);
    assert!(mock.asked().is_empty());
}

#[test]
fn restart_checks_packages_and_containers_together_before_applying_the_change() {
    use crate::{
        nav::Tab,
        session::inside::{Look, What},
    };
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let mut d = s.draft(s.vm("1").unwrap());
    d.cpu = 2;
    let _ = s.save_edit(d);
    s.inside.frame(
        Instant::now(),
        &[Look {
            vm: "1",
            what: What::Podbag(Tab::Containers),
        }],
    );
    let _ = s.restart_edit("1");
    let (number, _, text) = s.stop_prompt().unwrap();
    assert!(text.contains("Active containers"));
    assert!(s.is_busy("1"));
    let _ = s.restart_edit("1");
    let _ = s.answer_stop(number, false);
    assert_eq!(s.vm("1").unwrap().cpu, 4);
    assert!(s.pending_edit("1"));
    assert!(!s.is_busy("1"));
    let _ = s.restart_edit("1");
    let _ = s.answer_stop(s.stop_prompt().unwrap().0, true);
    assert!(s.stop_prompt().is_none());
    assert_eq!(s.vm("1").unwrap().cpu, 2);
    assert!(mock.asked().is_empty());
}

#[test]
fn one_shared_wish_is_written_once_even_when_a_second_session_observes_the_stop() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mock = Mock::sample();
    let mut first = setup(&mock, Store::at(file.clone()));
    let mut second = setup(&mock, Store::at(file.clone()));
    let mut d = first.draft(first.vm("1").unwrap());
    d.cpu = 2;
    let _ = first.save_edit(d);
    let _ = second.refresh();
    let mut stopped = second.snapshot().unwrap().clone();
    stopped.vms[0].state = VmState::Stopped;
    let (send, rx) = std::sync::mpsc::channel();
    first.jobs = Jobs::Threads {
        send: Arc::new(move |msg| send.send(msg).unwrap()),
        refresh: std::sync::mpsc::channel().0,
    };
    let _ = first.restart_edit("1");
    let reply = rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
    let _ = second.apply(Msg::Snapshot(Ok(stopped)));
    assert!(second.is_busy("1"));
    assert!(second.editing_status(second.vm("1").unwrap()).is_some());
    second.undo_edit("1");
    assert!(Store::at(file.clone()).edits().contains_key("1"));
    let _ = first.apply(reply);
    let _ = second.refresh();
    assert!(!second.pending_edit("1"));
    assert!(!second.is_busy("1"));
    assert_eq!(second.vm("1").unwrap().cpu, 2);
    assert!(Store::at(file).edits().is_empty());
}
