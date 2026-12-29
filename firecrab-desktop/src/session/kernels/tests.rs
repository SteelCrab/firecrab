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
    assert!(s.kernel_card(s.vm("1").unwrap()).is_none());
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
        stop: Stop::default(),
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
        let _ = s.kernel_reply(Reply::Step(serde_json::from_str(line).unwrap()));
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
    let _ = s.kernel_reply(Reply::End(vec![Event::Failed { sandbox: None }], false));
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
