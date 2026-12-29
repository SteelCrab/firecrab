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
fn the_scale_leaves_holes_for_missing_samples_and_pauses() {
    let samples = history(60, 10.);
    let mut state = State::default();
    state.gaps.push((samples[43].at_ms, samples[54].at_ms));
    let line = state.line(&samples);
    assert_eq!(line.len(), 60);
    assert!(line[43].is_some() && line[54].is_some());
    assert!(line[44..54].iter().all(Option::is_none));
    let two = vec![samples[0].clone(), samples[3].clone()];
    assert!(state.line(&two)[57..59].iter().all(Option::is_none));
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
