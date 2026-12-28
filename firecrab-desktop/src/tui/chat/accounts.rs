use super::rows::Rows;
use super::transcript::exact;
use super::*;
use crate::tui::{dialog::Panel, screen::Button};
use ai::{Availability, View};

pub(super) struct Progress {
    step: ai::Step,
    start: Instant,
}

impl Progress {
    pub(super) fn new(step: ai::Step, now: Instant) -> Self {
        let elapsed = SystemTime::now()
            .duration_since(step.at)
            .unwrap_or_default();
        Self {
            step,
            start: now.checked_sub(elapsed).unwrap_or(now),
        }
    }

    pub(super) fn text(&self, room: usize, w: Words, now: Instant, reduced: bool) -> String {
        let dt = now.saturating_duration_since(self.start);
        let at = self.step.at.checked_add(dt).unwrap_or(self.step.at);
        let line = view::line_at(&self.step, at, w);
        let spin = if reduced {
            "◐"
        } else {
            ["◴", "◷", "◶", "◵"][(dt.as_millis() / 200 % 4) as usize]
        };
        let time = line.took.map(|t| format!("  {t}")).unwrap_or_default();
        let text = middle(&line.label, room.saturating_sub(time.width() + 2));
        format!("{spin} {text}{time}")
    }
}

fn size(setup: &ai::setup::Install, w: Words) -> String {
    setup.size.strip_prefix('≈').map_or_else(
        || setup.size.into(),
        |size| w.fill("tui.install.about", &[("size", size)]),
    )
}

impl Menu {
    pub(super) fn installer(&self) -> Option<Provider> {
        match self.entries.first()?.1 {
            Act::Account(_, p, Account::Prepare) => Some(p),
            _ => None,
        }
    }

    pub(super) fn confirming_logout(&self) -> bool {
        matches!(
            self.entries.first(),
            Some((_, Act::Account(_, _, Account::ConfirmLogout)))
        )
    }

    pub(super) fn confirmation(&self) -> bool {
        self.installer().is_some() || self.confirming_logout()
    }

    pub(super) fn draw_logout(&self, s: &mut Screen<'_>, w: Words) {
        let mut panel = Panel::new(s, 76);
        panel.text(&self.title, NORMAL);
        self.draw_choices(s, &panel, w.t("ai.logout"));
    }

    pub(super) fn draw_install(&self, s: &mut Screen<'_>, provider: Provider, w: Words) {
        let Some(setup) = ai::setup::install(provider) else {
            return;
        };
        let mut panel = Panel::new(s, 76);
        panel.text(&format!("{} {}", setup.program, setup.version), BOLD);
        panel.text(&size(&setup, w), NORMAL);
        let source = if self.source {
            setup.url.to_owned()
        } else {
            format!("{}   ? {}", setup.host, w.t("word.more"))
        };
        for piece in exact(&source, panel.room()) {
            panel.row(piece, Some(Hit::Chat(Act::Source)));
        }
        panel.text(setup.terms, DIM);
        let title = if self.title.width() + 6 > s.w {
            w.t("ai.install")
        } else {
            &self.title
        };
        self.draw_choices(s, &panel, title);
    }

    fn draw_choices(&self, s: &mut Screen<'_>, panel: &Panel, title: &str) {
        let targets = [Hit::Chat(Act::Menu(0)), Hit::Chat(Act::Menu(1))];
        let choices = [0, 1].map(|i| Button::choice(&self.entries[i].0, i == self.at, &targets[i]));
        panel.draw(s, title, &choices, 0, 1, 1);
    }
}

impl Account {
    pub(super) fn for_state(state: &Availability) -> Self {
        match state {
            Availability::Ready(_) => Self::Ready,
            Availability::NoLogin => Self::Login,
            Availability::Missing | Availability::Old => Self::Install,
            Availability::Unchecked => Self::Retry,
        }
    }
}

