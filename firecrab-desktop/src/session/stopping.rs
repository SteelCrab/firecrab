use super::{Action, Msg, News, Session, Vm, VmState};
use crate::commands::Line;
use crate::guest::shell::{Limit, Shell};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Check {
    number: u64,
    requests: std::collections::VecDeque<Request>,
}

struct Request {
    number: u64,
    targets: Vec<Vm>,
    line: Option<Line>,
    writers: Vec<String>,
    #[cfg(feature = "window")]
    from_tray: bool,
}

impl Request {
    fn service(&self) -> Option<&Line> {
        self.line
            .as_ref()
            .filter(|line| line.path.starts_with("service "))
    }
}

impl Check {
    pub(super) fn busy(&self, id: &str) -> bool {
        self.requests
            .iter()
            .any(|r| r.service().is_none() && r.targets.iter().any(|vm| vm.id == id))
    }
}

fn working(shell: &dyn Shell, vm: &Vm, until: Instant) -> bool {
    let Some(time) = until.checked_duration_since(Instant::now()) else {
        return false;
    };
    let script = concat!(
        include_str!("../guest/apps/life.sh"),
        "\nworking >/dev/null || alive \"$root/working\"\n"
    );
    shell
        .run(&vm.into(), script, &[], Limit { time, bytes: 1024 })
        .is_ok_and(|out| out.code == 0)
}

impl Session {
    pub(crate) fn writing_packages(&self, id: &str) -> bool {
        self.inside.writing_packages(id)
            || self.ai.as_ref().is_some_and(|desk| {
                desk.screens.writing_packages(id)
                    || crate::ai::Provider::ALL
                        .into_iter()
                        .any(|provider| desk.preparing(id, provider))
            })
    }

    pub(super) fn save_warning(&self, vm: &Vm) -> bool {
        self.needs_save(vm) && (!self.can_save(vm) || self.unsaved.contains(&vm.id))
    }

    pub(super) fn package_question(&self, names: &str, save_warning: bool) -> (String, String) {
        let mut text = self.words.t("sandbox.breakage").to_owned();
        if save_warning {
            text.push(' ');
            text.push_str(self.words.of(crate::words::label::STOP_WARNING));
        }
        (
            self.words.fill("sandbox.changing", &[("sandbox", names)]),
            text,
        )
    }

