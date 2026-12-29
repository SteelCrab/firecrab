use super::*;
use crate::{mock::Mock, words::Words};
use std::sync::Arc;

fn setup() -> (Mock, Session) {
    let host = Mock::sample().with_kernels();
    let mut s = Session::new(Arc::new(host.clone()), Jobs::Inline, Words::EN);
    let _ = s.refresh();
    (host, s)
}

#[test]
fn both_kernel_search_terms_find_the_page_without_a_command_group() {
    for q in ["kernel", "커널"] {
        let results = crate::commands::Catalog::default().results(Words::EN, q, &[]);
        assert!(
            results
                .iter()
                .any(|h| h.target == crate::commands::search::Target::Page("kernel"))
        );
    }
}

#[test]
fn the_offline_choice_is_never_labelled_newest() {
    let (_, mut s) = setup();
    assert!(s.kernel_page().rows[0].newest);
    for online in [None, Some(false)] {
        for row in &mut s.kernels.list.kernels {
            row.catalog_online = online;
        }
        let page = s.kernel_page();
        assert!(!page.rows.iter().any(|r| r.newest));
        assert_eq!(page.notice.is_some(), online == Some(false));
    }
}

#[test]
fn a_fixed_or_older_sandbox_has_no_kernel_control() {
    let (_, mut s) = setup();
    let mut vm = s.vm("1").unwrap().clone();
    assert!(s.kernel_card(&vm).unwrap().update.is_some());
    vm.kernel_updatable = Some(false);
    assert!(s.kernel_card(&vm).is_none());
    vm.kernel_updatable = None;
    assert!(s.kernel_card(&vm).is_none());
    s.kernels.list.auto_update = None;
    assert!(s.kernel_card(s.vm("1").unwrap()).unwrap().update.is_none());
    let page = s.kernel_page();
    assert!(page.notice.is_some() && !page.rows.is_empty() && !page.can_update);
    assert!(!page.editable);
}

#[test]
fn only_running_sandboxes_ask_before_the_update() {
    let (_, mut s) = setup();
    let _ = s.kernel_action(Action::Offer { id: "2".into() });
    assert_eq!(s.vm("2").unwrap().kernel_next.as_deref(), Some("7.3.11"));
    assert_eq!(s.vm("2").unwrap().state, VmState::Stopped);
    let _ = s.kernel_action(Action::Offer { id: "1".into() });
    let foot = s.kernel_card(s.vm("1").unwrap()).unwrap().foot.unwrap();
    assert!(foot.later);
    let _ = s.kernel_action(Action::Accept {
        token: foot.token,
        restart: false,
    });
    let vm = s.vm("1").unwrap();
    assert_eq!(vm.kernel_next.as_deref(), Some("7.3.11"));
    assert_eq!(vm.kernel_version.as_deref(), Some("7.3.7"));
    assert!(s.kernel_card(vm).unwrap().pending.is_some());
}

#[test]
fn update_all_rechecks_the_exact_running_set_before_restarting_anyone() {
    let (host, mut s) = setup();
    let _ = s.kernel_action(Action::Group { version: None });
    let foot = s.kernel_page().foot.unwrap();
    assert!(foot.title.contains("dev") && !foot.title.contains("legacy"));
    host.state.lock().unwrap().as_mut().unwrap().vms[1].state = VmState::Running;
    let _ = s.refresh();
    let _ = s.kernel_action(Action::Accept {
        token: foot.token,
        restart: true,
    });
    assert_eq!(s.vm("1").unwrap().kernel_version.as_deref(), Some("7.3.7"));
    assert_eq!(s.vm("2").unwrap().kernel_next, None);
}

#[test]
fn an_approved_restart_reports_success_only_until_the_overview_is_left() {
    let (_, mut s) = setup();
    let _ = s.kernel_action(Action::Offer { id: "1".into() });
    let token = s
        .kernel_card(s.vm("1").unwrap())
        .unwrap()
        .foot
        .unwrap()
        .token;
    let _ = s.kernel_action(Action::Accept {
        token,
        restart: true,
    });
    let card = s.kernel_card(s.vm("1").unwrap()).unwrap();
    assert_eq!(card.version, "7.3.11");
    assert!(card.updated);
    s.kernels.leave();
    assert!(!s.kernel_card(s.vm("1").unwrap()).unwrap().updated);
}

