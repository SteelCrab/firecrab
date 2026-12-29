use super::{Action, Host, Msg, News, Session, Vm, VmState, Words, label, try_job};
use std::time::Duration;

#[derive(PartialEq)]
pub(crate) struct Deletion {
    pub id: String,
    pub name: String,
    pub stop: bool,
}

impl Session {
    pub(crate) fn deletion(&self, id: &str) -> Option<Deletion> {
        let vm = self.vm(id)?;
        let stop = matches!(vm.state, VmState::Running | VmState::Paused);
        if self.is_busy(id) || self.opening(id) || (!stop && !vm.state.can_start()) {
            return None;
        }
        Some(Deletion {
            id: id.into(),
            name: vm.name.clone(),
            stop,
        })
    }

    pub fn delete_question(&self, id: &str, name: &str) -> (String, String) {
        let (mut title, explanation) = self.words.delete(name);
        let mut text = if let Some(s) = self.snapshot().filter(|s| s.abilities.folder) {
            let mut text = explanation.to_owned();
            if s.folders.iter().any(|f| f.vm_id == id) {
                text.push(' ');
                text.push_str(self.words.of(label::FOLDER_LOSS));
            }
            text
        } else {
            self.words.t("command.vm delete.warning").to_owned()
        };
        if self
            .vm(id)
            .is_some_and(|vm| matches!(vm.state, VmState::Running | VmState::Paused))
        {
            title = self
                .words
                .fill("sandbox.stop_delete_title", &[("name", name)]);
            if let Some((_, warning)) = self.stop_question(id) {
                text.push(' ');
                text.push_str(&warning);
            }
        }
        (title, text)
    }

    #[must_use]
    pub(crate) fn confirm_delete(&mut self, request: &Deletion) -> Vec<News> {
        if self.deletion(&request.id).as_ref() != Some(request) {
            return Vec::new();
        }
        if !request.stop {
            return self.act(Action::Delete(request.id.clone()));
        }
        let Some(vm) = self.vm(&request.id).cloned() else {
            return Vec::new();
        };
        if self.writing_packages(&request.id) {
            // The delete confirmation already included this package warning.
            return self.stop_and_delete(vm);
        }
        self.check_stop(vec![vm], super::stopping::After::Delete)
            .unwrap_or_else(|text| vec![News::Said(text.into(), true)])
    }

    pub(super) fn stop_and_delete(&mut self, vm: Vm) -> Vec<News> {
        let save = self.needs_save(&vm) && self.can_save(&vm);
        let words = self.words;
        let key = vm.id.clone();
        self.busy.insert(key.clone(), Action::Stop(key.clone()));
        let progress = match &self.jobs {
            super::Jobs::Threads { send, .. } => Some(send.clone()),
            super::Jobs::Inline => None,
        };
        self.job(move |host| {
            let action = Action::Delete(key.clone());
            let result = try_job(|| {
                turn_off(host, &vm, words, save, "sandbox.not_deleted")?;
                if let Some(send) = progress {
                    send(Msg::Deleting(key.clone()));
                }
                host.act(&action)?;
                host.guests().removed(&vm);
                Ok(())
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

// Keep the same host and id through both operations. A successful stop request
// can precede the final state, particularly when a second client stopped it.
pub(super) fn turn_off(
    host: &dyn Host,
    vm: &Vm,
    words: Words,
    save: bool,
    failure: &'static str,
) -> Result<(), String> {
    let current = || {
        host.snapshot()
            .map_err(|e| match e {
                crate::host::Trouble::Other(text) => text,
                _ => words.notice(Some(&e)).1,
            })
            .map(|s| {
                s.vms
                    .into_iter()
                    .find(|v| v.id == vm.id && v.name == vm.name)
            })
    };
    if current()?.is_none_or(|v| v.state != vm.state || v.ipv4 != vm.ipv4) {
        return Err(words.fill("stop.changed", &[("sandbox", &vm.name)]));
    }
    if save {
        host.save_files(vm, Duration::from_secs(10))
            .map_err(|error| error.message(words))?;
    }
    host.act(&Action::Stop(vm.id.clone()))?;
    loop {
        match current()?.map(|v| v.state) {
            Some(VmState::Stopped) => return Ok(()),
            Some(VmState::Stopping) => std::thread::sleep(Duration::from_secs(1)),
            _ => return Err(words.t(failure).into()),
        }
    }
}
