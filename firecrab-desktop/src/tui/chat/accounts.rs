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
        if let Some(progress) = self.step.download_line(w) {
            return middle(&crate::tui::meter(progress), room);
        }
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
            Availability::NoLogin | Availability::Unchecked => Self::Login,
            Availability::Missing | Availability::Old => Self::Install,
            Availability::Unsupported => Self::Retry,
        }
    }
}

pub(super) struct Field {
    vm: String,
    provider: Provider,
    china: bool,
    api: bool,
    pub(super) edit: Edit,
    addresses: Vec<&'static str>,
}

impl Field {
    fn draw(&self, s: &Screen<'_>, rows: &mut Rows, w: Words) {
        let p = self.provider;
        let region = p.entry().ids.len() == 4 || p.first() == Provider::Kimi;
        if region {
            let region = w.t(if self.china { "ai.china" } else { "ai.global" });
            let kind = if p.entry().ids.len() == 4 {
                if self.api {
                    " · API"
                } else {
                    w.t("ai.plan_key")
                }
            } else {
                ""
            };
            rows.text(4, format!("Tab  {region}  {kind}"), BOLD);
        }
        if let Some(url) = p.entry().keys.get(usize::from(self.china)) {
            for line in exact(url, s.w - 6) {
                rows.text(4, line, DIM);
            }
        }
        if !self.addresses.is_empty() {
            rows.text(4, format!("Tab  {}", self.addresses.join("  ")), DIM);
        }
        let value = match p.entry().sign_in {
            ai::SignIn::Address => self.edit.text.clone(),
            _ => "•".repeat(self.edit.text.chars().count().min(20)),
        };
        let title = match p.entry().sign_in {
            ai::SignIn::Address => w.t("sandbox.address"),
            ai::SignIn::Paste => w.t("scene.acct.enter"),
            ai::SignIn::Device => w.t("ai.login"),
            _ => w.t("ai.api_key"),
        };
        rows.text(4, middle(&format!("{title}  {value}▏"), s.w - 6), REVERSE);
        rows.text(
            4,
            format!(
                "Enter {}    Esc {}",
                w.t(if p.entry().sign_in == ai::SignIn::Paste {
                    "ai.confirm_code"
                } else {
                    "keys.confirm"
                }),
                w.t("word.cancel")
            ),
            DIM,
        );
    }
}

