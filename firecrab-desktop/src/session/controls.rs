//! The actions on a sandbox, in display order, for all three interfaces.
use super::{Action, Msg, News, Session, Vm, VmState, edit::Wish, label};
use serde::Serialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Control {
    Terminal,
    Start,
    Stop,
    Restart,
    Log,
    Rename,
    Icon,
    Resources,
    Copy,
    Delete,
}

#[derive(Serialize)]
pub(crate) struct Entry {
    pub name: Control,
    pub key: &'static str,
    pub enabled: bool,
    pub separate: bool,
}

#[derive(Serialize)]
pub(crate) struct Power {
    pub on: bool,
    pub moving: bool,
    pub enabled: bool,
}

impl Session {
    pub(crate) fn power(&self, vm: &Vm) -> Power {
        use VmState::*;
        Power {
            on: matches!(vm.state, Running | Pausing | Paused | Resuming | Stopping),
            moving: self.kernels.restarting(vm)
                || vm.state.moving()
                || matches!(self.doing(&vm.id), Some(Action::Start(_) | Action::Stop(_)))
                || (vm.state.can_start() && self.opening(&vm.id)),
            enabled: matches!(vm.state, Running | Paused | Created | Stopped)
                && !self.is_busy(&vm.id)
                && !self.opening(&vm.id),
        }
    }

    pub(crate) fn sandbox_menu(&self, vm: &Vm) -> Vec<Entry> {
        use Control::*;
        let mut entries = Vec::with_capacity(8);
        let mut add = |name, key, enabled, separate| {
            entries.push(Entry {
                name,
                key,
                enabled,
                separate,
            });
        };
        let free = !self.is_busy(&vm.id) && !self.opening(&vm.id) && !vm.state.moving();
        let off = vm.state.can_start();
        if off {
            add(Start, label::TURN_ON, free, false);
            add(Terminal, label::ON_AND_TERMINAL, free, false);
        } else {
            let on = free && matches!(vm.state, VmState::Running | VmState::Paused);
            add(
                Terminal,
                label::TERMINAL,
                free && vm.state == VmState::Running,
                false,
            );
            add(Stop, label::TURN_OFF, on, false);
            add(
                Restart,
                "containers.restart",
                on && !self.network_missing(vm),
                false,
            );
        }
        add(
            Log,
            "kernels.log",
            self.console_log(&vm.id, false).is_some(),
            false,
        );
        let edit = free && vm.state != VmState::Unknown;
        add(Rename, "controls.rename", edit && !vm.stack_managed(), true);
        add(Icon, "icon.change", true, false);
        add(Resources, "controls.resources", edit, false);
        if self.ssh.command(&vm.id).is_some() {
            add(Copy, "ssh.copy_command", true, true);
        }
        add(
            Delete,
            if off {
                label::DELETE_SANDBOX
            } else {
                label::STOP_DELETE_MENU
            },
            self.deletion(&vm.id).is_some(),
            true,
        );
        entries
    }

    pub(crate) fn sandbox_ids(&self) -> Vec<String> {
        self.snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .map(|v| v.id.clone())
            .collect()
    }

    pub(crate) fn restart_sandbox(&mut self, id: &str) -> Vec<News> {
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        if !matches!(vm.state, VmState::Running | VmState::Paused)
            || self.is_busy(id)
            || self.opening(id)
            || self.network_missing(vm)
        {
            return Vec::new();
        }
        if self.pending_edit(id) {
            return self.restart_edit(id);
        }
        self.check_stop(
            vec![vm.clone()],
            super::stopping::After::Restart(Wish::default()),
        )
        .unwrap_or_else(|text| vec![News::Said(text.into(), true)])
    }