fn agent_for(agents: &View<Vec<ai::Agent>>, p: Provider) -> Option<&ai::Agent> {
    let View::Ready(list) = agents else {
        return None;
    };
    list.iter().find(|a| a.provider == p)
}

impl Tui {
    fn install_question(&mut self, vm: &str, p: Provider) {
        let Some(setup) = ai::setup::install(p) else {
            return;
        };
        let w = self.words;
        let agent = setup.program;
        let title = w.fill("ai.install_here", &[("agent", agent)]);
        let install = w.fill(
            "tui.install.action",
            &[("agent", agent), ("size", &size(&setup, w))],
        );
        self.menu_ai(
            title,
            vec![
                (install, Act::Account(vm.into(), p, Account::Prepare)),
                (w.t("word.cancel").into(), Act::Back),
            ],
        );
    }

    pub(super) fn accounts(&mut self, s: &Screen<'_>, rows: &mut Rows) {
        let w = self.words;
        rows.wrap(
            2,
            s.w - 4,
            &format!(
                "{} {}",
                w.t("ai.accounts.where"),
                w.t("ai.accounts.private")
            ),
        );
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        if snapshot.vms.is_empty() {
            return;
        }
        let vms: Vec<_> = snapshot
            .vms
            .iter()
            .map(|vm| (vm.id.clone(), vm.short_name(), vm.state == VmState::Running))
            .collect();
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let mut running = vec![];
        let mut stopped = vec![];
        let mut x = 16;
        for (id, name, on) in vms {
            x = x.max(name.width() + 5);
            let agents = d.agents(&id);
            if on && !matches!(agents, View::Off) {
                running.push((id, name, agents));
            } else {
                stopped.push((id, name, agents));
            }
        }
        let x = x.min(s.w / 3);
        for p in [Provider::Codex, Provider::Claude] {
            if s.h >= 24 {
                rows.next();
            }
            let count = running
                .iter()
                .filter_map(|(_, _, agents)| agent_for(agents, p))
                .filter(|a| matches!(a.state, Availability::Ready(_)))
                .count();
            let name = view::provider(p);
            let heading = rows.next();
            heading.put(2, name, BOLD);
            if count > 0 {
                heading.put(3 + name.width(), count.to_string(), DIM);
            }
            for (vm, name, agents) in &running {
                if matches!(agents, View::Ready(_)) {
                    if let Some(agent) = agent_for(agents, p) {
                        self.account_row(s, rows, x, vm, name, agent);
                    }
                    continue;
                }
                let line = rows.next();
                line.put(2, middle(name, x - 4), DIM);
                if let View::Failed(reason) = agents {
                    line.put(x, "!", s.colors.error());
                    rows.wrap(x, s.w - x - 2, &view::detail(reason));
                } else {
                    line.put(x, w.t("guest.checking"), DIM);
                }
            }
            if stopped.is_empty() {
                continue;
            }
            let open = self.chat.off.get(&p).copied().unwrap_or(running.is_empty());
            let arrow = if open { "▾" } else { "▸" };
            rows.row(
                if open { "manage.hide" } else { "manage.show" },
                Act::OffList(p, open),
                vec![],
                false,
            )
            .put(
                2,
                format!("{arrow} {} {}", w.t("manage.off"), stopped.len()),
                BOLD,
            );
            if !open {
                continue;
            }
            for (vm, name, agents) in &stopped {
                let old = agent_for(agents, p).map(|a| view::offline(a, w));
                let text = old.as_deref().unwrap_or_else(|| w.t(ai::AGENT_OFF));
                let line = rows.row(ai::AGENT_OFF, Act::OffRow(p, vm.clone()), vec![], false);
                line.put(2, middle(name, x - 4), DIM);
                let mut parts = crate::tui::screen::wrap(text, s.w - x - 4).into_iter();
                if let Some(first) = parts.next() {
                    line.put(x, format!("○ {first}"), DIM);
                }
                for part in parts {
                    rows.text(x + 2, part, DIM);
                }
            }
        }
        if !self.chat.setup.is_empty()
            && !self.covered
            && self.dialog.is_none()
            && self.chat.menu.is_none()
        {
            self.chat.animate =
                Some(self.now + Duration::from_millis(if self.reduced { 1000 } else { 200 }));
        }
    }