    pub(super) fn stop_targets(&self, line: &Line) -> Vec<Vm> {
        self.snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|vm| matches!(vm.state, VmState::Running | VmState::Paused))
            .filter(|vm| {
                line.path.starts_with("service ")
                    || line
                        .args
                        .last()
                        .is_some_and(|id| *id == vm.id || *id == vm.name)
            })
            .cloned()
            .collect()
    }

    fn enqueue_stop(&mut self, targets: Vec<Vm>, line: Option<Line>) -> Result<u64, &'static str> {
        let busy = self.words.t("command.busy");
        if let Some(line) = &line {
            if !self.commands.can_run(&line.path) {
                return Err(busy);
            }
            self.commands.runs.remove(&line.path);
        }
        let request = Request {
            number: self.stop_check.number + 1,
            targets,
            line,
            writers: Vec::new(),
            #[cfg(feature = "window")]
            from_tray: false,
        };
        if request.service().is_none()
            && request
                .targets
                .iter()
                .any(|vm| self.is_busy(&vm.id) || self.opening(&vm.id))
        {
            return Err(busy);
        }
        if let Some(line) = &request.line {
            self.commands.opening.push(line.path.clone());
        }
        self.stop_check.number = request.number;
        self.stop_check.requests.push_back(request);
        Ok(self.stop_check.number)
    }

    pub(super) fn check_stop(
        &mut self,
        targets: Vec<Vm>,
        line: Option<Line>,
    ) -> Result<Vec<News>, &'static str> {
        let number = self.enqueue_stop(targets.clone(), line)?;
        let Some(access) = self.host.guests().access() else {
            return Ok(self.checked_stop(number, Vec::new()));
        };
        Ok(self.job(move |_| {
            // A service restart has one deadline for all running sandboxes.
            let until = Instant::now() + Duration::from_secs(3);
            let active = std::thread::scope(|scope| {
                let probes: Vec<_> = targets
                    .iter()
                    .filter(|v| v.state == VmState::Running && v.ipv4.is_some())
                    .map(|vm| scope.spawn(|| working(&access, vm, until).then(|| vm.id.clone())))
                    .collect();
                probes
                    .into_iter()
                    .filter_map(|p| p.join().ok().flatten())
                    .collect()
            });
            Msg::CheckedStop { number, active }
        }))
    }

    #[cfg(feature = "window")]
    pub(crate) fn mark_tray_stop(&mut self, id: &str) -> bool {
        let Some(request) = self
            .stop_check
            .requests
            .iter_mut()
            .find(|r| r.service().is_none() && r.targets.iter().any(|vm| vm.id == id))
        else {
            return false;
        };
        request.from_tray = true;
        !request.writers.is_empty()
    }

    #[cfg(feature = "window")]
    pub(crate) fn take_queued_tray_stop(&mut self) -> bool {
        self.stop_check
            .requests
            .iter_mut()
            .skip(1)
            .any(|r| !r.writers.is_empty() && std::mem::take(&mut r.from_tray))
    }

    #[cfg(feature = "window")]
    pub(crate) fn current_stop(&self) -> Option<(u64, bool)> {
        let request = self.stop_check.requests.front()?;
        (!request.writers.is_empty()).then_some((request.number, request.from_tray))
    }

    pub(super) fn checked_stop(&mut self, number: u64, active: Vec<String>) -> Vec<News> {
        let Some(i) = self
            .stop_check
            .requests
            .iter()
            .position(|r| r.number == number && r.writers.is_empty())
        else {
            return Vec::new();
        };
        self.finish_stop(i, Some(active))
    }

    pub(crate) fn stop_prompt(&self) -> Option<(u64, String, String)> {
        let request = self.stop_check.requests.front()?;
        if request.writers.is_empty() {
            return None;
        }
        let names = request
            .targets
            .iter()
            .filter(|vm| request.writers.contains(&vm.id))
            .map(|vm| vm.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let warning = request.targets.iter().any(|vm| {
            self.save_warning(vm)
                || self.needs_save(vm) && request.line.as_ref().is_some_and(|line| !line.save_files)
        });
        let (title, mut text) = self.package_question(&names, warning);
        if let Some(line) = &request.line {
            text.push('\n');
            text.push_str(&line.shown());
        }
        Some((request.number, title, text))
    }

    pub(crate) fn answer_stop(&mut self, number: u64, yes: bool) -> Vec<News> {
        if self
            .stop_check
            .requests
            .front()
            .is_none_or(|r| r.number != number || r.writers.is_empty())
        {
            return Vec::new();
        }
        self.finish_stop(0, yes.then(Vec::new))
    }

    fn finish_stop(&mut self, index: usize, active: Option<Vec<String>>) -> Vec<News> {
        let Some(mut request) = self.stop_check.requests.remove(index) else {
            return Vec::new();
        };
        if let Some(line) = &request.line {
            self.commands.opening.retain(|p| *p != line.path);
        }
        let Some(active) = active else {
            return Vec::new();
        };
        if let Some(line) = request.service() {
            request.targets = self.stop_targets(line);
        } else if let Some(old) = request.targets.iter().find(|old| {
            self.vm(&old.id).is_none_or(|vm| {
                vm.name != old.name || !matches!(vm.state, VmState::Running | VmState::Paused)
            })
        }) {
            return vec![News::Said(
                self.words.fill("stop.changed", &[("sandbox", &old.name)]),
                true,
            )];
        }

        let mut writers = Vec::new();
        for vm in &request.targets {
            if active.contains(&vm.id) || self.writing_packages(&vm.id) {
                writers.push(vm.id.clone());
            }
        }
        if writers.iter().any(|id| !request.writers.contains(id)) {
            if !request.writers.is_empty() {
                // A late answer to the first question must not approve the new one.
                self.stop_check.number += 1;
                request.number = self.stop_check.number;
            }
            request.writers = writers;
            if let Some(line) = &request.line {
                self.commands.opening.push(line.path.clone());
            }
            self.stop_check.requests.insert(index, request);
            return Vec::new();
        }
        if let Some(line) = request.line {
            return self.run_checked(line);
        }
        let Some(vm) = request.targets.first() else {
            return Vec::new();
        };
        self.begin_action(Action::Stop(vm.id.clone()), false)
    }

    pub(crate) fn confirmed_stop(&mut self, id: &str) -> Vec<News> {
        if self.writing_packages(id) {
            return self.begin_action(Action::Stop(id.into()), false);
        }
        self.act(Action::Stop(id.into()))
    }
}

