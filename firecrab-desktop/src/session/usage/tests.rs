use super::*;
use crate::mock::usage::history;
use crate::mock::{Mock, vm};
use crate::session::Jobs;
use std::sync::Arc;

#[test]
fn hidden_pages_and_a_slow_read_do_not_start_another_request() {
    let mut state = State::default();
    let now = Instant::now();
    assert!(!state.request(now, false));
    assert!(state.request(now, true));
    assert!(!state.request(now + INTERVAL, true));
    assert!(!state.request(now + 3 * INTERVAL, false));
    assert!(!state.request(now + 4 * INTERVAL, true));
    state.receive(None);
    assert!(state.request(now + 5 * INTERVAL, true));
    state.receive(None);
    assert!(!state.request(now + 5 * INTERVAL + Duration::from_secs(2), true));
}

#[test]
fn a_bar_at_ninety_percent_uses_text_as_well_as_ink() {
    let w = Words::EN;
    let r = Reading::processor(Some(90.), "4".into(), vec![]);
    assert_eq!(r.label(w, false), "90% High");
    assert!(!Reading::space(w, Some(89), 100).full);
    assert!(Reading::space(w, Some(90), 100).full);
}

#[test]
fn the_order_changes_only_on_a_click_for_one_twelve_and_sixty_rows() {
    for n in [1, 12, 60] {
        let host = Arc::new(Mock::sample());
        let vms = (0..n)
            .map(|i| {
                vm(
                    &i.to_string(),
                    &format!("build-{i}"),
                    "alpine",
                    VmState::Running,
                )
            })
            .collect::<Vec<_>>();
        host.state
            .lock()
            .unwrap()
            .as_mut()
            .unwrap()
            .vms
            .clone_from(&vms);
        let mut session = Session::new(host, Jobs::Inline, Words::EN);
        let _ = session.refresh();
        session.poll_usage(Instant::now(), true);
        for (i, vm) in vms.iter().enumerate() {
            session.usage.vms.get_mut(&vm.id).unwrap().cpu_usage_percent = Some(i as f32);
        }
        session.sort_usage(0);
        let sorted = session
            .usage_rows()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(sorted.len(), n);
        assert_eq!(sorted[0].id, vms[n - 1].id);
        session.usage.vms.get_mut("0").unwrap().cpu_usage_percent = Some(100.);
        assert_eq!(session.usage_rows(), sorted.iter().collect::<Vec<_>>());
        session.sort_usage(0);
        assert_eq!(session.usage_rows(), vms.iter().collect::<Vec<_>>());
    }
}

#[test]
fn late_reads_and_short_hides_only_leave_gaps_where_samples_are_missing() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let samples = history(60, 10.);
    let mut data = UsageResponse {
        vms: vec![],
        host: Default::default(),
    };
    let start = Instant::now();
    for (end, hide) in [(49, false), (52, true), (59, false)] {
        let at = start + INTERVAL * end;
        if hide {
            session.poll_usage(at - INTERVAL, false);
        }
        assert!(session.usage.request(at, true));
        data.host.usage_history = samples[..=end as usize].to_vec();
        session.usage.receive(Some(data.clone()));
        assert_eq!(
            session.host_usage()[0].line.iter().flatten().count(),
            end as usize + 1
        );
    }
    data.host.usage_history.drain(44..54);
    session.usage.receive(Some(data));
    let [cpu, ..] = session.host_usage();
    assert_eq!(cpu.line.len(), 60);
    assert!(cpu.line[43].is_some() && cpu.line[54].is_some());
    assert!(cpu.line[44..54].iter().all(Option::is_none));
}

#[test]
fn a_lost_service_cancels_the_poll_deadline_until_a_snapshot_returns() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let now = Instant::now();
    assert_eq!(session.poll_usage(now, true), Some(now + INTERVAL));
    let _ = session.apply(Msg::Snapshot(Err(crate::host::Trouble::ServiceOff)));
    assert_eq!(session.poll_usage(now + INTERVAL * 2, true), None);
    let _ = session.refresh();
    assert_eq!(
        session.poll_usage(now + INTERVAL * 2, true),
        Some(now + INTERVAL * 3)
    );
}

#[test]
fn only_three_consecutive_failures_clear_host_and_sandbox_readings() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let vm = session.vm("1").unwrap().clone();
    for i in 0..2 {
        session.poll_usage(Instant::now() + INTERVAL * i, true);
        for _ in 0..2 {
            session.usage.receive(None);
            assert!(!session.host_usage()[0].now.is_empty());
            assert!(!session.vm_usage(&vm)[2].now.is_empty());
        }
    }
    session.usage.receive(None);
    assert!(session.host_usage()[0].now.is_empty());
    assert!(session.vm_usage(&vm)[2].now.is_empty());
}

#[test]
fn changing_hosts_drops_the_numbers_and_ignores_an_outstanding_reply() {
    use crate::{commands::Form, host::Host};
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let now = Instant::now();
    session.poll_usage(now, true);
    assert!(!session.host_usage()[0].now.is_empty());
    assert!(session.usage.request(now + INTERVAL, true));
    let late = mock.usage();
    session.load_catalog();
    session.open_form(Form::new(
        session
            .commands
            .catalog()
            .unwrap()
            .command("host use")
            .unwrap(),
    ));
    session.set_field("<NAME>", "office");
    let form = session.commands.form.as_mut().unwrap();
    assert!(form.check());
    let line = form.line();
    session.run(line);
    assert!(session.host_usage()[0].now.is_empty() && session.usage.vms.is_empty());
    session.usage.receive(late);
    assert!(session.host_usage()[0].now.is_empty());
    session.poll_usage(now + INTERVAL, true);
    assert!(!session.host_usage()[0].now.is_empty());
}

#[test]
fn stopped_guests_have_only_disk_and_unknown_is_distinct_from_zero() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host, Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let off = session.vm("2").unwrap().clone();
    assert!(session.vm_usage(&off)[2].ratio.is_none());
    session.poll_usage(Instant::now(), true);
    let [cpu, memory, disk] = session.vm_usage(&off);
    assert_eq!(cpu.now, "Off");
    assert!(cpu.detail(Words::EN).is_empty());
    assert!(memory.now.is_empty() && cpu.line.is_empty());
    assert!(disk.ratio.is_some());
    let w = Words::EN;
    assert_eq!(Reading::space(w, Some(0), 100).ratio, Some(0.));
    assert!(!Reading::space(w, Some(89), 100).full);
    assert!(Reading::space(w, Some(90), 100).full);
    assert!(Reading::space(w, None, 100).now.is_empty());
}