    fn account_row(
        &self,
        s: &Screen<'_>,
        rows: &mut Rows,
        x: usize,
        vm: &str,
        name: &str,
        agent: &ai::Agent,
    ) {
        let w = self.words;
        let p = agent.provider;
        let room = s.w - x - 2;
        let action = |a| Act::Account(vm.to_owned(), p, a);

        let login = self
            .chat
            .login
            .as_ref()
            .filter(|l| l.vm == vm && l.provider == p);
        let setup = self.chat.setup.get(&(vm.to_owned(), p));
        let mut more = vec![];
        let (mark, key, act) = if login.is_some_and(|l| l.code.is_some()) {
            more.push((w.t("sandbox.copy_address").into(), Act::LoginCopy(false)));
            more.push((w.t("word.cancel").into(), action(Account::Cancel)));
            ("◐", "ai.login.copy", Account::CopyCode)
        } else if login.is_some() || setup.is_some() {
            if login.is_some() {
                more.push((w.t("sandbox.copy_address").into(), Act::LoginCopy(false)));
            }
            ("◐", "word.cancel", Account::Cancel)
        } else {
            let act = Account::for_state(&agent.state);
            let (mark, key) = match act {
                Account::Login | Account::Ready => {
                    more.push((w.t("ai.update").into(), action(Account::Install)));
                    if matches!(act, Account::Login) {
                        ("!", "ai.login")
                    } else {
                        more.push((w.t("ai.logout").into(), action(Account::Logout)));
                        ("●", "containers.more")
                    }
                }
                Account::Install if matches!(agent.state, Availability::Old) => ("!", "ai.update"),
                Account::Install => ("○", "ai.install"),
                _ => ("!", ai::AGENT_RETRY),
            };
            (mark, key, act)
        };
        let line = rows.row(key, action(act), more, !matches!(act, Account::Ready));
        line.put(2, middle(name, x - 4), NORMAL);
        let (text, tone) = if setup.is_some() {
            (w.t("guest.installing").into(), view::Tone::Now)
        } else if login.is_some() {
            (w.t("ai.login.wait").into(), view::Tone::Plain)
        } else {
            view::agent(agent, w)
        };
        line.put(x, format!("{mark} {text}"), ink(s, tone));
        if let Some(login) = login {
            rows.wrap(x, room, w.t("ai.login.enter"));
            for part in exact(&login.url, room) {
                rows.text(x, part, NORMAL);
            }
            rows.next()
                .button(x, w.t("sandbox.copy_address"), BOLD, Act::LoginCopy(false));
            if let Some(code) = &login.code {
                let row = rows.next();
                row.button(x, code, REVERSE.patch(BOLD), Act::LoginCopy(true));
                let cancel = w.t("word.cancel");
                rows.next().button(
                    s.w.saturating_sub(2 + cancel.width()),
                    cancel,
                    BOLD,
                    action(Account::Cancel),
                );
            }
        } else if let Some(progress) = setup {
            let start = if s.w < 60 { 4 } else { x };
            let text = progress.text(s.w - start - 1, w, self.now, self.reduced);
            rows.text(start, text, DIM);
        } else if matches!(agent.state, Availability::Ready(_))
            && let Some(d) = &self.session.ai
            && let Some(usage) = d
                .chats(vm)
                .iter()
                .filter(|h| h.provider == p)
                .find_map(|h| d.shown(&h.chat)?.usage.as_ref())
        {
            let account = ai::Usage {
                limits: usage.limits.clone(),
                cost: usage.cost,
                ..Default::default()
            };
            gauges(rows, s, x, view::gauges(&account, SystemTime::now(), w));
        }
    }