#[test]
fn a_failed_boot_offers_the_failed_log_and_still_allows_retry() {
    let (host, mut s) = setup();
    host.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_refused =
        Some(firecrab_api_types::KernelRefusal {
            version: "7.3.11".into(),
            reason: "guest_ended".into(),
            at_ms: 4,
        });
    let _ = s.refresh();
    let card = s.kernel_card(s.vm("1").unwrap()).unwrap();
    assert!(card.update.is_some());
    let foot = card.foot.unwrap();
    assert!(foot.title.contains("7.3.11") && foot.title.contains("7.3.7"));
    assert_eq!(foot.log.as_deref(), Some("1"));
    let _ = s.kernel_action(Action::Dismiss { id: "1".into() });
    assert!(s.kernel_card(s.vm("1").unwrap()).unwrap().foot.is_none());
}

#[test]
fn automatic_updates_start_on_and_cleanup_only_counts_unpinned_files() {
    let (_, mut s) = setup();
    assert_eq!(s.kernel_page().auto, Some(true));
    let _ = s.kernel_action(Action::Auto { on: false });
    assert_eq!(s.kernel_page().auto, Some(false));
    let _ = s.kernel_action(Action::Remove {
        version: Some("7.3.7".into()),
    });
    assert!(s.kernel_page().foot.is_none());
    let _ = s.kernel_action(Action::Remove { version: None });
    let token = s.kernel_page().foot.unwrap().token;
    let _ = s.kernel_action(Action::Accept {
        token,
        restart: false,
    });
    assert!(s.kernel_page().clean.is_none());
}

#[test]
fn an_update_only_repairs_containers_when_the_target_includes_the_drivers() {
    let (_, mut s) = setup();
    for (version, works) in [("7.3.10", false), ("7.3.11", true), ("7.4", true)] {
        s.kernels.list.kernels[0].version = version.into();
        assert_eq!(s.kernel_card(s.vm("1").unwrap()).unwrap().containers, works);
    }
}

#[test]
fn the_film_covers_the_external_kernel_the_restart_and_the_way_back() {
    let film = crate::scene::Scene::ready("kernel").unwrap();
    assert_eq!(
        film.steps.iter().map(|(_, key)| *key).collect::<Vec<_>>(),
        ["kernels.outside", "kernels.boot", "kernels.restore"]
    );
}

fn active_job(session: &mut Session) {
    let plan = session.kernel_plan(Scope::One("1".into())).unwrap();
    session.kernels.job = Some(Job {
        plan,
        edits: vec![],
        stop: Stop::default(),
        cancel_requested: false,
        event: None,
        since: Instant::now(),
        rate: Rate::default(),
        reading: Reading::default(),
    });
}