impl Tui {
    pub(super) fn credential_key(&mut self, key: KeyCode) -> Option<Effect> {
        let f = self.chat.credential.as_mut()?;
        match key {
            Esc => self.chat.credential = None,
            Tab | BackTab => {
                if !f.addresses.is_empty() {
                    let next = f.addresses[0];
                    f.addresses.rotate_left(1);
                    f.edit = Edit::new(next.into());
                } else if f.provider.entry().ids.len() == 4 {
                    if f.china {
                        f.api = !f.api;
                    }
                    f.china = !f.china;
                } else if f.provider.first() == Provider::Kimi {
                    f.china = !f.china;
                }
            }
            Enter => {
                if f.edit.text.trim().is_empty() && f.provider.first() != Provider::Kimi {
                    return Some(Effect::Redraw);
                }
                let f = self.chat.credential.take()?;
                let news = self.session.ai.as_mut()?.sign_in(
                    &f.vm,
                    f.provider,
                    ai::setup::Credentials {
                        value: f.edit.text,
                        china: f.china,
                        api: f.api,
                    },
                );
                self.ai_news(news);
            }
            _ if f.provider.first() != Provider::Kimi => {
                f.edit.key(key);
            }
            _ => {}
        }
        Some(Effect::Redraw)
    }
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
        let Some(vm) = self.session.chosen().cloned() else {
            return;
        };
        let Some(d) = &mut self.session.ai else {
            return;
        };
        let find = self
            .chat
            .provider_find
            .as_deref()
            .unwrap_or_default()
            .to_lowercase();
        rows.text(2, format!("/ {}  {find}", w.t("ai.find_provider")), DIM);
        let agents = d.account_rows(&vm.id);
        if vm.state != VmState::Running || matches!(agents, View::Off) {
            let open = self.chat.off.get(&Provider::Codex).copied().unwrap_or(true);
            let arrow = if open { "▾" } else { "▸" };
            rows.row(
                if open { "manage.hide" } else { "manage.show" },
                Act::OffList(Provider::Codex, open),
                vec![],
                false,
            )
            .put(
                2,
                format!("{arrow} {} {}", vm.short_name(), w.t("manage.off")),
                BOLD,
            );
            if open && let View::Ready(agents) = agents {
                for agent in agents
                    .iter()
                    .filter(|a| !matches!(a.state, Availability::Missing))
                {
                    rows.row(
                        ai::AGENT_OFF,
                        Act::OffRow(agent.provider, vm.id.clone()),
                        vec![],
                        false,
                    )
                    .put(
                        2,
                        format!("{} · {}", agent.provider.title(w), view::offline(agent, w)),
                        DIM,
                    );
                }
            }
            return;
        }
        let agents = match agents {
            View::Ready(a) => a,
            View::Failed(reason) => {
                rows.wrap(2, s.w - 4, &view::detail(&reason));
                return;
            }
            _ => {
                rows.text(2, w.t("guest.checking"), DIM);
                return;
            }
        };
        let x = (agents
            .iter()
            .map(|a| a.provider.title(w).width())
            .max()
            .unwrap_or(16)
            + 6)
        .min(s.w / 2);
        let mut more = false;
        for agent in &agents {
            let p = agent.provider;
            let mut name = p.title(w).to_owned();
            if p.number() > 1 {
                name.push_str(&format!(" {}", p.number()))
            }
            if !name.to_lowercase().contains(&find)
                && !agent
                    .email
                    .as_ref()
                    .is_some_and(|e| e.to_lowercase().contains(&find))
            {
                continue;
            }
            if !Provider::ALL[..10].contains(&p.first())
                && !matches!(agent.state, Availability::Ready(_))
                && find.is_empty()
                && !more
            {
                more = true;
                let arrow = if self.chat.providers { "▴" } else { "▾" };
                rows.row("ai.more_providers", Act::Providers, vec![], false)
                    .put(2, format!("{} {arrow}", w.t("ai.more_providers")), BOLD);
                if !self.chat.providers {
                    break;
                }
            }
            if agent.state == Availability::Unsupported {
                rows.text(2, format!("{name} · {}", w.t("ai.unsupported")), DIM);
                continue;
            }
            self.account_row(s, rows, x, &vm.id, &name, agent);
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

        let desk = self.session.ai.as_ref();
        let failed = matches!(agent.state, Availability::Ready(_))
            && desk.is_some_and(|d| d.models_failed(vm, p));
        let code = desk.and_then(|d| d.code_state(vm, p));
        let busy = desk.is_some_and(|d| d.busy_signing_in(vm, p) || d.preparing(vm, p));
        let login = self
            .chat
            .login
            .as_ref()
            .filter(|l| l.vm == vm && l.provider == p && code != Some(ai::CodeState::Checking));
        let setup = self.chat.setup.get(&(vm.to_owned(), p));
        let mut more = vec![];
        let (mark, key, act) = if login.is_some_and(|l| l.code.is_some()) {
            more.push((w.t("sandbox.copy_address").into(), Act::LoginCopy(false)));
            more.push((w.t("word.cancel").into(), action(Account::Cancel)));
            ("◐", "ai.login.copy", Account::CopyCode)
        } else if login.is_some() && p.entry().sign_in == ai::SignIn::Paste {
            more.push((w.t("sandbox.copy_address").into(), Act::LoginCopy(false)));
            more.push((w.t("word.cancel").into(), action(Account::Cancel)));
            ("◐", "scene.acct.enter", Account::Key)
        } else if busy || login.is_some() || setup.is_some() {
            if login.is_some() {
                more.push((w.t("sandbox.copy_address").into(), Act::LoginCopy(false)));
            }
            ("◐", "word.cancel", Account::Cancel)
        } else {
            let act = Account::for_state(&agent.state);
            let (mark, key) = match act {
                Account::Login | Account::Ready => {
                    if agent.state == Availability::Unchecked {
                        more.push((w.t(ai::AGENT_RETRY).into(), action(Account::Retry)));
                    }
                    more.push((w.t("ai.update").into(), action(Account::Install)));
                    if matches!(act, Account::Login) {
                        if p.entry().sign_in == ai::SignIn::DeviceOrKey {
                            more.push((w.t("ai.api_key").into(), action(Account::Key)))
                        }
                        ("!", "ai.login")
                    } else {
                        more.push((w.t("ai.logout").into(), action(Account::Logout)));
                        more.push((w.t("ai.another").into(), action(Account::Another)));
                        more.push((w.t("word.details").into(), action(Account::Details)));
                        ("●", "containers.more")
                    }
                }
                Account::Install if matches!(agent.state, Availability::Old) => ("!", "ai.update"),
                Account::Install => ("○", "ai.install_login"),
                _ => ("!", ai::AGENT_RETRY),
            };
            if failed {
                ("!", ai::AGENT_RETRY, Account::RefreshModels)
            } else {
                (mark, key, act)
            }
        };
        let line = rows.row(key, action(act), more, !matches!(act, Account::Ready));
        line.put(2, middle(name, x - 4), NORMAL);
        let (text, tone) = if self
            .session
            .ai
            .as_ref()
            .is_some_and(|d| d.rejected_key(vm, p))
        {
            (w.t("ai.bad_key").into(), view::Tone::Warn)
        } else if setup.is_some() {
            (w.t("guest.installing").into(), view::Tone::Now)
        } else if code == Some(ai::CodeState::Rejected) {
            (w.t("ai.bad_code").into(), view::Tone::Warn)
        } else if login.is_some() || busy {
            (w.t("ai.login.wait").into(), view::Tone::Plain)
        } else if failed {
            (w.t("ai.models_failed").into(), view::Tone::Warn)
        } else if matches!(
            agent.state,
            Availability::Missing | Availability::NoLogin | Availability::Unchecked
        ) {
            (p.entry().sign_in.label(w).into(), view::Tone::Plain)
        } else {
            view::agent(agent, w)
        };
        line.put(x, format!("{mark} {text}"), ink(s, tone));
        if let Some(field) = &self.chat.credential
            && field.vm == vm
            && field.provider == p
            && code != Some(ai::CodeState::Checking)
        {
            field.draw(s, rows, w);
        } else if let Some(login) = login {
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
        } else if let Availability::Ready(version) = &agent.state
            && let Some(d) = &self.session.ai
        {
            let usage = d.account_usage(vm, p);
            let open = self
                .chat
                .account_details
                .as_ref()
                .is_some_and(|(id, provider)| id == vm && *provider == p);
            if let Some(usage) = usage {
                gauges(rows, s, x, view::account_limits(usage, w), open);
            }
            if open {
                let details = view::account_details(version, usage, w);
                if !details.is_empty() {
                    rows.wrap(x, room, &details);
                }
            }
        }
    }