    pub(super) fn account(&mut self, vm: &str, p: Provider, a: Account) {
        if matches!(a, Account::Install) {
            self.install_question(vm, p);
            return;
        }
        if matches!(a, Account::Logout) {
            let Some(sandbox) = self.session.vm(vm) else {
                return;
            };
            let w = self.words;
            let question = w.fill(
                "ai.logout.confirm",
                &[("agent", view::provider(p)), ("vm", &sandbox.name)],
            );
            self.menu_ai(
                question,
                vec![
                    (
                        w.t("ai.logout").into(),
                        Act::Account(vm.into(), p, Account::ConfirmLogout),
                    ),
                    (w.t("word.cancel").into(), Act::Back),
                ],
            );
            return;
        }
        if matches!(a, Account::CopyCode) {
            if let Some(login) = self
                .chat
                .login
                .as_ref()
                .filter(|l| l.vm == vm && l.provider == p)
            {
                self.chat.private_copy = login.code.clone();
            }
            return;
        }
        if matches!(a, Account::Login | Account::Prepare) {
            self.open_ai_page(Page::Accounts);
        }
        let Some(d) = &mut self.session.ai else {
            return;
        };
        use crate::session::AccountAction;
        let news = match a {
            Account::Retry => d.refresh_agents(vm),
            Account::Login => self.session.account_action(vm, p, AccountAction::Login),
            Account::ConfirmLogout => self.session.account_action(vm, p, AccountAction::Logout),
            Account::Prepare => self.session.account_action(vm, p, AccountAction::Install),
            Account::Cancel => {
                self.session.account_action(vm, p, AccountAction::Cancel);
                self.cancel_wait(vm, p);
                self.clear_login(vm, p);
                vec![]
            }
            Account::Install | Account::Ready | Account::Logout | Account::CopyCode => return,
        };
        if news
            .iter()
            .any(|event| matches!(event, crate::ai::News::AiNeedsOn { .. }))
            && self.session.vm(vm).is_some_and(|v| v.state.can_start())
        {
            self.act(crate::host::Action::Start(vm.to_owned()));
        }
        self.ai_news(news);
    }
}
fn gauges(rows: &mut Rows, s: &Screen<'_>, x: usize, values: Vec<view::Gauge>) {
    let size = if s.w + s.left >= 80 { 20 } else { 10 };
    let room = s.w - x - 2;
    let label = values
        .iter()
        .filter(|v| v.percent.is_some())
        .map(|v| v.label.width())
        .max()
        .unwrap_or(0)
        .min(room.saturating_sub(size + 7));
    let mut counts = vec![];
    for value in values {
        let Some(n) = value.percent else {
            if let Some(reset) = value.reset {
                rows.wrap(x, room, &format!("{}  {reset}", value.label));
            } else {
                counts.push(format!("{} {}", value.label, value.value));
            }
            continue;
        };
        let part = ((size as f64 * n.clamp(0., 100.) / 100.).round() as usize).min(size);
        let style = if n >= 95. {
            s.colors.error()
        } else if n >= 80. {
            s.colors.attention()
        } else {
            NORMAL
        };
        let line = rows.next();
        line.put(x, middle(&value.label, label), DIM);
        let bar = x + label + 1;
        line.put(bar, "━".repeat(part), style);
        line.put(bar + part, "─".repeat(size - part), DIM);
        let end = bar + size + 1;
        line.put(end, &value.value, NORMAL);
        if let Some(reset) = value.reset {
            if end + value.value.width() + reset.width() + 3 <= s.w {
                line.put(end + value.value.width() + 2, reset, DIM);
            } else {
                rows.wrap(x, room, &reset);
            }
        }
    }
    if !counts.is_empty() {
        rows.wrap(x, room, &counts.join(" · "));
    }
}
