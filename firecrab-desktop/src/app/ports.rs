use super::*;
use crate::look::grid::{Caption, PICTURE_ROW, Row as Grid};
use crate::session::ports::{Protocol, Row, Rule, number, scope};

pub(super) struct Form {
    id: String,
    old: Option<Rule>,
    host: TextInput,
    guest: TextInput,
    manual: bool,
    protocol: Protocol,
}

impl Form {
    fn new(vm: &Vm, old: Option<Rule>) -> Self {
        let mut host = inside::input(Id::of("port-host"), "");
        let mut guest = inside::input(Id::of("port-guest"), "");
        if let Some(rule) = old {
            host.set_content(&rule.host.to_string());
            guest.set_content(&rule.guest.to_string());
        }
        Self {
            id: vm.id.clone(),
            old,
            host,
            guest,
            manual: old.is_some(),
            protocol: old.map_or(Protocol::Tcp, |r| r.protocol),
        }
    }

    fn rule(&self) -> Option<Rule> {
        Some(Rule {
            host: number(self.host.content())?,
            guest: number(self.guest.content())?,
            protocol: self.protocol,
        })
    }
}

pub(super) fn action_width(ui: &mut Ui, w: Words) -> f32 {
    [
        "edit.save",
        "edit.open",
        "net.remove",
        "word.copy",
        "word.open",
        "folder.connect",
        "apps.add",
        "conflict.resolve",
    ]
    .iter()
    .map(|key| look::button_width(ui, w.t(key)))
    .fold(72., f32::max)
}

pub(super) fn caption(
    ui: &mut Ui,
    rect: Rect,
    text: &str,
    style: TextStyle,
    ink: podbag_ui::Color,
    id: Id,
) {
    let short = cut(ui, text, (rect.w - 6.).max(0.), style);
    ui.caption(rect, &short, style, ink);
    if short != text {
        ui.p.hitbox(rect, id, CursorIcon::Default);
        ui.tooltip(id, rect, text);
    }
}

impl Desktop {
    pub(super) fn paint_ports(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) -> f32 {
        let w = self.words;
        let t = ui.theme;
        let mut r = area.inset(0., grid::HEAD_GAP, 0., 0.);
        let width = action_width(ui, w);
        let mut header = r.cut_top(grid::HEAD);
        let at = header.cut_right(28.).center_v(28.);
        let can = !self.session.is_busy(&vm.id) && !vm.state.moving();
        let title = w.t("containers.ports");
        let style = ui.style().with_size(13.).weight(600);
        ui.caption(header, title, style, t.ink);
        let tip = Id::of("port-scope");
        ui.p.hitbox(header, tip, CursorIcon::Default);
        ui.tooltip(tip, header, scope(w));
        if self.port.as_ref().is_some_and(|form| form.id != vm.id) {
            self.port = None;
        }
        if look::icon_button(
            ui,
            Id::of("port-add"),
            at,
            Icon::Plus,
            w.t("ports.add"),
            false,
            can,
        ) {
            self.port = Some(Form::new(vm, None));
            ui.focus(Some(Id::of("port-guest")));
        }
        let mut form = self.port.take();
        if form
            .as_ref()
            .is_some_and(|f| f.old.is_some_and(|rule| !vm.port_forwards.contains(&rule)))
        {
            form = None;
        }
        let mut rows: Vec<_> = self.session.port_rows(vm).into_iter().map(Some).collect();
        if form.as_ref().is_some_and(|f| f.old.is_none()) {
            rows.insert(0, None);
        }
        let mut primary = form.is_none() && self.network.form.is_none() && self.edit.is_none();
        for row in rows {
            let rect = r.cut_top(PICTURE_ROW);
            ui.p.fill(rect.with_h(1.), t.line);
            let grid = Grid::new(rect, width);
            if let Some(edit) = &mut form
                && edit.old == row.as_ref().and_then(|row| row.rule)
                && (edit.old.is_some() || row.is_none())
            {
                if self.port_form(ui, grid, edit) {
                    form = None;
                }
            } else if let Some(row) = row {
                let next = primary
                    && (row.retry.is_some()
                        || (row.rule.is_none() && row.error.is_none() && !row.waiting));
                primary &= !next;
                self.port_row(ui, grid.with_detail(), vm, row, can, next);
            }
        }
        if self.port.is_none() {
            self.port = form;
        }
        r.y - area.y
    }