    pub(super) fn account(&mut self, vm: &str, p: Provider, a: Account) {
        if matches!(a, Account::Login | Account::Key | Account::Prepare) {
            self.session.choose(vm.to_owned());
            self.chat.providers |= !Provider::ALL[..10].contains(&p.first());
        }
        if matches!(a, Account::Key)
            || matches!(a, Account::Login)
                && (matches!(p.entry().sign_in, ai::SignIn::Key | ai::SignIn::Address)
                    || p.first() == Provider::Kimi)
        {
            self.open_ai_page(Page::Accounts);
            self.chat.credential = Some(Field {
                vm: vm.into(),
                provider: p,
                china: false,
                api: false,
                edit: Edit::default(),
                addresses: if p.first() == Provider::Local {
                    self.session
                        .ai
                        .as_ref()
                        .map(|d| d.local_addresses())
                        .unwrap_or_default()
                } else {
                    vec![]
                },
            });
            return;
        }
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
            Account::Another => {
                if let Some(next) = d.another(vm, p) {
                    self.account(vm, next, Account::Login);
                }
                return;
            }
            Account::Details => {
                let pair = (vm.to_owned(), p);
                self.chat.account_details =
                    (self.chat.account_details.as_ref() != Some(&pair)).then_some(pair);
                return;
            }
            Account::Key => return,
            Account::Retry => d.refresh_agents(vm),
            Account::RefreshModels => {
                d.refresh_models(vm, p);
                vec![]
            }
            Account::Login => self.session.account_action(vm, p, AccountAction::Login),
            Account::ConfirmLogout => self.session.account_action(vm, p, AccountAction::Logout),
            Account::Prepare => d.add_provider(vm, p),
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
fn gauges(rows: &mut Rows, s: &Screen<'_>, x: usize, values: Vec<view::Gauge>, details: bool) {
    let room = s.w.saturating_sub(x + 2);
    let cells = if s.w + s.left >= 80 { 20 } else { 10 };
    let columns = if room >= cells + 26 { 2 } else { 1 };
    let width = room / columns;
    let size = (cells / columns).min(width.saturating_sub(9));
    let bars: Vec<_> = values
        .iter()
        .filter_map(|g| g.percent.map(|n| (g, n)))
        .collect();
    for pair in bars.chunks(columns) {
        let line = rows.next();
        for (i, &(value, n)) in pair.iter().enumerate() {
            let start = x + i * width;
            let part = (size as f64 * n.clamp(0., 100.) / 100.).round() as usize;
            let style = if n >= 95. {
                s.colors.error()
            } else if n >= 80. {
                s.colors.attention()
            } else {
                NORMAL
            };
            let label = width.saturating_sub(size + value.value.width() + 3).min(12);
            if label == 0 {
                line.put(start, middle(&value.value, width), NORMAL);
                continue;
            }
            line.put(start, middle(&value.label, label), DIM);
            let bar = start + label + 1;
            line.put(bar, "━".repeat(part), style);
            line.put(bar + part, "─".repeat(size - part), DIM);
            line.put(bar + size + 1, &value.value, NORMAL);
        }
    }
    if details {
        for g in values {
            if let Some(reset) = g.reset {
                rows.wrap(x, room, &format!("{}  {reset}", g.label));
            }
        }
    }
}