#[test]
fn only_a_download_with_bytes_outstanding_allows_cancellation() {
    let (_, mut s) = setup();
    active_job(&mut s);
    for (line, cancel, restarting) in [
        (
            r#"{"step":"download","downloadedBytes":9,"totalBytes":13}"#,
            true,
            false,
        ),
        (
            r#"{"step":"download","downloadedBytes":13,"totalBytes":13}"#,
            false,
            false,
        ),
        (r#"{"step":"restart","sandbox":"dev"}"#, false, true),
        (r#"{"step":"check","sandbox":"dev"}"#, false, true),
    ] {
        let _ = s.kernel_reply(Reply::Step(
            serde_json::from_str(line).unwrap(),
            Stop::default(),
        ));
        let vm = s.vm("1").unwrap();
        let foot = s.kernel_card(vm).unwrap().foot.unwrap();
        assert_eq!(foot.cancel, cancel);
        assert_eq!(s.kernels.restarting(vm), restarting);
        if cancel {
            assert_eq!(foot.meter.unwrap().fraction, Some(9. / 13.));
        }
    }
    let _ = s.kernel_action(Action::Cancel {
        token: s.kernels.token,
    });
    assert!(!s.kernels.job.as_ref().unwrap().stop.asked());
}

#[test]
fn a_failed_download_only_appears_under_the_affected_sandbox() {
    let (_, mut s) = setup();
    active_job(&mut s);
    let _ = s.kernel_reply(Reply::End(
        vec![Event::Failed {
            id: None,
            sandbox: None,
        }],
        false,
    ));
    assert!(
        s.kernel_card(s.vm("1").unwrap())
            .unwrap()
            .foot
            .unwrap()
            .error
    );
    assert!(s.kernel_card(s.vm("2").unwrap()).unwrap().foot.is_none());
}

#[test]
fn a_nonzero_exit_after_rollback_opens_the_refused_log_and_leaves_no_stale_notice_after_retry() {
    let (host, mut s) = setup();
    active_job(&mut s);
    let back=serde_json::from_str(r#"{"step":"back","sandbox":"dev","kernel":"7.3.7","refused":"7.3.11","reason":"guest_ended"}"#).unwrap();
    let _ = s.kernel_reply(Reply::End(vec![back], false));
    let foot = s.kernel_page().foot.unwrap();
    assert_eq!(foot.log.as_deref(), Some("1"));
    assert!(!foot.error);
    host.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_version = Some("7.3.11".into());
    let _ = s.refresh();
    assert!(s.kernel_page().foot.is_none());
}

#[test]
fn missing_catalog_metadata_neither_claims_a_live_catalog_nor_reports_an_outage() {
    let (_, mut s) = setup();
    for row in &mut s.kernels.list.kernels {
        row.catalog_online = None;
    }
    let page = s.kernel_page();
    assert!(!page.rows.iter().any(|row| row.newest));
    assert!(page.notice.is_none());
}

#[test]
fn a_read_started_during_confirmation_cannot_restore_a_removed_kernel() {
    let (_, mut s) = setup();
    let _ = s.kernel_action(Action::Remove { version: None });
    let token = s.kernels.token;
    let before = s.kernels.list.clone();
    s.kernels.reading = true;
    let _ = s.kernel_action(Action::Accept {
        token,
        restart: false,
    });
    let _ = s.kernel_reply(Reply::List(token, Ok(before)));
    assert!(s.kernel_page().clean.is_none());
}

#[test]
fn a_known_version_needs_no_list_and_one_read_error_keeps_the_rows() {
    let (_, mut s) = setup();
    let good = std::mem::take(&mut s.kernels.list);
    let card = s.kernel_card(s.vm("1").unwrap()).unwrap();
    assert_eq!(card.version, "7.3.7");
    assert!(card.update.is_none());
    s.kernels.list = good;
    let _ = s.kernel_reply(Reply::List(s.kernels.token, Err("timeout".into())));
    let page = s.kernel_page();
    assert!(!page.rows.is_empty() && !page.editable);
    assert_eq!(s.kernel_card(s.vm("1").unwrap()).unwrap().version, "7.3.7");
}

fn notice(session: &Session, id: &str) -> Option<Foot> {
    session.kernel_card(session.vm(id).unwrap()).unwrap().foot
}

fn refused(host: &Mock, at_ms: u64) {
    host.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_refused =
        Some(firecrab_api_types::KernelRefusal {
            version: "7.3.11".into(),
            reason: "guest_ended".into(),
            at_ms,
        });
}

#[test]
fn closing_a_refusal_is_shared_by_running_and_reopened_views_until_the_next_refusal() {
    let (host, mut s) = setup();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let attach = |session: &mut Session| {
        session.restore_selection(&crate::settings::Store::at(file.clone()));
        let _ = session.refresh();
    };
    refused(&host, 4);
    attach(&mut s);
    let mut other = Session::new(Arc::new(host.clone()), Jobs::Inline, Words::EN);
    attach(&mut other);
    let _ = s.kernel_action(Action::Dismiss { id: "1".into() });
    let _ = other.refresh();
    assert!(notice(&other, "1").is_none());
    attach(&mut s);
    assert!(notice(&s, "1").is_none());
    refused(&host, 5);
    let _ = s.refresh();
    assert!(notice(&s, "1").unwrap().detail.is_empty());
    let _ = s.kernel_action(Action::Dismiss { id: "1".into() });
    let saved = || {
        let prefs: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
        prefs["dismissedKernels"].get("1").is_some()
    };
    // Another Firecrab host has other sandboxes. Back here the notice stays closed.
    let own = std::mem::take(&mut host.state.lock().unwrap().as_mut().unwrap().vms);
    let _ = s.refresh();
    assert!(saved());
    host.state.lock().unwrap().as_mut().unwrap().vms = own;
    let _ = s.refresh();
    assert!(notice(&s, "1").is_none());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
    let _ = s.refresh();
    let _ = s.act(crate::host::Action::Delete("1".into()));
    assert!(s.vm("1").is_none() && !saved());
}

#[test]
fn an_update_now_also_applies_the_edit_saved_for_the_next_restart() {
    for restart in [true, false] {
        let (_, mut s) = setup();
        let mut draft = s.draft(s.vm("1").unwrap());
        draft.cpu = 2;
        let _ = s.save_edit(draft);
        assert!(s.pending_edit("1"));
        let _ = s.kernel_action(Action::Offer { id: "1".into() });
        let foot = s.kernel_card(s.vm("1").unwrap()).unwrap().foot.unwrap();
        let _ = s.kernel_action(Action::Accept {
            token: foot.token,
            restart,
        });
        if let Some((number, ..)) = s.stop_prompt() {
            let _ = s.answer_stop(number, true);
        }
        let vm = s.vm("1").unwrap();
        let version = vm.kernel_version.as_deref();
        assert_eq!(
            (vm.cpu, version),
            if restart {
                (2, Some("7.3.11"))
            } else {
                (4, Some("7.3.7"))
            }
        );
        assert_eq!(s.pending_edit("1"), !restart);
        assert_eq!(vm.kernel_next.is_some(), !restart);
    }
}

#[test]
fn an_early_close_counts_for_the_new_record_even_with_an_older_command() {
    for includes_time in [false, true] {
        let (host, mut s) = setup();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        s.restore_selection(&crate::settings::Store::at(file.clone()));
        refused(&host, 3);
        let _ = s.refresh();
        active_job(&mut s);
        let back = serde_json::from_value(serde_json::json!({"step":"back","sandbox":"dev","kernel":"7.3.7","refused":"7.3.11","atMs":includes_time.then_some(4)})).unwrap();
        let _ = s.kernel_reply(Reply::End(vec![back], false));
        let _ = s.kernel_action(Action::Dismiss { id: "1".into() });
        assert!(notice(&s, "1").is_none());
        refused(&host, 4);
        if !includes_time {
            let _ = s.refresh();
        }
        let mut other = Session::new(Arc::new(host.clone()), Jobs::Inline, Words::EN);
        other.restore_selection(&crate::settings::Store::at(file));
        let _ = other.refresh();
        assert!(notice(&other, "1").is_none());
        refused(&host, 5);
        let _ = other.refresh();
        assert!(notice(&other, "1").is_some());
    }
}

#[test]
fn only_a_fresh_rollback_on_a_running_sandbox_says_it_is_still_running() {
    let (host, mut s) = setup();
    active_job(&mut s);
    refused(&host, 4);
    let back = serde_json::from_str(
        r#"{"step":"back","sandbox":"dev","kernel":"7.3.7","refused":"7.3.11","atMs":4}"#,
    )
    .unwrap();
    let _ = s.kernel_reply(Reply::End(vec![back], false));
    assert!(!notice(&s, "1").unwrap().detail.is_empty());
    s.kernels.leave();
    assert!(notice(&s, "1").unwrap().detail.is_empty());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
    let _ = s.refresh();
    assert!(notice(&s, "1").unwrap().detail.is_empty());
}

#[test]
fn events_distinguish_two_sandboxes_with_the_same_name() {
    let (host, mut s) = setup();
    {
        let mut state = host.state.lock().unwrap();
        let row = &mut state.as_mut().unwrap().vms[1];
        row.name = "dev".into();
        row.state = VmState::Running;
    }
    let _ = s.refresh();
    let plan = s.kernel_plan(Scope::Group(None)).unwrap();
    active_job(&mut s);
    s.kernels.job.as_mut().unwrap().plan = plan;
    let event = |line| serde_json::from_str(line).unwrap();
    let _ = s.kernel_reply(Reply::Step(
        event(r#"{"step":"restart","id":"2","sandbox":"dev"}"#),
        Stop::default(),
    ));
    assert!(!s.kernels.restarting(s.vm("1").unwrap()));
    assert!(s.kernels.restarting(s.vm("2").unwrap()));
    let _ = s.kernel_reply(Reply::End(
        vec![
            event(r#"{"step":"done","id":"1","sandbox":"dev","kernel":"7.3.11"}"#),
            event(
                r#"{"step":"back","id":"2","sandbox":"dev","kernel":"7.3.1","refused":"7.3.11"}"#,
            ),
        ],
        false,
    ));
    assert_eq!(s.kernels.updated.get("1").unwrap(), "7.3.11");
    assert_eq!(notice(&s, "2").unwrap().log.as_deref(), Some("2"));
}

#[test]
fn a_failed_selection_shows_the_planned_name_even_with_an_older_command() {
    for id in [None, Some("1")] {
        let (_, mut s) = setup();
        active_job(&mut s);
        let event =
            serde_json::from_value(serde_json::json!({"step":"failed","id":id,"sandbox":"1"}))
                .unwrap();
        let _ = s.kernel_reply(Reply::End(vec![event], false));
        assert_eq!(s.kernel_page().foot.unwrap().detail, "dev");
    }
}

#[test]
fn cancelling_after_a_restart_begins_still_marks_the_stopped_sandbox() {
    use std::sync::mpsc;
    let (_, mut s) = setup();
    let (tx, rx) = mpsc::sync_channel(0);
    let (refresh, _) = mpsc::channel();
    s.jobs = Jobs::Threads {
        send: Arc::new(move |msg| {
            let _ = tx.send(msg);
        }),
        refresh,
    };
    let _ = s.kernel_action(Action::Group { version: None });
    let _ = s.kernel_action(Action::Accept {
        token: s.kernels.token,
        restart: true,
    });
    s.jobs = Jobs::Inline;
    // The command has already sent Restart, but the UI still shows the download.
    let restart = rx.recv().unwrap();
    let Msg::Kernels(reply) = &restart else {
        panic!("missing restart")
    };
    let Reply::Step(Event::Restart { .. }, stop) = &**reply else {
        panic!("missing restart")
    };
    let _ = s.kernel_reply(Reply::Step(
        Event::Download {
            downloaded_bytes: 9,
            total_bytes: Some(13),
        },
        stop.clone(),
    ));
    let _ = s.kernel_action(Action::Cancel {
        token: s.kernels.token,
    });
    let _ = s.apply(restart);
    let news: Vec<_> = rx.into_iter().flat_map(|msg| s.apply(msg)).collect();
    assert!(news.iter().any(|n| matches!(n, News::Said(text, false)
        if text.contains("dev") && text.contains("Updated") && text.contains("legacy") && text.contains("Next start"))));
    assert!(s.kernel_card(s.vm("1").unwrap()).unwrap().updated);
    assert_eq!(s.vm("2").unwrap().kernel_next.as_deref(), Some("7.3.11"));
}

#[test]
fn a_queued_kernel_is_a_repair_only_if_it_supports_containers() {
    let (host, mut s) = setup();
    for (version, pending) in [("7.3.10", false), ("7.3.11", true), ("7.4", true)] {
        host.state.lock().unwrap().as_mut().unwrap().vms[0].kernel_next = Some(version.into());
        let _ = s.refresh();
        assert_eq!(s.container_pending("1").is_some(), pending);
        assert_eq!(s.container_update("1"), !pending);
    }
}