    fn port_form(&mut self, ui: &mut Ui, g: Grid, form: &mut Form) -> bool {
        let t = ui.theme;
        let w = self.words;
        ui.p.icon(Icon::Plug.id(), g.icon.center(20., 20.), t.muted);
        let reserve = if cfg!(target_os = "linux") { 96. } else { 44. };
        let width = 60_f32.min((g.button.x - g.name.x - reserve) / 2.);
        let mut fields =
            Rect::new(g.name.x, g.name.y, g.button.x - g.name.x, g.name.h).center_v(30.);
        let host = fields.cut_left(width);
        let arrow = fields.cut_left(32.);
        let guest = fields.cut_left(width);
        ui.label(arrow.center_h(14.), "→", ui.style(), t.muted);
        if text_field(ui, &mut form.host, host, None, true) {
            form.manual = true;
        }
        if text_field(ui, &mut form.guest, guest, None, true) && !form.manual {
            form.host.set_content(form.guest.content());
        }
        ui.tooltip(Id::of("port-host"), host, w.t("ports.host"));
        ui.tooltip(Id::of("port-guest"), guest, w.t("containers.outside"));
        if cfg!(target_os = "linux") {
            let protocol = if form.protocol == Protocol::Tcp {
                "TCP"
            } else {
                "UDP"
            };
            if look::button(
                ui,
                Id::of("port-protocol"),
                fields.inset(6., 0., 4., 0.).with_w(54.),
                protocol,
                Kind::Quiet,
                true,
            ) {
                form.protocol = if form.protocol == Protocol::Tcp {
                    Protocol::Udp
                } else {
                    Protocol::Tcp
                };
            }
        }
        let rule = form.rule();
        let can = rule.is_some() && self.session.can_publish(&form.id, form.old, rule);
        let key = if form.old.is_some() {
            "edit.save"
        } else {
            "apps.add"
        };
        let save = look::button(
            ui,
            Id::of("port-save"),
            g.button,
            w.t(key),
            Kind::Strong,
            can,
        );
        if save
            || can
                && (ui.key_for(Id::of("port-host"), NamedKey::Enter)
                    || ui.key_for(Id::of("port-guest"), NamedKey::Enter))
        {
            let news = self.session.publish(&form.id, form.old, rule);
            self.hear(news);
            ui.focus(None);
            return true;
        }
        look::icon_button(
            ui,
            Id::of("port-cancel"),
            g.end,
            Icon::Close,
            w.t("word.cancel"),
            false,
            true,
        ) || ui.key_pressed(NamedKey::Escape).is_some()
    }

