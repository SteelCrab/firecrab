use super::*;
use crate::{mock::Mock, session::Jobs};
use std::sync::atomic::Ordering;

fn sample() -> (Arc<Mock>, Session) {
    let host = Arc::new(Mock::interactive());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    session.load_catalog();
    (host, session)
}

#[test]
fn automatic_checks_wait_twenty_seconds_then_six_hours_without_a_burst() {
    let (host, mut s) = sample();
    let at = s.updates.next;
    s.update_tick(at - 1);
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 0);
    s.update_tick(at);
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 1);
    assert_eq!(s.updates.next, at + 21600);
    s.update_tick(at + 1);
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 1);
    s.set_automatic(false);
    s.open_panel("update");
    s.update_tick(at + 86400);
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 1);
    s.check_update(true);
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 2);
}

#[test]
fn later_keeps_the_dot_until_three_days_or_another_release() {
    let (_, mut s) = sample();
    s.check_update(true);
    let now = now();
    assert!(s.updates.card(now));
    s.updates.later(now);
    assert!(!s.updates.card(now + 259199));
    assert!(s.has_update());
    assert!(s.updates.card(now + 259200));
    s.updates.latest = Some("0.5.4".into());
    assert!(s.updates.card(now + 1));
}

#[test]
fn a_cancelled_wait_never_installs_and_cancel_stops_at_the_service() {
    let (_, mut s) = sample();
    s.check_update(true);
    s.start_update(true);
    assert!(s.updates.waiting);
    s.cancel_update();
    s.update_tick(now());
    assert!(!s.updates.running());
    s.start_update(false);
    assert!(s.updates.cancellable());
    s.update_event(Event {
        step: "service".into(),
        event: "step".into(),
        ..Default::default()
    });
    assert!(!s.updates.cancellable());
    s.cancel_update();
    assert!(s.updates.running());
}

#[test]
fn the_check_is_shared_for_an_hour_and_a_clock_change_expires_it() {
    let folder = tempfile::tempdir().unwrap();
    let host = Mock::interactive();
    for (at, count) in [(10000, 1), (13599, 1), (13600, 2), (10000, 3)] {
        let result = check(&host, Some(folder.path()), false, at).unwrap();
        assert_eq!(result.report["latest"], "0.5.3");
        assert_eq!(host.update_reads.load(Ordering::SeqCst), count);
    }
}

#[test]
fn cancelling_before_the_child_starts_clears_the_step_without_an_error() {
    let (_, mut s) = sample();
    s.check_update(true);
    s.updates.step = Some(0);
    s.cancel_update();
    s.update_event(Event {
        step: "fetch".into(),
        event: "failure".into(),
        error: Some("cancelled".into()),
        ..Default::default()
    });
    assert!(!s.updates.running());
    assert!(s.updates.failure.is_none());
}

#[test]
fn before_the_first_check_the_build_is_known_but_the_latest_version_is_not() {
    let updates = Updates::new();
    assert_eq!(
        updates.title(Words::EN),
        Words::EN.fill("update.current", &[("version", CURRENT)])
    );
}

#[test]
fn the_card_status_does_not_repeat_the_number_of_features() {
    let (_, mut s) = sample();
    s.check_update(true);
    let status = s.updates.status(Words::EN);
    s.updates.editions[0].features.truncate(1);
    assert_eq!(s.updates.status(Words::EN), status);
    assert!(!status.contains("feature"));
}

#[test]
fn an_old_command_with_the_current_app_has_an_install_button() {
    let mut u = Updates::new();
    u.checked(
        "0.5.2",
        Some("0.5.3"),
        &json!({"legacy":true,"appManaged":false,"commandManaged":true,
        "total":12,"versions":{"command":"0.5.2","app":"0.5.3"}}),
        Words::EN,
    );
    assert!(!u.download);
    assert!(u.card(now()));
}

#[test]
fn an_unwritable_app_is_offered_only_after_the_other_parts() {
    let (_, mut s) = sample();
    let report = json!({"appManaged":false,"appDownload":true,"commandManaged":true,"total":12,
        "versions":{"service":"0.5.0","command":"0.5.1","app":"0.5.2"}});
    s.updates
        .checked("0.5.0", Some("0.5.3"), &report, Words::EN);
    assert!(!s.updates.download);
    s.finish_update();
    assert_eq!(s.updates.current, "0.5.2");
    assert_eq!(s.updates.latest.as_deref(), Some("0.5.3"));
    assert!(s.updates.download);
    assert!(!s.updates.done);
}

