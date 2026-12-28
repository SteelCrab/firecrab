use super::{Action, News, Session, VmState};
use crate::ai::{self, Provider};

#[derive(Clone, Copy)]
pub(crate) enum AccountAction {
    Login,
    Logout,
    Install,
    Cancel,
}

impl Session {
    pub(crate) fn account_action(
        &mut self,
        vm: &str,
        provider: Provider,
        action: AccountAction,
    ) -> Vec<ai::News> {
        let key = (vm.to_owned(), provider);
        if matches!(action, AccountAction::Cancel) {
            self.accounts.remove(&key);
            if let Some(desk) = &mut self.ai {
                desk.cancel_setup(vm, provider);
            }
            return Vec::new();
        }
        let Some(desk) = &mut self.ai else {
            return Vec::new();
        };
        let events = match action {
            AccountAction::Login => desk.login(vm, provider),
            AccountAction::Logout => desk.logout(vm, provider),
            AccountAction::Install => desk.prepare(vm, provider),
            AccountAction::Cancel => return Vec::new(),
        };
        if events
            .iter()
            .any(|event| matches!(event, ai::News::AiNeedsOn { .. }))
            && let Some(row) = self.vm(vm)
            && (row.state.turning_on()
                || row.state.can_start()
                || matches!(self.doing(vm), Some(Action::Start(_))))
        {
            self.accounts.insert(key, (row.name.clone(), action));
        }
        events
    }

    pub(super) fn resume_accounts(&mut self) -> Vec<News> {
        let mut news = Vec::new();
        for ((id, p), (name, action)) in std::mem::take(&mut self.accounts) {
            let Some(vm) = self.vm(&id).filter(|v| v.name == name) else {
                continue;
            };
            if vm.state == VmState::Running {
                news.extend(
                    self.account_action(&id, p, action)
                        .into_iter()
                        .map(News::Ai),
                );
            } else if vm.state.turning_on() || matches!(self.doing(&id), Some(Action::Start(_))) {
                self.accounts.insert((id, p), (name, action));
            }
        }
        news
    }
}