    fn port_row(&mut self, ui: &mut Ui, g: Grid, vm: &Vm, row: Row, can: bool, primary: bool) {
        let action = if primary { Kind::Strong } else { Kind::Soft };
        let t = ui.theme;
        let w = self.words;
        let active = vm.state == VmState::Running;
        let dim = row.rule.is_none() || !active;
        if let Some(target) = &row.container {
            self.hints
                .icons()
                .get(target)
                .paint(ui, g.icon, t.page, !dim);
        } else {
            let (icon, color) = if let Some(logo) = &row.logo {
                (
                    crate::icons::image(logo),
                    rgb(crate::images::color(logo, self.dark(ui))),
                )
            } else {
                (Icon::Plug.id(), t.muted)
            };
            ui.p.icon(
                icon,
                g.icon,
                if dim { color.with_alpha(0.45) } else { color },
            );
        }
        let id = Id::of(("port", row.rule, row.guest));
        let label = row.rule.map_or_else(|| row.guest.to_string(), Rule::label);
        caption(
            ui,
            g.name,
            &label,
            ui.style().mono().with_size(13.),
            if dim { t.muted } else { t.ink },
            id.with("number"),
        );
        let description = g.detail;
        if let Some(error) = &row.error {
            caption(
                ui,
                g.state,
                error,
                ui.style().with_size(12.),
                t.red,
                id.with("error"),
            );
        } else {
            caption(
                ui,
                description,
                &row.program,
                ui.style().with_size(12.),
                t.muted,
                id.with("program"),
            );
        }
        if row.waiting {
            let dots = ["◐", "◓", "◑", "◒"];
            static START: OnceLock<std::time::Instant> = OnceLock::new();
            let tick = ui
                .now()
                .saturating_duration_since(*START.get_or_init(|| ui.now()))
                .as_millis();
            let text = dots[((tick / 100) % 4) as usize];
            ui.label(g.button.center_h(16.), text, ui.style(), t.muted);
            ui.repaint_at(ui.now() + std::time::Duration::from_millis(100));
        } else if let Some(retry) = row.retry {
            if look::button(
                ui,
                id.with("retry"),
                g.button,
                &retry.host.to_string(),
                action,
                can,
            ) {
                let news = self.session.publish(&vm.id, row.rule, Some(retry));
                self.hear(news);
            }
        } else if let Some(rule) = row.rule {
            let key = if row.http { "word.open" } else { "word.copy" };
            if look::button(
                ui,
                id.with("use"),
                g.button,
                w.t(key),
                Kind::Soft,
                active && can,
            ) {
                if row.http {
                    if let menu::Opener::Background(open) = &self.open {
                        let _ =
                            open.send(menu::Open::Page(format!("http://{}", rule.address()), w));
                    }
                } else {
                    ui.p.clipboard().write(rule.address());
                }
            }
        } else if row.error.is_none() {
            let key = if row.local.is_some() {
                "word.open"
            } else {
                "folder.connect"
            };
            let enabled = can && (row.free.is_some() || row.local.is_some());
            if look::button(ui, id.with("connect"), g.button, w.t(key), action, enabled) {
                if let Some(local) = row.local {
                    let _ = self.session.inside.address(&vm.id, local, row.guest, true);
                } else if let Some(host) = row.free {
                    let news = self
                        .session
                        .publish(&vm.id, None, Some(Rule::tcp(host, row.guest)));
                    self.hear(news);
                }
            }
            let tip = if row.local.is_some() {
                w.t("ports.tunnel").into()
            } else if let Some(port) = row.free {
                w.fill("ports.number", &[("port", &port.to_string())])
            } else {
                w.t("guest.port").into()
            };
            ui.tooltip(id.with("connect"), g.button, &tip);
        }
        if let Some(rule) = row.rule {
            let entries = [
                Entry::new(Id::of(("port-change", rule)), w.t("word.change"), can),
                Entry::new(Id::of(("port-copy", rule)), w.t("word.copy"), true),
                Entry::new(Id::of(("port-remove", rule)), w.t("word.delete"), can),
            ];
            let choice = look::menu(
                ui,
                Id::of(("port-menu", rule)),
                g.end,
                (Icon::More, w.of(label::MORE)),
                &entries,
                self.appearance,
                &mut self.menu,
            );
            if choice == Some(Id::of(("port-change", rule))) {
                self.port = Some(Form::new(vm, Some(rule)));
            }
            if choice == Some(Id::of(("port-copy", rule))) {
                ui.p.clipboard().write(rule.address());
            }
            if choice == Some(Id::of(("port-remove", rule))) {
                let news = self.session.publish(&vm.id, Some(rule), None);
                self.hear(news);
            }
        } else if !row.waiting
            && look::icon_button(
                ui,
                id.with("ignore"),
                g.end,
                Icon::Close,
                if row.found {
                    w.t("ports.ignore")
                } else {
                    w.of(label::CLOSE)
                },
                false,
                can,
            )
        {
            self.session.ignore_port(&vm.id, row.guest);
        }
    }
}
