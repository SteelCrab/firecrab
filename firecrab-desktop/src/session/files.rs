use super::{Msg, News, Session, Vm, VmState, try_job};
use crate::commands::Line;
use crate::host::Action;
use std::time::Duration;

impl Session {
    pub(super) fn needs_save(&self, vm: &Vm) -> bool {
        self.snapshot().is_some_and(|s| !s.abilities.orderly_stop)
            && matches!(vm.state, VmState::Running | VmState::Paused)
    }

    pub(super) fn can_save(&self, vm: &Vm) -> bool {
        vm.state == VmState::Running && vm.ipv4.is_some() && self.host.can_save_files()
    }

    pub(super) fn save_before_command(&mut self, line: Line) -> Vec<News> {
        let Some(snapshot) = self.snapshot() else {
            return self.after_command_save(line, false);
        };
        let targets: Vec<_> = snapshot
            .vms
            .iter()
            .filter(|vm| {
                line.path != "vm stop"
                    || line
                        .args
                        .last()
                        .is_some_and(|id| *id == vm.id || *id == vm.name)
            })
            .filter(|vm| self.needs_save(vm))
            .cloned()
            .collect();
        if targets.is_empty() {
            let service = line.path != "vm stop";
            return self.after_command_save(line, service);
        }
        if line.path == "vm stop" && targets.iter().any(|vm| self.is_busy(&vm.id)) {
            return self.after_command_save(line, false);
        }
        self.save_files(targets, Some(line))
    }

    pub(super) fn save_files(&mut self, vms: Vec<Vm>, line: Option<Line>) -> Vec<News> {
        self.saving.extend(vms.iter().map(|vm| vm.id.clone()));
        self.job(move |host| {
            let mut saved = true;
            for vm in &vms {
                if vm.state != VmState::Running || vm.ipv4.is_none() {
                    saved = false;
                    continue;
                }
                saved &= matches!(
                    try_job(|| host.save_files(vm, Duration::from_secs(10))),
                    Ok(Ok(()))
                );
            }
            Msg::FilesSaved { vms, line, saved }
        })
    }

    pub(super) fn after_save(
        &mut self,
        vms: Vec<Vm>,
        line: Option<Line>,
        saved: bool,
    ) -> Vec<News> {
        for vm in &vms {
            self.saving.remove(&vm.id);
        }
        let current = vms.iter().all(|old| {
            self.vm(&old.id).is_some_and(|vm| {
                vm.name == old.name && vm.state == old.state && vm.ipv4 == old.ipv4
            })
        });
        if let Some(line) = line {
            let covered = line.path == "vm stop"
                || self.snapshot().is_some_and(|s| {
                    s.vms
                        .iter()
                        .filter(|vm| self.needs_save(vm))
                        .all(|vm| vms.iter().any(|old| old.id == vm.id))
                });
            return self.after_command_save(line, current && covered && saved);
        }
        let Some(vm) = vms.first().filter(|_| current) else {
            return Vec::new();
        };
        if !saved {
            self.unsaved.insert(vm.id.clone());
            self.tray_stop = Some(vm.id.clone());
            let (title, warning) = self.words.stop(&vm.name);
            return vec![News::Said(format!("{title} {warning}"), true)];
        }
        self.begin_action(Action::Stop(vm.id.clone()), true)
    }
}
