use std::sync::Arc;
use std::time::Instant;

use firecrab_desktop::host::{Action, VmState};
use firecrab_desktop::mock::Mock;
use firecrab_desktop::nav::Shelf;
use firecrab_desktop::session::inside::{Look, What};
use firecrab_desktop::session::{Jobs, Msg, News, Session};
use firecrab_desktop::words::Words;

fn stopped() -> (Arc<Mock>, Session) {
    let mock = Arc::new(Mock::sample());
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
    let session = Session::new(mock.clone(), Jobs::Inline, Words::EN);
    (mock, session)
}

fn launch(id: &str) -> Msg {
    Msg::OpenApp {
        vm: "dev".into(),
        id: id.into(),
    }
}

fn running(session: &mut Session) -> bool {
    session.inside.frame(
        Instant::now(),
        &[Look {
            vm: "1",
            what: What::Apps(Shelf::Installed),
        }],
    );
    session.inside.apps("1").known().is_some_and(|rows| {
        rows.iter()
            .any(|app| app.id == "gimp" && app.runs.is_some())
    })
}

#[test]
fn a_name_only_launcher_cannot_choose_between_two_identically_named_sandboxes() {
    let (host, mut session) = stopped();
    {
        let mut state = host.state.lock().unwrap();
        let snap = state.as_mut().unwrap();
        let mut other = snap.vms[0].clone();
        other.id = "replacement".into();
        snap.vms.push(other);
    }
    let _ = session.refresh();
    let news = session.apply(launch("gimp"));
    assert!(host.asked().is_empty());
    assert!(matches!(news.as_slice(),[News::Said(s,true)] if s==Words::EN.t("guest.unknown")));
}

#[test]
fn a_cold_launcher_waits_for_the_first_snapshot_and_turns_on_its_sandbox() {
    let (mock, mut session) = stopped();
    let _ = session.apply(launch("gimp"));
    assert!(mock.asked().is_empty());
    let _ = session.refresh();
    assert_eq!(mock.asked(), [Action::Start("1".into())]);
    assert!(running(&mut session));
}

#[test]
fn an_installed_app_without_a_launcher_cannot_even_start_the_sandbox() {
    let (mock, mut session) = stopped();
    let _ = session.refresh();
    for id in ["org.gnome.Calculator", "not-registered", "../gimp"] {
        let news = session.apply(launch(id));
        assert!(news.iter().any(|n| matches!(n, News::Said(_, true))));
    }
    assert!(mock.asked().is_empty());
}

#[test]
fn a_second_start_opens_the_registered_program_without_another_boot() {
    let (mock, mut session) = stopped();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Running;
    let _ = session.refresh();
    let _ = session.apply(launch("gimp"));
    assert!(mock.asked().is_empty());
    assert!(running(&mut session));
}

#[test]
fn a_failed_boot_does_not_open_the_program_on_a_later_unrelated_start() {
    let (mock, mut session) = stopped();
    let _ = session.refresh();
    *mock.failure.lock().unwrap() = Some("disk full".into());
    let result = session.apply(launch("gimp"));
    assert!(
        result
            .iter()
            .any(|n| matches!(n, News::Failed(issue) if issue.text=="disk full"))
    );
    *mock.failure.lock().unwrap() = None;
    let _ = session.act(Action::Start("1".into()));
    assert!(!running(&mut session));
}