#[test]
fn terminal_and_web_ignore_even_an_unexpected_request_to_quit() {
    let (_, mut s) = sample();
    s.update_event(Event {
        event: "closing".into(),
        ..Default::default()
    });
    assert!(!s.updates.close);
}

#[test]
fn close_failure_cancels_the_quit_request() {
    let (_, mut s) = sample();
    s.updates.close = true;
    s.update_event(Event {
        event: "failure".into(),
        step: "app".into(),
        error: Some("close".into()),
        ..Default::default()
    });
    assert!(!s.updates.close);
    assert!(!s.updates.running());
    assert!(
        s.updates
            .failure
            .as_deref()
            .unwrap()
            .contains(Words::EN.t("update.app_kept"))
    );
}

#[test]
fn old_custom_command_shows_a_hint_without_a_card_or_a_dot() {
    let (_, mut s) = sample();
    s.updates.checked(
        "0.5.2",
        Some("0.5.3"),
        &json!({"commandManaged":false,"appManaged":true,"total":0,
        "versions":{"command":"0.5.2","service":"0.5.3","app":"0.5.3"}}),
        Words::EN,
    );
    assert!(s.updates.command);
    assert!(!s.updates.card(now()));
    assert!(!s.has_update());
    assert!(!s.updates.download);
}

#[test]
fn missing_news_does_not_claim_that_a_release_was_repairs_only() {
    let mut u = Updates::new();
    u.checked(CURRENT, Some("98.7.6"), &json!({}), Words::EN);
    let data = json!(&u.editions);
    assert_eq!(data[0]["known"], false);
    assert_eq!(data[1]["known"], true);
}

#[cfg(target_os = "macos")]
#[test]
#[ignore = "needs isolated home, a tagged 0.5.2 binary, an app sibling and a loopback release"]
fn replace_a_real_legacy_command_from_the_application() {
    let root = PathBuf::from(std::env::var_os("HOME").unwrap());
    assert!(root.starts_with("/tmp/up1/"));
    assert!(
        std::env::var("FIRECRAB_RELEASE_BASE")
            .unwrap()
            .starts_with("http://127.0.0.1:")
    );
    let exe = root.join(".local/bin/firecrab");
    let host = crate::cli::Cli::at(exe.clone());
    assert_eq!(host.version().as_deref(), Some("0.5.2"));
    assert!(
        desktop_path()
            .unwrap()
            .canonicalize()
            .unwrap()
            .starts_with(root.canonicalize().unwrap())
    );
    let report = host.update_check().unwrap().report;
    assert_eq!(report["legacy"], true);
    assert_eq!(report["current"], "0.5.2");
    assert_eq!(report["latest"], CURRENT);
    let mut u = Updates::new();
    u.checked("0.5.2", Some(CURRENT), &report, Words::EN);
    assert!(!u.download);
    let case = std::env::var("FIRECRAB_TEST_BOOTSTRAP").unwrap_or_default();
    if case == "offline" {
        assert!(u.manual_command.is_some());
        assert!(u.method == Method::ServiceOnly);
        return;
    }
    assert!(u.method == Method::Bootstrap);
    let events = std::cell::RefCell::new(Vec::new());
    let result = run(
        &host,
        CURRENT,
        Target::Window,
        u.method,
        Default::default(),
        &|e| events.borrow_mut().push(e.event),
    );
    if matches!(case.as_str(), "tampered" | "unwritable") {
        assert_eq!(
            result,
            Err(if case == "tampered" {
                "invalid"
            } else {
                "folder"
            })
        );
        assert_eq!(host.version().as_deref(), Some("0.5.2"));
        return;
    }
    result.unwrap();
    let events = events.into_inner();
    assert_eq!(events.last().map(String::as_str), Some("end"));
    assert!(!events.iter().any(|e| e == "closing"));
    assert_eq!(host.version().as_deref(), Some(CURRENT));
    let check = host.update_check().unwrap();
    let download = case == "older-app";
    assert_eq!(events.iter().any(|e| e == "download"), download);
    assert_eq!(check.report["appDownload"], download);
    assert_eq!(check.report["updateAvailable"], download);
    assert_eq!(check.report["total"], 0);
    assert_eq!(check.report["versions"]["service"], Value::Null);
}

