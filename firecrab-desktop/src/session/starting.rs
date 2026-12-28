use super::{Action, Session, Vm, VmState};
use std::collections::HashMap;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Starts {
    since: HashMap<String, Instant>,
    next: Option<Instant>,
}

impl Session {
    pub(super) fn starting(&mut self, id: &str) {
        self.starts
            .since
            .entry(id.into())
            .or_insert_with(Instant::now);
    }

    pub(super) fn observe_starts(&mut self) {
        let Some(Ok(snapshot)) = &self.state else {
            return;
        };
        let mut previous = std::mem::take(&mut self.starts.since);
        for vm in &snapshot.vms {
            if vm.state.turning_on()
                || vm.state == VmState::Stopping
                || matches!(self.doing(&vm.id), Some(Action::Start(_) | Action::Stop(_)))
                || (vm.state.can_start() && self.opening(&vm.id))
            {
                let since = previous.remove(&vm.id).unwrap_or_else(Instant::now);
                self.starts.since.insert(vm.id.clone(), since);
            }
        }
    }

    pub(crate) fn start_tick(&mut self, now: Instant) -> bool {
        if self.starts.since.is_empty() || self.starts.next.is_some_and(|t| now < t) {
            return false;
        }
        self.starts.next = Some(now + Duration::from_secs(1));
        true
    }

    pub(crate) fn step(&self, vm: &Vm) -> Option<&'static str> {
        if vm.state != VmState::Starting {
            return None;
        }
        Some(self.words.t(match vm.startup_step.as_deref()? {
            "preparingDisk" => "power.disk",
            "generatingConfig" => "power.config",
            "startingProcess" => "power.process",
            "configuringNetwork" => "power.network",
            _ => return None,
        }))
    }

    pub(crate) fn progress(&self, vm: &Vm) -> Option<String> {
        let since = self.starts.since.get(&vm.id)?;
        Some(self.progress_at(vm, since.elapsed().as_secs()))
    }

    fn progress_at(&self, vm: &Vm, seconds: u64) -> String {
        let mut text = self.state_text(vm).to_owned();
        text.push_str(" · ");
        if seconds >= 60 {
            text.push_str(&self.words.count("unit.minutes", seconds / 60));
            text.push(' ');
        }
        text.push_str(&self.words.count("unit.seconds", seconds % 60));
        text
    }

    pub(crate) fn wait_text(&self, vm: &Vm) -> Option<String> {
        let mut text = self.progress(vm)?;
        if let Some(step) = self.step(vm) {
            text.push_str(" · ");
            text.push_str(step);
        }
        Some(text)
    }
}

#[test]
fn the_time_keeps_counting_after_three_minutes_and_stops_when_running() {
    use crate::host::Host;
    let host = std::sync::Arc::new(crate::mock::Mock::sample());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Starting;
    let mut session = Session::new(host.clone(), super::Jobs::Inline, crate::words::Words::KO);
    let _ = session.refresh();
    assert_eq!(
        session.progress_at(session.vm("1").unwrap(), 192),
        "켜는 중 · 3분 12초"
    );
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Running;
    let _ = session.apply(super::Msg::Snapshot(host.snapshot()));
    assert_eq!(session.progress(session.vm("1").unwrap()), None);
}

#[test]
fn turning_off_reports_elapsed_time_until_stopped() {
    use crate::host::Host;
    let host = std::sync::Arc::new(crate::mock::Mock::sample());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopping;
    let mut session = Session::new(host.clone(), super::Jobs::Inline, crate::words::Words::EN);
    let _ = session.refresh();
    let vm = session.vm("1").unwrap();
    assert!(
        session
            .progress(vm)
            .is_some_and(|s| s.starts_with(session.state_text(vm)) && s.contains(" · "))
    );
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
    let _ = session.apply(super::Msg::Snapshot(host.snapshot()));
    assert_eq!(session.progress(session.vm("1").unwrap()), None);
}