#[cfg(test)]
impl Session {
    pub(crate) fn pending_probe(
        &mut self,
        id: &str,
        line: Option<Line>,
    ) -> Result<u64, &'static str> {
        let vm = self.vm(id).unwrap().clone();
        self.enqueue_stop(vec![vm], line)
    }

    pub(crate) fn foreign_write(&mut self, id: &str, line: Option<Line>) {
        if let Ok(number) = self.pending_probe(id, line) {
            let _ = self.checked_stop(number, vec![id.into()]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guest::shell::{End, Lack, Output, Place, Stop};
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct Probe(AtomicUsize);

    impl Shell for Probe {
        fn run(&self, _: &Place, script: &str, _: &[&str], limit: Limit) -> Result<Output, Lack> {
            assert!(script.contains("/var/lib/firecrab"));
            assert!(script.contains("working >/dev/null"));
            assert!(limit.time <= Duration::from_secs(3));
            if self.0.fetch_add(1, Ordering::Relaxed) == 0 {
                Ok(Output {
                    code: 0,
                    out: Vec::new(),
                    err: Vec::new(),
                })
            } else {
                Err(Lack::Timeout)
            }
        }

        fn follow(
            &self,
            _: &Place,
            _: &str,
            _: &[&str],
            _: &Stop,
            _: &mut dyn FnMut(crate::guest::shell::Line),
        ) -> End {
            unreachable!()
        }
    }

    #[test]
    fn two_sandboxes_keep_both_questions_and_a_repeat_is_one_request() {
        let mut session = Session::new(
            std::sync::Arc::new(crate::mock::Mock::sample()),
            super::super::Jobs::Inline,
            crate::words::Words::EN,
        );
        let _ = session.refresh();
        let first = session.vm("1").unwrap().clone();
        let second = session
            .snapshot()
            .unwrap()
            .vms
            .iter()
            .find(|v| v.id != first.id && v.state == VmState::Running)
            .unwrap()
            .clone();
        session.foreign_write(&first.id, None);
        session.foreign_write(&second.id, None);
        session.foreign_write(&first.id, None);
        let (n, title, ..) = session.stop_prompt().unwrap();
        assert!(title.contains(&first.name));
        let _ = session.answer_stop(n, false);
        let (next, title, ..) = session.stop_prompt().unwrap();
        assert!(title.contains(&second.name));
        let _ = session.answer_stop(next, false);
        assert!(session.stop_prompt().is_none());
    }

    #[test]
    fn the_oldest_question_comes_first_when_the_second_probe_answers_first() {
        let mut session = Session::new(
            std::sync::Arc::new(crate::mock::Mock::sample()),
            super::super::Jobs::Inline,
            crate::words::Words::EN,
        );
        let _ = session.refresh();
        let mut running = session
            .snapshot()
            .unwrap()
            .vms
            .iter()
            .filter(|v| v.state == VmState::Running);
        let a = running.next().unwrap().clone();
        let b = running.next().unwrap().clone();
        let one = session.enqueue_stop(vec![a.clone()], None).unwrap();
        let two = session.enqueue_stop(vec![b.clone()], None).unwrap();
        assert_eq!(
            session.enqueue_stop(vec![a.clone()], None).unwrap_err(),
            session.words.t("command.busy")
        );
        let _ = session.checked_stop(two, vec![b.id]);
        assert!(session.stop_prompt().is_none());
        let _ = session.checked_stop(one, vec![a.id]);
        assert_eq!(session.stop_prompt().unwrap().0, one);
        let _ = session.answer_stop(one, false);
        assert_eq!(session.stop_prompt().unwrap().0, two);
        let _ = session.answer_stop(two, false);
        assert!(session.stop_prompt().is_none());
    }

    #[test]
    fn an_address_change_or_pause_keeps_the_approval_for_the_same_sandbox() {
        for pause in [false, true] {
            let host = std::sync::Arc::new(crate::mock::Mock::sample());
            let mut session = Session::new(
                host.clone(),
                super::super::Jobs::Inline,
                crate::words::Words::EN,
            );
            let _ = session.refresh();
            session.foreign_write("1", None);
            let (number, ..) = session.stop_prompt().unwrap();
            let mut next = session.snapshot().unwrap().clone();
            if pause {
                next.vms[0].state = VmState::Paused;
            } else {
                next.vms[0].ipv4 = None;
            }
            let _ = session.apply(Msg::Snapshot(Ok(next)));
            let _ = session.answer_stop(number, true);
            assert_eq!(host.asked(), [Action::Stop("1".into())]);
        }
    }

    #[test]
    fn a_changed_sandbox_is_reported_after_a_check_or_a_confirmation_but_not_cancel() {
        for answer in [None, Some(true), Some(false)] {
            for change in 0..3 {
                let host = std::sync::Arc::new(crate::mock::Mock::sample());
                let mut session = Session::new(
                    host.clone(),
                    super::super::Jobs::Inline,
                    crate::words::Words::EN,
                );
                let _ = session.refresh();
                let vm = session.vm("1").unwrap().clone();
                let number = session.enqueue_stop(vec![vm], None).unwrap();
                if answer.is_some() {
                    let _ = session.checked_stop(number, vec!["1".into()]);
                }
                let mut next = session.snapshot().unwrap().clone();
                match change {
                    0 => next.vms.retain(|vm| vm.id != "1"),
                    1 => next.vms[0].name = "renamed".into(),
                    _ => next.vms[0].state = VmState::Stopped,
                }
                let _ = session.apply(Msg::Snapshot(Ok(next)));
                let news = match answer {
                    Some(yes) => session.answer_stop(number, yes),
                    None => session.checked_stop(number, Vec::new()),
                };
                if answer == Some(false) {
                    assert!(news.is_empty());
                } else {
                    assert!(matches!(news.as_slice(), [News::Said(text, true)]
                        if text == "Nothing was done: dev changed in the meantime. Try again."));
                }
                assert!(!session.is_busy("1"));
                assert!(host.asked().is_empty());
            }
        }
    }

    #[test]
    fn starting_and_stopping_other_sandboxes_does_not_cancel_a_service_request() {
        let host = std::sync::Arc::new(crate::mock::Mock::sample());
        let mut session = Session::new(
            host.clone(),
            super::super::Jobs::Inline,
            crate::words::Words::EN,
        );
        let _ = session.refresh();
        let _ = session.load_catalog();
        let form = crate::commands::Form::new(
            session
                .commands
                .catalog()
                .unwrap()
                .command("service restart")
                .unwrap(),
        );
        let line = form.line();
        let number = session
            .enqueue_stop(session.stop_targets(&line), Some(line))
            .unwrap();
        let mut next = session.snapshot().unwrap().clone();
        next.vms[1].state = VmState::Running;
        let _ = session.apply(Msg::Snapshot(Ok(next.clone())));
        let _ = session.checked_stop(number, vec!["1".into()]);
        assert_eq!(session.stop_prompt().unwrap().0, number);
        next.vms[2].state = VmState::Stopped;
        let _ = session.apply(Msg::Snapshot(Ok(next)));
        let _ = session.answer_stop(number, true);
        assert_eq!(host.lines().len(), 1);
    }

    #[test]
    fn a_busy_sandbox_does_not_discard_a_service_restart() {
        let host = std::sync::Arc::new(crate::mock::Mock::sample());
        let mut session = Session::new(
            host.clone(),
            super::super::Jobs::Inline,
            crate::words::Words::EN,
        );
        let _ = session.refresh();
        let _ = session.load_catalog();
        session.busy.insert("1".into(), Action::Start("1".into()));
        let form = crate::commands::Form::new(
            session
                .commands
                .catalog()
                .unwrap()
                .command("service restart")
                .unwrap(),
        );
        let _ = session.run(form.line());
        assert_eq!(host.lines().len(), 1);
    }

    #[test]
    fn a_stop_probes_once_and_an_unanswered_probe_does_not_block_it() {
        use crate::host::Host;
        let vm = crate::mock::Mock::sample()
            .snapshot()
            .unwrap()
            .vms
            .remove(0);
        let shell = Probe(AtomicUsize::new(0));
        assert!(working(
            &shell,
            &vm,
            Instant::now() + Duration::from_secs(3)
        ));
        assert!(!working(
            &shell,
            &vm,
            Instant::now() + Duration::from_secs(3)
        ));
        assert_eq!(shell.0.load(Ordering::Relaxed), 2);
    }
}