    // An older CLI requires at least one change with vm update --restart.
    pub(super) fn restart_unchanged(&mut self, vm: Vm) -> Vec<News> {
        let key = vm.id.clone();
        let words = self.words;
        let mut action = Action::Stop(key.clone());
        self.busy.insert(key.clone(), action.clone());
        self.starting(&key);
        let progress = match &self.jobs {
            super::Jobs::Threads { send, .. } => Some(send.clone()),
            super::Jobs::Inline => None,
        };
        self.job(move |host| {
            let result = super::try_job(|| {
                super::deletion::turn_off(host, &vm, words, false, "web.changed")?;
                action = Action::Start(key.clone());
                if let Some(send) = progress {
                    send(Msg::StartingAfterStop(key.clone()));
                }
                host.act(&action)
            })
            .flatten();
            Msg::Done {
                key,
                action,
                result,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mock::Mock,
        session::{Jobs, networks::Lock},
        words::Words,
    };
    use std::sync::Arc;

    fn setup() -> (Mock, Session) {
        let host = Mock::sample();
        let mut s = Session::new(Arc::new(host.clone()), Jobs::Inline, Words::EN);
        let _ = s.refresh();
        (host, s)
    }

    #[test]
    fn entries_follow_the_power_state_and_stack_lock() {
        use Control::*;
        let (_, s) = setup();
        let mut vm = s.vm("1").unwrap().clone();
        let entries = |vm: &Vm| {
            s.sandbox_menu(vm)
                .into_iter()
                .map(|e| (e.name, e.separate))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            entries(&vm),
            [
                (Terminal, false),
                (Stop, false),
                (Restart, false),
                (Log, false),
                (Rename, true),
                (Icon, false),
                (Resources, false),
                (Delete, true)
            ]
        );
        vm.state = VmState::Stopped;
        assert_eq!(
            entries(&vm),
            [
                (Start, false),
                (Terminal, false),
                (Log, false),
                (Rename, true),
                (Icon, false),
                (Resources, false),
                (Delete, true)
            ]
        );
        vm.network_lock = Some(Lock {
            kind: "stack".into(),
            name: None,
        });
        assert!(
            !s.sandbox_menu(&vm)
                .iter()
                .find(|e| e.name == Rename)
                .unwrap()
                .enabled
        );
        assert!(
            s.sandbox_menu(&vm)
                .iter()
                .find(|e| e.name == Resources)
                .unwrap()
                .enabled
        );
        for state in [VmState::Unknown, VmState::Error, VmState::Stopping] {
            vm.state = state;
            assert!(!s.power(&vm).enabled);
        }
        vm.state = VmState::Paused;
        assert!(s.power(&vm).enabled && s.power(&vm).on);
    }

    #[test]
    fn a_rename_checks_the_list_again_and_only_writes_the_name() {
        let (host, mut s) = setup();
        let mut draft = s.draft(s.vm("1").unwrap());
        draft.cpu = 2;
        let _ = s.save_edit(draft);
        let before = s.vm("1").unwrap().cpu;
        let mut row = s.draft(s.vm("1").unwrap());
        for name in ["", "legacy", &"a".repeat(64)] {
            row.name = name.into();
            assert!(s.edit_problem(&row).is_some());
            let _ = s.rename(&row);
            assert_eq!(s.vm("1").unwrap().name, "dev");
        }
        row.name = "x".repeat(63);
        let _ = s.rename(&row);
        assert_eq!(s.vm("1").unwrap().name, row.name);
        assert_eq!(s.vm("1").unwrap().cpu, before);
        assert!(s.pending_edit("1"));
        host.state.lock().unwrap().as_mut().unwrap().vms.remove(0);
        let _ = s.refresh();
        let _ = s.rename(&row);
        assert!(s.vm("1").is_none());
        assert_eq!(s.vm("2").unwrap().name, "legacy");
    }

    #[test]
    fn a_failed_stop_during_restart_does_not_offer_to_turn_on_the_sandbox() {
        let (host, mut s) = setup();
        *host.failure.lock().unwrap() = Some("stop failed".into());
        let news = s.restart_sandbox("1");
        assert!(matches!(&host.asked()[..], [Action::Stop(_)]));
        assert!(news.iter().any(|n| matches!(n, News::Failed(issue)
            if matches!(&issue.goal, Some(Action::Stop(id)) if id == "1")
                && issue.title == s.action_issue(&Action::Stop("1".into()), "stop failed").title
        )));
    }

    #[test]
    fn rename_explains_why_a_busy_or_moving_sandbox_kept_its_name() {
        for moving in [false, true] {
            let (host, mut s) = setup();
            let mut row = s.draft(s.vm("1").unwrap());
            row.name = "other".into();
            if moving {
                host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopping;
                let _ = s.refresh();
            } else {
                s.busy.insert("1".into(), Action::Stop("1".into()));
            }
            let news = s.rename(&row);
            assert!(
                matches!(&news[..], [News::Said(text, true)] if text == Words::EN.t("web.busy"))
            );
            assert_eq!(s.vm("1").unwrap().name, "dev");
            assert!(host.asked().is_empty());
        }
    }

    #[test]
    fn restart_without_an_edit_stops_before_it_starts() {
        let (host, mut s) = setup();
        let _ = s.restart_sandbox("1");
        assert!(
            matches!(&host.asked()[..], [Action::Stop(a),Action::Start(b)] if a=="1" && b=="1")
        );
    }
}
