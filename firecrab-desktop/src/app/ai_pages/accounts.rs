use super::*;
use crate::look::grid;
use ai::{Agent, SignIn};

#[derive(Default)]
pub(super) struct Form {
    pub(super) filter: Option<TextInput>,
    pub(super) open: Option<(String, Provider)>,
    pub(super) more: bool,
    pub(super) field: Option<TextInput>,
    addresses: Option<Vec<&'static str>>,
    pub(super) china: bool,
    pub(super) api: bool,
}

impl Form {
    fn toggle(&mut self, vm: &str, p: Provider) {
        let pair = (vm.to_owned(), p);
        self.open = (self.open.as_ref() != Some(&pair)).then_some(pair);
        self.field = None;
        self.addresses = None;
        self.china = false;
        self.api = false;
    }
}

fn choice(ui: &mut Ui, at: Rect, id: Id, labels: [&str; 2], second: &mut bool) {
    let parts = [(id.with(0), labels[0], None), (id.with(1), labels[1], None)];
    if let Some(i) = choices::segments(
        ui,
        at,
        &parts,
        Some(usize::from(*second)),
        choices::Mode::Bar,
    ) {
        *second = i == 1;
        ui.repaint();
    }
}

impl Desktop {
    pub(super) fn accounts(&mut self, ui: &mut Ui, r: &mut Rect) {
        let w = self.words;
        let Some(vm) = self.session.chosen().cloned() else {
            text(ui, r, w.t("containers.none"));
            return;
        };
        let off: Vec<_> = self
            .session
            .snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|v| v.state.can_start())
            .cloned()
            .collect();
        self.account_list(ui, r, &vm);
        if !off.is_empty() {
            self.off_group(ui, r, &off.iter().collect::<Vec<_>>(), vm.state.can_start());
        }
    }

    fn account_list(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm) {
        let w = self.words;
        let t = ui.theme;
        let Some(desk) = self.session.ai.as_mut() else {
            return;
        };
        if vm.state != VmState::Running {
            if let View::Ready(rows) = desk.account_rows(&vm.id)
                && let Some(agent) = rows
                    .iter()
                    .filter(|a| !matches!(a.state, Availability::Missing))
                    .max_by_key(|a| a.known)
            {
                quiet(ui, r, &view::offline(agent, w));
            }
            return;
        }
        let rows = match desk.accounts(&vm.id) {
            View::Ready(rows) => rows,
            View::Failed(_) => {
                if flat_action(ui, Id::of("refresh-accounts"), *r, w.t("word.try_again")) {
                    self.tell(|d| d.refresh_agents(&vm.id))
                }
                r.y += 36.;
                return;
            }
            _ => {
                work::spinner(ui, r.with_w(28.).with_h(28.));
                r.y += 36.;
                return;
            }
        };
        let form = &self.chats.pages.form;
        let filter = form
            .filter
            .as_ref()
            .map(|s| s.content().trim().to_lowercase())
            .unwrap_or_default();
        let more = form.more;
        let dark = self.dark(ui);
        let mut groups = std::collections::HashSet::new();
        let action = look::button_width(ui, w.t("ai.add"));
        let mut count = 0;
        for a in &rows {
            let p = a.provider;
            let connected = matches!(a.state, Availability::Ready(_));
            if filter.is_empty() {
                if !connected
                    && !more
                    && !Provider::ALL[..10].contains(&p.first())
                    && self.chats.pages.form.open.as_ref() != Some(&(vm.id.clone(), p))
                {
                    continue;
                }
            } else if !p.title(w).to_lowercase().contains(&filter)
                && !a
                    .email
                    .as_deref()
                    .unwrap_or_default()
                    .to_lowercase()
                    .contains(&filter)
            {
                continue;
            }
            let key = Id::of(("account", &vm.id, p));
            let pair = (vm.id.clone(), p);
            let opened = self.chats.pages.form.open.as_ref() == Some(&pair);
            if count != 0 {
                ui.p.fill(r.with_h(1.), t.line);
            }
            count += 1;
            if connected && groups.insert(p.first()) {
                let title = grid::Row::new(r.with_h(grid::PICTURE_ROW), action);
                Icon::model(p, "").paint(ui.p, title.icon, dark, t.ink);
                ui.caption(title.title(), p.title(w), ui.style().weight(600), t.ink);
                if look::icon_button(
                    ui,
                    Id::of(("setup", &vm.id, p)).with("another"),
                    title.end,
                    Icon::Plus,
                    w.t("ai.another"),
                    false,
                    true,
                ) && let Some(provider) =
                    self.session.ai.as_mut().and_then(|d| d.another(&vm.id, p))
                {
                    self.chats.pages.form.toggle(&vm.id, provider);
                    self.chats.pages.form.more = true;
                    ui.repaint();
                }
                r.y += grid::PICTURE_ROW;
                ui.p.fill(r.with_h(1.), t.line);
            }
            let row = r.with_h(grid::PICTURE_ROW);
            let cells = grid::Row::new(row, action);
            r.y += row.h;
            if ui.hovered(key) {
                ui.p.rounded(row.pad(0., 3.), 7., t.hover)
            }
            let supported = a.state != Availability::Unsupported;
            let mut toggle =
                sidebar::hit(ui, key, row.with_w(row.w - grid::LAST), w.t("word.details"));
            if !connected {
                let busy = self
                    .session
                    .ai
                    .as_ref()
                    .is_some_and(|d| d.busy_signing_in(&vm.id, p) || d.preparing(&vm.id, p))
                    || matches!(self.chats.setup.get(&pair), Some(Setup::Login(..)));
                let at = cells.end;
                if look::icon_button(
                    ui,
                    key.with("add"),
                    at,
                    Icon::Plus,
                    w.t("ai.add"),
                    false,
                    supported && !busy,
                ) {
                    if !opened {
                        self.chats.pages.form.toggle(&vm.id, p);
                    }
                    if a.state == Availability::NoLogin
                        && matches!(
                            p.entry().sign_in,
                            SignIn::ChatGpt
                                | SignIn::Claude
                                | SignIn::Device
                                | SignIn::Matching
                                | SignIn::Paste
                        )
                        && p.first() != Provider::Kimi
                    {
                        self.account_action(&vm.id, p, AccountAction::Login)
                    }
                    ui.repaint();
                }
                if !supported {
                    ui.tooltip(key.with("add"), at, w.t("ai.unsupported"));
                } else if p.entry().sign_in == SignIn::DeviceOrKey {
                    ui.tooltip(key.with("add"), at, w.t("ai.code_key"));
                }
                Icon::model(p, "").paint(ui.p, cells.icon, dark, t.ink);
                let title = p.title(w);
                let style = ui.style().weight(600);
                let value = cut(ui, title, cells.title().w - 6., style);
                ui.caption(cells.title(), &value, style, t.ink);
                if value != title {
                    ui.tooltip(key.with("name"), cells.title(), title);
                }
                let hint = if a.state == Availability::Unchecked {
                    w.t("ai.accounts.unchecked")
                } else {
                    p.entry().sign_in.label(w)
                };
                let color = if a.state == Availability::Unchecked {
                    t.red
                } else {
                    t.muted
                };
                if busy {
                    work::spinner(ui, cells.state.with_w(24.).center_v(24.));
                } else {
                    ui.caption(
                        cells.state.with_w(cells.button.right() - cells.state.x),
                        hint,
                        ui.style().with_size(12.),
                        color,
                    );
                }
            } else {
                let numbered = rows
                    .iter()
                    .filter(|a| a.provider.first() == p.first())
                    .count()
                    > 1;
                let name = a.email.clone().unwrap_or_else(|| {
                    if numbered {
                        format!("#{}", p.number())
                    } else {
                        vm.short_name()
                    }
                });
                let style = ui.style();
                let value = cut(ui, &name, cells.title().w - 8., style);
                ui.caption(cells.title(), &value, style, t.ink);
                if value != name {
                    ui.tooltip(key.with("name"), cells.title(), &name);
                }
                let at = cells.state.with_w(cells.button.right() - cells.state.x);
                if !opened
                    && self
                        .session
                        .ai
                        .as_ref()
                        .is_some_and(|d| d.models_failed(&vm.id, p))
                {
                    let failure = w.t("ai.models_failed");
                    let style = ui.style().with_size(12.);
                    let short = cut(ui, failure, at.w, style);
                    ui.caption(at, &short, style, t.red);
                    ui.tooltip(key.with("failure"), at, failure);
                } else {
                    self.account_limits(ui, at, vm, p);
                }
                let details = key.with("details");
                if look::menu(
                    ui,
                    key.with("more"),
                    cells.end,
                    (Icon::More, w.of(label::MORE)),
                    &[look::Entry::new(details, w.t("word.details"), true)],
                    self.appearance,
                    &mut self.menu,
                ) == Some(details)
                {
                    toggle = true;
                }
            }
            if supported && toggle {
                self.chats.pages.form.toggle(&vm.id, p);
                ui.repaint();
            }
            if opened {
                let mut detail = r.inset(grid::FIRST, 0., 0., 0.);
                self.open_account(ui, &mut detail, vm, a);
                r.y = detail.y + 12.;
            }
        }
        if filter.is_empty() {
            let mut row = r.with_h(44.);
            ui.p.fill(row.with_h(1.), t.line);
            if sidebar::press(ui, Id::of("more-providers"), row) {
                self.chats.pages.form.more = !more;
                ui.repaint();
            }

            ui.p.icon(
                if more { Icon::Up } else { Icon::Down }.id(),
                row.cut_right(17.).center_v(15.),
                t.muted,
            );
            ui.caption(row, w.t("ai.more_providers"), ui.style(), t.muted);
            r.y += 44.;
        } else if count == 0 {
            r.y += 10.;
            quiet(ui, r, w.t("command.not_found"));
        }
    }

    fn open_account(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, a: &Agent) {
        let p = a.provider;
        let pair = (vm.id.clone(), p);
        let key = Id::of(("setup", &vm.id, p));
        let w = self.words;
        let t = ui.theme;
        let mut row = r.with_h(32.);
        let signing = self
            .session
            .ai
            .as_ref()
            .is_some_and(|d| d.busy_signing_in(&vm.id, p));
        let code_state = self
            .session
            .ai
            .as_ref()
            .and_then(|d| d.code_state(&vm.id, p));
        if code_state != Some(ai::CodeState::Checking)
            && let Some(Setup::Login(url, code)) = self.chats.setup.get(&pair)
        {
            let url = url.clone();
            if right(
                ui,
                &mut row,
                key.with("open"),
                w.t("ai.open_login"),
                Kind::Soft,
                true,
            ) {
                self.open_link(url)
            }
            if let Some(code) = code {
                let mut left = row.cut_left(112.);
                ui.label(
                    left,
                    code,
                    ui.style().with_size(17.).mono().weight(600),
                    t.ink,
                );
                if look::button(
                    ui,
                    key.with("copy"),
                    row.cut_left(72.).center_v(28.),
                    w.t("word.copy"),
                    Kind::Soft,
                    true,
                ) {
                    ui.p.clipboard().write(code.clone());
                }
                left = row.cut_left(24.);
                work::spinner(ui, left);
            }
            r.y += 37.;
            if p.entry().sign_in == SignIn::Paste {
                if code_state == Some(ai::CodeState::Rejected) {
                    ui.label(r.with_h(25.), w.t("ai.bad_code"), ui.style(), t.danger_bg);
                    r.y += 28.;
                }
                self.credential(ui, r, vm, p);
            }
            if flat_action(ui, key.with("cancel"), *r, w.t("word.cancel")) {
                self.account_action(&vm.id, p, AccountAction::Cancel);
                self.chats.setup.remove(&pair);
            }
            r.y += 29.;
            return;
        }
        let failed = match self.chats.setup.get(&pair) {
            Some(Setup::Failed(_)) => true,
            Some(Setup::Installing(steps)) => steps
                .last()
                .is_some_and(|s| s.state == ai::StepState::Failed),
            _ => false,
        };
        if failed {
            if right(
                ui,
                &mut row,
                key.with("retry"),
                w.t("word.try_again"),
                Kind::Soft,
                true,
            ) {
                self.chats.setup.remove(&pair);
                self.tell(|d| d.refresh_agents(&vm.id));
            }
            let message = match self.chats.setup.get(&pair) {
                Some(Setup::Failed(reason)) if reason == "ai.forwarding" => "ai.forwarding",
                Some(Setup::Failed(reason)) if reason == "ai.login.timeout" => "ai.login.timeout",
                _ => "ai.login.failed",
            };
            ui.label(row, w.t(message), ui.style(), t.danger_bg);
            r.y += 37.;
            return;
        }
        if signing
            || code_state == Some(ai::CodeState::Checking)
            || matches!(self.chats.setup.get(&pair), Some(Setup::Installing(_)))
            || self
                .session
                .ai
                .as_ref()
                .is_some_and(|d| d.preparing(&vm.id, p))
        {
            work::spinner(ui, row.cut_left(24.));
            if right(
                ui,
                &mut row,
                key.with("cancel"),
                w.t("word.cancel"),
                Kind::Quiet,
                true,
            ) {
                self.account_action(&vm.id, p, AccountAction::Cancel);
                self.chats.setup.remove(&pair);
            }
            r.y += 36.;
            return;
        }
        match a.state {
            Availability::Ready(ref version) => {
                let usage = self
                    .session
                    .ai
                    .as_ref()
                    .and_then(|desk| desk.account_usage(&vm.id, p));
                let detail = view::account_details(version, usage, w);
                if !detail.is_empty() {
                    quiet(ui, r, &detail);
                    row = r.with_h(32.);
                }
                if self
                    .session
                    .ai
                    .as_ref()
                    .is_some_and(|d| d.rejected_key(&vm.id, p))
                {
                    if right(
                        ui,
                        &mut row,
                        key.with("logout"),
                        w.t("ai.logout"),
                        Kind::Soft,
                        true,
                    ) {
                        self.account_action(&vm.id, p, AccountAction::Logout);
                    }
                    ui.label(row, w.t("ai.bad_key"), ui.style(), t.danger_bg);
                    r.y += 36.;
                    self.credential(ui, r, vm, p);
                    return;
                } else if self
                    .session
                    .ai
                    .as_ref()
                    .is_some_and(|d| d.models_failed(&vm.id, p))
                {
                    if right(
                        ui,
                        &mut row,
                        key.with("models-retry"),
                        w.t("word.try_again"),
                        Kind::Soft,
                        true,
                    ) {
                        self.tell(|d| {
                            d.refresh_models(&vm.id, p);
                            vec![]
                        });
                    }
                    ui.label(row, w.t("ai.models_failed"), ui.style(), t.danger_bg);
                    r.y += 36.;
                } else if let Some(d) = &mut self.session.ai
                    && let View::Ready(models) = d.models(&vm.id, p)
                {
                    let mut at = r.with_h(27.);
                    let style = ui.style().with_size(12.);
                    for m in models.iter().take(8) {
                        let width = (ui.text(&m.name, style).width + 20.).min(r.w);
                        if at.w < width {
                            r.y += 33.;
                            at = r.with_h(27.);
                        }
                        let chip = at.cut_left(width);
                        ui.p.rounded(chip, 6., t.gray_soft);
                        ui.label(chip.pad(9., 0.), &m.name, style, t.ink2);
                        at.cut_left(6.);
                    }
                    if !models.is_empty() {
                        r.y += 34.;
                    }
                }
                row = r.with_h(32.);
                if right(
                    ui,
                    &mut row,
                    key.with("logout"),
                    w.t("ai.logout"),
                    Kind::Soft,
                    true,
                ) {
                    self.account_action(&vm.id, p, AccountAction::Logout);
                }
                r.y += 34.;
            }
            Availability::Missing | Availability::Old | Availability::Unsupported => {
                let id = key.with("ai.install");
                let update = a.state == Availability::Old;
                let text = w.t(if update {
                    "ai.update"
                } else {
                    "ai.install_login"
                });
                let which = row.with_w(look::button_width(ui, text));
                let supported = a.state != Availability::Unsupported;
                if look::button(ui, id, which, text, Kind::Soft, supported) {
                    self.tell(|d| {
                        if update {
                            d.prepare(&vm.id, p)
                        } else {
                            d.add_provider(&vm.id, p)
                        }
                    });
                }
                if let Some(info) = ai::setup::install(p) {
                    let tip = if supported {
                        format!("{} · {}", info.host, info.size)
                    } else {
                        w.t("ai.unsupported").into()
                    };
                    ui.tooltip(id, which, &tip);
                }
                r.y += 35.;
            }
            Availability::Unchecked => {
                if flat_action(ui, key.with(ai::AGENT_RETRY), row, w.t(ai::AGENT_RETRY)) {
                    self.tell(|d| d.refresh_agents(&vm.id));
                }
                r.y += 34.;
            }
            Availability::NoLogin => {
                if p.entry().ids.len() == 4 || p.first() == Provider::Kimi {
                    let form = &mut self.chats.pages.form;
                    choice(
                        ui,
                        row.cut_left((r.w * 0.5).min(165.)),
                        key.with("region"),
                        [w.t("ai.global"), w.t("ai.china")],
                        &mut form.china,
                    );
                    if p.entry().ids.len() == 4 {
                        row.cut_left(6.);
                        choice(
                            ui,
                            row.cut_left(144.),
                            key.with("plan"),
                            [w.t("ai.plan_key"), "API"],
                            &mut form.api,
                        );
                    }
                    r.y += 38.;
                }
                if p.entry().sign_in != SignIn::Key && p.entry().sign_in != SignIn::Address {
                    let id = key.with(login_key(p));
                    if flat_action(ui, id, *r, w.t(login_key(p))) {
                        if p.first() == Provider::Kimi {
                            let china = self.chats.pages.form.china;
                            self.tell(|d| {
                                d.sign_in(
                                    &vm.id,
                                    p,
                                    ai::setup::Credentials {
                                        china,
                                        ..Default::default()
                                    },
                                )
                            });
                        } else {
                            self.account_action(&vm.id, p, AccountAction::Login);
                        }
                    }
                    r.y += 35.;
                }
                if matches!(
                    p.entry().sign_in,
                    SignIn::Key | SignIn::DeviceOrKey | SignIn::Address
                ) {
                    self.credential(ui, r, vm, p);
                }
            }
        }
    }

    fn credential(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, p: Provider) {
        let w = self.words;
        let key = Id::of(("credential", &vm.id, p));
        let rejected = self
            .session
            .ai
            .as_ref()
            .is_some_and(|d| d.rejected_key(&vm.id, p));
        let form = &mut self.chats.pages.form;
        let local = p.entry().sign_in == SignIn::Address;
        let mut row = r.with_h(32.);
        if let Some(url) = p.entry().keys.get(usize::from(form.china)) {
            let label = w.t("ai.create_key");
            if row.w < 355. {
                if flat_action(ui, key.with("make"), row, label) {
                    self.open_link((*url).into());
                }
                r.y += 34.;
                row = r.with_h(32.);
            } else if right(ui, &mut row, key.with("make"), label, Kind::Quiet, true) {
                self.open_link((*url).into());
            }
        }
        let form = &mut self.chats.pages.form;
        let title = match p.entry().sign_in {
            SignIn::Address => "folder.connect",
            SignIn::Paste => "ai.confirm_code",
            _ => "ai.add",
        };
        let action = row.cut_right(look::button_width(ui, w.t(title)).max(72.));
        row.cut_right(8.);
        let field = form.field.get_or_insert_with(|| {
            TextInput::new(
                key,
                if local {
                    "http://127.0.0.1:11434/v1"
                } else {
                    ""
                },
                ui.style(),
                ui.theme.ink,
            )
        });
        if local {
            text_field(ui, field, row, None, true);
            let addresses = form.addresses.get_or_insert_with(|| {
                self.session
                    .ai
                    .as_ref()
                    .map(|d| d.local_addresses())
                    .unwrap_or_default()
            });
            for url in addresses {
                r.y += 33.;
                if flat_action(ui, key.with(*url), r.with_h(30.), url) {
                    field.set_content(url);
                }
            }
        } else {
            chat::question::private_field(ui, field, row);
            if field.content().is_empty() && !ui.has_focus(key) {
                ui.label(
                    row.pad(10., 0.),
                    w.t(if p.entry().sign_in == SignIn::Paste {
                        "scene.acct.enter"
                    } else {
                        "ai.api_key"
                    }),
                    ui.style(),
                    ui.theme.muted,
                );
            }
        }
        if look::button(
            ui,
            key.with("send"),
            action,
            w.t(title),
            Kind::Soft,
            !rejected && !field.content().trim().is_empty(),
        ) {
            let input = ai::setup::Credentials {
                value: field.content().trim().to_owned(),
                china: form.china,
                api: form.api,
            };
            form.field = None;
            ui.focus(None);
            self.tell(|d| d.sign_in(&vm.id, p, input));
        }
        r.y += 36.;
    }

    fn account_limits(&self, ui: &mut Ui, at: Rect, vm: &Vm, p: Provider) {
        let Some(usage) = self
            .session
            .ai
            .as_ref()
            .and_then(|d| d.account_usage(&vm.id, p))
        else {
            return;
        };
        let gauges = view::account_limits(usage, self.words);
        let gap = 16.;
        let width = (at.w - gap) / 2.;
        for (i, g) in gauges.iter().take(2).enumerate() {
            let line = at
                .with_w(width)
                .translate((width + gap) * i as f32, 0.)
                .center_v(28.);
            let style = ui.style().with_size(11.);
            let ink = tone(ui, self.dark(ui), g.tone);
            let mut text = line.with_h(18.);
            let pct = ui.text(&g.value, style).width.ceil();
            let value = text.cut_right(pct);
            let title = cut(ui, &g.label, (text.w - 3.).max(1.), style);
            ui.caption(text, &title, style, ui.theme.muted);
            ui.caption(value, &g.value, style, ink);
            let bar = line.with_h(4.).translate(0., 22.);
            ui.p.rounded(bar, 2., ui.theme.line);
            ui.p.rounded(
                bar.with_w(bar.w * (g.percent.unwrap_or_default() as f32 / 100.).clamp(0., 1.)),
                2.,
                ink,
            );
            let hint = if let Some(reset) = &g.reset {
                format!("{} · {reset}", g.label)
            } else {
                g.label.clone()
            };
            ui.tooltip(Id::of(("limit", &vm.id, p, i)), line, &hint);
        }
    }
}
