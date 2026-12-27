//! A launcher names a sandbox, but a pending start belongs to one particular VM.

use super::{Action, Msg, News, Session, VmState, inside, try_job};

#[derive(PartialEq)]
pub(super) struct Pending {
    name: String,
    id: String,
    pub(super) vm: Option<String>,
}

impl Session {
    fn wait_for_app(&mut self, app: Pending) {
        if !self.launchers.contains(&app) {
            self.launchers.push(app);
        }
    }

    pub(super) fn open_app(&mut self, name: String, id: String) -> Vec<News> {
        if self.state.is_none() {
            self.wait_for_app(Pending { name, id, vm: None });
            return Vec::new();
        }
        let candidates: Vec<_> = self
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|vm| vm.name == name)
            .map(crate::guest::Place::from)
            .collect();
        if candidates.is_empty() {
            return vec![News::Said(self.words.t("guest.unknown").into(), true)];
        }
        let words = self.words;
        self.job(move |host| {
            let result =
                try_job(|| host.guests().registered(&name, &candidates, &id, words)).flatten();
            Msg::LauncherChecked { name, id, result }
        })
    }

    pub(super) fn launch_app(&mut self, name: String, vm: String, id: String) -> Vec<News> {
        let Some(row) = self.vm(&vm).filter(|row| row.name == name) else {
            return vec![News::Said(self.words.t("guest.unknown").into(), true)];
        };
        if row.state == VmState::Running {
            if self.inside.act(&vm, inside::Act::Registered(id)).is_none() {
                return vec![News::Said(self.words.t("apps_busy").into(), true)];
            }
            return Vec::new();
        }
        let start = row.state.can_start() && !self.is_busy(&vm) && !self.opening(&vm);
        if !start
            && row.state != VmState::Starting
            && !matches!(self.doing(&vm), Some(Action::Start(_)))
        {
            return vec![News::Said(self.state_text(row).into(), true)];
        }
        self.wait_for_app(Pending {
            name,
            id,
            vm: Some(vm.clone()),
        });
        if start {
            return self.act(Action::Start(vm));
        }
        Vec::new()
    }

    pub(super) fn resume_launchers(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        for app in std::mem::take(&mut self.launchers) {
            let Some(vm) = &app.vm else {
                news.extend(self.open_app(app.name, app.id));
                continue;
            };
            match self.vm(vm).filter(|v| v.name == app.name) {
                Some(row) if row.state == VmState::Running => {
                    news.extend(self.launch_app(app.name, row.id.clone(), app.id));
                }
                Some(row)
                    if row.state == VmState::Starting
                        || matches!(self.doing(vm), Some(Action::Start(_))) =>
                {
                    self.wait_for_app(app)
                }
                Some(row) => news.push(News::Said(self.state_text(row).into(), true)),
                None => news.push(News::Said(self.words.t("guest.unknown").into(), true)),
            }
        }
        news
    }
}