#[test]
fn bootstrap_requires_one_checksum_and_one_size_for_the_matching_release() {
    let file = "firecrab-cli-aarch64-macos.tar.gz";
    let sum = format!("{}  ./{file}\n", "a".repeat(64));
    assert!(bootstrap::digest(&sum, file).is_some());
    assert!(bootstrap::digest(&sum.repeat(2), file).is_none());
    assert!(bootstrap::digest(&sum, "other.zip").is_none());
    let size =
        |tag: &str, assets: Value| bootstrap::size(&json!({"tag_name":tag,"assets":assets}), file);
    let row = json!({"name":file,"size":42});
    assert_eq!(size(&format!("v{CURRENT}"), json!([row])), Some(42));
    assert_eq!(size("v99.0.0", json!([row])), None);
    assert_eq!(size(&format!("v{CURRENT}"), json!([row, row])), None);
    assert_eq!(
        size(
            &format!("v{CURRENT}"),
            json!([{"name":file,"size":9000000000u64}])
        ),
        None
    );
}

#[test]
fn terminal_and_web_use_no_desktop_arguments() {
    let cmd = installer(Path::new("firecrab"), CURRENT, Target::Service);
    let args = cmd
        .get_args()
        .filter_map(|s| s.to_str())
        .collect::<Vec<_>>();
    assert!(args.contains(&"--apply"));
    for arg in ["--app", "--wait-for", "--desktop-path", "--destination"] {
        assert!(!args.contains(&arg), "{arg}");
    }
    let cmd = installer(Path::new("firecrab"), CURRENT, Target::Window);
    assert!(cmd.get_args().any(|s| s == "--app"));
    assert!(cmd.get_args().any(|s| s == "--wait-for"));
    let cmd = installer(Path::new("firecrab"), CURRENT, Target::App);
    assert!(cmd.get_args().any(|s| s == "--app"));
    assert!(!cmd.get_args().any(|s| s == "--wait-for"));
}

#[test]
fn a_failed_bootstrap_leaves_the_legacy_service_action_and_install_command() {
    let (_, mut s) = sample();
    s.check_update(true);
    s.updates.checked(
        "0.5.2",
        Some("0.5.3"),
        &json!({"legacy":true,"total":50}),
        Words::EN,
    );
    s.update_event(Event {
        event: "failure".into(),
        step: "fetch".into(),
        error: Some("network".into()),
        ..Default::default()
    });
    assert_eq!(s.updates.action(Words::EN), Words::EN.t("update.service"));
    assert_eq!(
        s.updates.manual_command.as_deref(),
        Some(bootstrap::hint().as_str())
    );
    assert!(!s.updates.download);
    s.finish_update();
    assert!(!s.has_update());
    assert!(!s.updates.done);
    assert!(s.updates.manual_command.is_some());
}

#[cfg(unix)]
#[test]
fn legacy_install_passes_only_the_old_apply_options() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("firecrab");
    fs::write(
        &path,
        "#!/bin/sh\n[ \"$*\" = 'update --apply --json' ] || exit 2\necho '{\"applied\":true}'\n",
    )
    .unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
    let host = crate::cli::Cli::at(path);
    let events = std::cell::RefCell::new(vec![]);
    run(
        &host,
        CURRENT,
        Target::Window,
        Method::ServiceOnly,
        Default::default(),
        &|e| events.borrow_mut().push(e.event),
    )
    .unwrap();
    assert_eq!(events.into_inner(), ["step", "end"]);
}

#[test]
fn shared_checks_only_count_the_app_in_the_window() {
    let mut report = json!({"current":"0.5.0","latest":"0.5.3","updateAvailable":true,
        "versions":{"app":"0.5.0","command":"0.5.1","service":"0.5.3"},
        "commandManaged":false,"total":100,"sizes":{"firecrab-desktop-aarch64-macos.dmg":100}});
    let mut window = report.clone();
    for_face(&mut window, true);
    assert_eq!(window["current"], "0.5.0");
    assert_eq!(window["total"], 100);
    for_face(&mut report, false);
    assert_eq!(report["current"], "0.5.3");
    assert_eq!(report["updateAvailable"], false);
    assert_eq!(report["inApp"], true);
    assert_eq!(report["total"], 0);
    window["versions"]["service"] = json!("0.5.2");
    window["sizes"]["install.sh"] = json!(9);
    for_face(&mut window, false);
    assert_eq!(window["total"], 9);
    assert_eq!(window["current"], "0.5.2");
    assert_eq!(window["updateAvailable"], true);
}

#[test]
fn a_headless_permission_failure_keeps_the_terminal_and_names_the_service_command() {
    let (_, mut s) = sample();
    s.check_update(true);
    s.update_event(Event {
        event: "failure".into(),
        step: "service".into(),
        error: Some("terminal".into()),
        ..Default::default()
    });
    assert!(!s.updates.close);
    assert!(!s.updates.running());
    assert!(
        s.updates
            .failure
            .as_deref()
            .is_some_and(|s| s.contains("sudo firecrab update --apply"))
    );
}

#[test]
fn the_app_step_on_the_terminal_and_web_does_not_promise_a_restart() {
    let mut u = Updates::new();
    u.step = Some(3);
    assert_eq!(u.status(Words::KO), "앱에서 업데이트");
    u.window = true;
    assert_eq!(u.status(Words::KO), Words::KO.t("update.reopen"));
}

#[test]
fn the_update_line_reports_both_kinds_of_work_and_the_current_step() {
    assert_eq!(
        work(Words::EN, (2, 1, 0), false).as_deref(),
        Some("2 terminals and 1 AI task will end")
    );
    assert_eq!(
        work(Words::EN, (2, 0, 0), true).as_deref(),
        Some("Waiting for 2 terminals")
    );
    assert_eq!(
        work(Words::KO, (2, 1, 0), false).as_deref(),
        Some("터미널 2개와 AI 작업 1개 종료 예정")
    );
    assert_eq!(work(Words::EN, (0, 0, 0), true), None);
    let mut u = Updates::new();
    u.latest = Some("0.5.3".into());
    u.current = "0.5.2".into();
    u.total = 59_000_000;
    assert_eq!(u.title(Words::EN), "0.5.2 → 0.5.3");
    assert_eq!(u.status(Words::EN), "59 MB");
    assert_eq!(u.progress(), None);
    u.step = Some(0);
    u.bytes = 23_000_000;
    assert_eq!(u.status(Words::EN), "Fetching 23 / 59 MB");
    assert!(u.progress().unwrap() > 0.);
    u.step = Some(1);
    assert_eq!(u.status(Words::EN), "Checking");
    assert!(u.progress().unwrap() >= 0.25);
}

#[test]
fn a_terminal_opened_during_install_is_visible_until_it_closes() {
    let (_, mut s) = sample();
    s.updates.window = true;
    s.check_update(true);
    for step in 0..=2 {
        s.updates.step = Some(step);
        assert!(s.update_work().is_none());
        let (id, _terminal) = s
            .terminals
            .command("test", crate::terminals::Size { rows: 24, cols: 80 })
            .unwrap();
        assert_eq!(s.update_work().as_deref(), Some("1 terminal will end"));
        s.terminals.close(id);
        assert!(s.update_work().is_none());
    }
}

#[test]
fn changed_rechecks_the_release_immediately_and_replaces_stale_notes() {
    let dir = tempfile::tempdir().unwrap();
    let (host, mut s) = sample();
    s.updates.folder = Some(dir.path().into());
    s.check_update(true);
    s.updates.latest = Some("0.5.1".into());
    s.updates.step = Some(0);
    let file = dir.path().join("release.json");
    std::fs::write(&file, "stale").unwrap();
    s.update_event(Event {
        event: "failure".into(),
        error: Some("changed".into()),
        ..Default::default()
    });
    assert_eq!(host.update_reads.load(Ordering::SeqCst), 2);
    assert!(s.updates.failure.is_none());
    assert_eq!(s.updates.latest.as_deref(), Some("0.5.3"));
    assert_eq!(s.updates.editions[0].version, "0.5.3");
    assert!(!s.updates.editions[0].features.is_empty());
    assert!(!s.updates.running());
    assert_ne!(std::fs::read_to_string(file).unwrap(), "stale");
}

#[test]
fn the_installer_has_no_post_install_destination() {
    let cmd = installer(Path::new("firecrab"), "0.5.3", Target::Window);
    assert!(!cmd.get_args().any(|a| a == "--destination"));
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn applying_the_app_from_either_run_button_uses_the_updater_and_warns_about_work() {
    for terminal in [false, true] {
        for busy in [false, true] {
            let (host, mut s) = sample();
            s.updates.window = true;
            let mut form =
                crate::commands::Form::new(host.catalog().unwrap().command("update").unwrap());
            form.flag("--apply", true);
            let mut line = form.line();
            line.args.push("--app".into());
            line.terminal = terminal;
            if busy {
                s.busy
                    .insert("1".into(), super::super::Action::Stop("1".into()));
            }
            let _ = s.run(line);
            assert!(s.commands.run("update").is_none());
            assert!(host.lines().is_empty());
            assert_eq!(s.updates.running(), !busy);
            assert_eq!(s.update_work().is_some(), busy);
            assert_eq!(s.updates.latest.as_deref(), Some("0.5.3"));
        }
    }
}

#[cfg(any(target_os = "macos", windows))]
#[test]
fn check_dry_run_and_service_only_update_do_not_replace_the_app() {
    for args in [
        "--app",
        "--check --app",
        "--apply --dry-run --app",
        "--apply",
    ] {
        let (host, mut s) = sample();
        s.updates.window = true;
        let mut line =
            crate::commands::Form::new(host.catalog().unwrap().command("update").unwrap()).line();
        line.args.extend(args.split_whitespace().map(str::to_owned));
        let _ = s.run(line);
        assert!(!s.updates.running());
        assert!(s.commands.run("update").is_some_and(|run| !run.running()));
    }
}

#[test]
fn two_faces_share_work_once_and_wait_only_for_tasks_and_terminals() {
    use crate::{session::Action, settings::Store};
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let (host, mut window) = sample();
    window.restore_selection(&Store::at(file.clone()));
    window.updates.window = true;
    window.check_update(true);
    let mut page = Session::new(host.clone().for_browser(Words::EN), Jobs::Inline, Words::EN);
    page.restore_selection(&Store::at(file));
    let _ = page.refresh();
    page.inside.address("1", "db", 5432, false);
    page.busy.insert("1".into(), Action::Stop("1".into()));
    page.edits
        .working
        .insert("2".into(), std::time::Instant::now());
    let (key, _terminal) = page
        .terminals
        .command("test", crate::terminals::Size { rows: 24, cols: 80 })
        .unwrap();
    assert!(page.unfinished().is_some());
    let work = window.update_work().unwrap();
    assert!(
        work.contains("1 terminal") && work.contains("3 other tasks"),
        "{work}"
    );
    assert!(window.unfinished().unwrap().contains("3 other tasks"));
    window.start_update(true);
    window.update_tick(now());
    assert!(window.updates.waiting);
    page.terminals.close(key);
    window.update_tick(now());
    assert!(window.updates.waiting);
    page.busy.clear();
    page.edits.working.clear();
    assert!(page.unfinished().is_some());
    window.update_tick(now());
    assert_eq!(window.updates.step, Some(0));
    assert_eq!(
        window.update_work().as_deref(),
        Some("1 other task will end")
    );
}

#[test]
fn power_changes_block_the_service_until_the_last_action_finishes() {
    let (_host, mut s) = sample();
    let dir = tempfile::tempdir().unwrap();
    s.host
        .guests()
        .work
        .test_cache
        .set(dir.path().into())
        .unwrap();
    let path = dir.path().join("power.lock");
    let service = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    s.busy
        .insert("1".into(), super::super::Action::Start("1".into()));
    s.edits
        .working
        .insert("2".into(), std::time::Instant::now());
    let _ = s.unfinished();
    assert!(matches!(
        service.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    s.busy.clear();
    let _ = s.unfinished();
    assert!(matches!(
        service.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    s.edits.working.clear();
    let _ = s.unfinished();
    service.try_lock().unwrap();
}

#[test]
fn an_automatic_read_never_holds_an_update_or_asks_at_quit_but_a_change_does() {
    use crate::commands::{Form, Kind};
    let (host, mut session) = sample();
    let catalog = host.catalog().unwrap();
    let read = Form::new(catalog.command("vm list").unwrap()).line();
    assert_eq!(read.kind, Kind::Read);
    let _ = session.run(read);
    session.commands.runs.get_mut("vm list").unwrap().end = None;
    let counts = session.work_counts();
    assert_eq!(counts.tasks, 0);
    assert!(!counts.waiting());
    assert!(session.update_work().is_none());
    assert!(session.unfinished().is_none());

    let change = Form::new(catalog.command("volume create").unwrap()).line();
    assert_eq!(change.kind, Kind::Change);
    let _ = session.run(change);
    session.commands.runs.get_mut("volume create").unwrap().end = None;
    let counts = session.work_counts();
    assert_eq!(counts.tasks, 1);
    assert!(counts.waiting());
    assert!(session.update_work().is_some());
    assert!(session.unfinished().is_some());
}

#[test]
fn a_browser_turn_sign_in_install_and_command_are_visible_until_the_face_leaves() {
    use crate::ai::Provider;
    let (host, mut window) = sample();
    window.updates.window = true;
    let mut page = Session::new(host.clone().for_browser(Words::EN), Jobs::Inline, Words::EN);
    let _ = page.refresh();
    let mut desk = Mock::chats(Words::EN);
    let turns = desk.quit().len() as u64;
    assert!(turns > 0);
    let _ = desk.prepare("1", Provider::Claude);
    let _ = desk.login("1", Provider::Codex);
    page.attach_ai(desk);
    let line =
        crate::commands::Form::new(host.catalog().unwrap().command("vm list").unwrap()).line();
    let _ = page.run(line);
    page.commands.runs.get_mut("vm list").unwrap().end = None;
    page.publish_work();
    let counts = window.work_counts();
    assert_eq!(counts.turns, turns);
    assert_eq!(counts.tasks, 2);
    let line =
        crate::commands::Form::new(host.catalog().unwrap().command("volume create").unwrap())
            .line();
    let _ = page.run(line);
    page.commands.runs.get_mut("volume create").unwrap().end = None;
    page.publish_work();
    assert_eq!(window.work_counts().tasks, 3);
    drop(page);
    assert!(window.update_work().is_none());
    assert!(window.unfinished().is_none());
}

#[cfg(all(target_os = "macos", feature = "window"))]
#[test]
fn a_plain_apply_in_a_terminal_survives_a_service_outage_and_finishes() {
    use std::os::unix::fs::PermissionsExt;
    use std::time::{Duration, Instant};
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("firecrab");
    std::fs::write(
        &path,
        "#!/bin/sh\n[ \"$*\" = 'update --apply' ] || exit 5\nsleep 0.1\nexit 0\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut host = Mock::interactive();
    host.program = Some(path);
    let mut line =
        crate::commands::Form::new(host.catalog().unwrap().command("update").unwrap()).line();
    line.args = vec!["update".into(), "--apply".into()];
    line.terminal = true;
    let mut s = Session::new(Arc::new(host), Jobs::Inline, Words::EN);
    s.updates.window = true;
    let _ = s.refresh();
    let _ = s.run(line);
    let _ = s.apply(Msg::Snapshot(Err(crate::host::Trouble::ServiceOff)));
    assert_eq!(s.work_counts().tasks, 0);
    let limit = Instant::now() + Duration::from_secs(5);
    while s.commands.run("update").unwrap().running() && Instant::now() < limit {
        if let Some(reply) = s.inline_reply() {
            let _ = s.apply(reply);
        } else {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert!(
        s.commands
            .run("update")
            .unwrap()
            .end
            .as_ref()
            .unwrap()
            .exit
            .success()
    );
    assert!(!s.updates.running() && !s.updates.close);
}

#[test]
fn checking_only_service_and_command_does_not_warn_about_ssh_connections() {
    let (_, mut s) = sample();
    s.updates.window = true;
    s.inside.address("1", "db", 5432, false);
    let report = json!({"versions":{"app":"0.5.3","service":"0.5.2","command":"0.5.2"},
        "sizes":{"firecrab-host.tar.gz":10},"total":10});
    s.updates
        .checked("0.5.2", Some("0.5.3"), &report, Words::EN);
    assert!(s.update_work().is_none());
    assert!(s.unfinished().is_some());
}

#[test]
fn a_pending_power_probe_blocks_the_installer_until_cancelled() {
    let (_, mut s) = sample();
    let dir = tempfile::tempdir().unwrap();
    s.host
        .guests()
        .work
        .test_cache
        .set(dir.path().into())
        .unwrap();
    let request = s.pending_probe("1", None).unwrap();
    let _ = s.unfinished();
    let f = File::options()
        .read(true)
        .write(true)
        .open(dir.path().join("power.lock"))
        .unwrap();
    assert!(matches!(
        f.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let _ = s.checked_stop(request, vec!["1".into()]);
    let _ = s.answer_stop(request, false);
    let _ = s.unfinished();
    f.try_lock().unwrap();
}
