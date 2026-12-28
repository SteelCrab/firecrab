use super::inside::{input, pair, progress, size};
use super::*;
use crate::guest::podbag::{self, Act, Container, State};
use crate::session::inside::{Draft, View};
use podbag_ui::widgets::logs::follow_now;

mod add;
mod storage;
pub(super) use add::Add;

fn key(c: &Container) -> &str {
    if c.name.is_empty() { &c.id } else { &c.name }
}

impl Desktop {
    pub(super) fn containers(&mut self, ui: &mut Ui, r: &mut Rect, vm: &Vm, manage: bool) {
        let w = self.words;
        let id = vm.id.as_str();
        let dark = self.dark(ui);
        if !manage {
            let mut tools = Tools {
                right: r.right(),
                middle: r.y + 14.,
            };
            if tools.button(
                ui,
                Id::of("add-container"),
                w.t("containers.add"),
                Kind::Strong,
                true,
            ) {
                self.open_add(ui, Some(id), "");
            }
            let intro = w.fill("containers.intro", &[("name", &vm.name)]);
            ui.label(
                r.with_w(tools.right - r.x).with_h(28.),
                &intro,
                ui.style(),
                ui.theme.muted,
            );
            r.y += 40.;
        }
        self.secret_cards(ui, r, id);
        let pending: Vec<_> = self
            .session
            .inside
            .pending(id)
            .map(|p| (p.key.name.clone(), p.image.clone()))
            .collect();
        let rows = self
            .session
            .inside
            .containers(id)
            .known()
            .unwrap_or_default();
        if rows.is_empty() && pending.is_empty() {
            ui.label(
                r.with_h(36.),
                w.t("containers.empty"),
                ui.style(),
                ui.theme.muted,
            );
            r.y += 42.;
            let width = (r.w - 24.) / 4.;
            for (i, image) in ["nginx", "postgres", "redis", "mysql"]
                .into_iter()
                .enumerate()
            {
                let Some(known) = crate::images::known(image) else {
                    continue;
                };
                let card = Rect::new(r.x + (width + 8.) * i as f32, r.y, width, 82.);
                let pick = Id::of(("recipe", id, image));
                ui.p.bordered(card, 9., ui.theme.surface, 1., look::raised(dark).line);
                images::mark(
                    ui,
                    card.center(26., 26.).translate(0., -12.),
                    known.logo,
                    dark,
                );
                let text = ui.text(known.name, ui.style().weight(500));
                let label = card.center(text.width, text.height).translate(0., 17.);
                ui.p.draw_text(&text, label.x, label.y, ui.theme.ink);
                if sidebar::hit(ui, pick, card, known.name) {
                    self.open_add(ui, Some(id), known.reference);
                }
            }
            r.y += 90.;
            return;
        }
        for (name, image) in pending {
            if self
                .session
                .inside
                .containers(id)
                .known()
                .unwrap_or_default()
                .iter()
                .any(|row| key(row) == name)
            {
                continue;
            }
            let mut line = r.with_h(52.);
            images::logo(ui, line.cut_left(28.).center_v(28.), &image, dark);
            line.cut_left(10.);
            pair(ui, line.cut_left(line.w * 0.45), &name, &image);
            if let Some((_, step)) = self.session.inside.busy(id, &name) {
                ui.label(line, &progress(w, step), ui.style(), ui.theme.muted);
            }
            r.y += 52.;
            self.row_error(ui, r, id, &name);
        }
        let rows = self
            .session
            .inside
            .containers(id)
            .known()
            .unwrap_or_default();
        if self
            .guest
            .selected
            .as_ref()
            .is_some_and(|(owner, name)| owner == id && !rows.iter().any(|c| key(c) == name))
        {
            self.guest.selected = None;
            self.guest.detail = 0;
        }
        if self.guest.selected.is_none()
            && let Some(c) = rows.iter().find(|c| c.state == State::Running)
        {
            self.guest.selected = Some((id.into(), key(c).into()));
        }
        let count = rows.len();
        let mut chosen = None;
        for i in 0..count {
            let Some(c) = self
                .session
                .inside
                .containers(id)
                .known()
                .and_then(|rows| rows.get(i))
            else {
                break;
            };
            let selected = self
                .guest
                .selected
                .as_ref()
                .is_some_and(|(a, b)| a == id && b == key(c));
            let row = r.with_h(52.);
            r.y += 52.;
            if selected {
                chosen = Some(c.clone());
            }
            let error = self
                .session
                .inside
                .error(id, key(c))
                .map(|_| key(c).to_owned());
            if inside::visible(ui, row) {
                let c = c.clone();
                self.container_row(ui, row, id, &c, selected);
            }
            if let Some(name) = error {
                self.row_error(ui, r, id, &name);
            }
        }
        if let Some(c) = chosen {
            if self.session.inside.chosen(id) != Some(key(&c)) {
                self.session.inside.choose(id, Some(key(&c)));
            }
            r.y += 16.;
            self.details(ui, r, id, &c);
        }
    }

    fn secret_cards(&mut self, ui: &mut Ui, r: &mut Rect, vm: &str) {
        let w = self.words;
        self.guest.secrets.retain(|(owner, name, value)| {
            if owner != vm {
                return true;
            }
            let id = Id::of(("secret", owner, name));
            let mut card = r.with_h(72.);
            r.y += 82.;
            ui.p.rounded(card, 9., ui.theme.sunken);
            card = card.pad(12., 8.);
            let close = card.cut_right(28.).center_v(28.);
            let mut tools = Tools {
                right: card.right() - 6.,
                middle: card.y + 28.,
            };
            if tools.button(ui, id.with("copy"), w.of(label::COPY), Kind::Soft, true) {
                ui.p.clipboard().write(value.expose().to_owned());
                self.messages.push(self.words.copied(None), false);
            }
            let mut left = card.with_w(tools.right - card.x);
            ui.label(
                left.cut_top(26.),
                &w.fill("containers.one_time", &[("name", name)]),
                ui.style(),
                ui.theme.ink,
            );
            ui.label(
                left,
                value.expose(),
                ui.style().mono().weight(600),
                ui.theme.ink,
            );
            !look::icon_button(ui, id, close, Icon::Close, w.of(label::CLOSE), false, true)
        });
    }

    fn container_row(
        &mut self,
        ui: &mut Ui,
        mut row: Rect,
        vm: &str,
        c: &Container,
        selected: bool,
    ) {
        let w = self.words;
        let t = ui.theme;
        let dark = self.dark(ui);
        let name = key(c);
        let id = Id::of(("container", vm, &c.id, name));
        let up = c.state == State::Running;
        let stopped = matches!(c.state, State::Stopped { .. });
        let port = c.ports.iter().flatten().find(|p| p.protocol == "tcp");
        let browser = port.is_some_and(|p| {
            matches!(p.inside, 80 | 443 | 2368 | 3000 | 8000 | 8080 | 8888 | 9001)
        });
        let addr = port.map_or_else(String::new, |p| format!("127.0.0.1:{}", p.outside));
        let outline = row.pad(-8., 1.);
        if selected || ui.hovered(id) {
            ui.p.rounded(row.pad(-10., 0.), 8., t.sunken);
        } else {
            ui.p.fill(row.with_h(1.), t.line);
        }
        if sidebar::hit(ui, id, row, name) {
            if selected {
                self.session.inside.choose(vm, Some(name));
            }
            self.guest.selected = Some((vm.to_owned(), name.into()));
            self.guest.detail = 0;
            ui.repaint();
        }
        images::logo(ui, row.cut_left(28.).center_v(28.), &c.image, dark);
        row.cut_left(9.);
        let menu = row.cut_right(28.).center_v(28.);
        row.cut_right(6.);
        let action = if stopped {
            label::TURN_ON
        } else if browser {
            "word.open"
        } else {
            "sandbox.copy_address"
        };
        let width = look::button_width(ui, w.t(action)).max(74.);
        let button = row.cut_right(width).center_v(28.);
        row.cut_right(8.);
        let compact = row.w < 340.;
        let usage = row.w >= 500.;
        let title = row.cut_left(
            row.w
                * if compact {
                    0.54
                } else if usage {
                    0.27
                } else {
                    0.38
                },
        );
        pair(ui, title, name, &c.image);
        row.cut_left(5.);
        let busy = self.session.inside.busy(vm, name);
        let state = state_key(c);
        let mut status = w.t(state).to_string();
        if let Some((_, step)) = busy {
            status = progress(w, step);
        } else if c.health.as_deref() == Some("healthy") {
            status.push_str(" · ");
            status.push_str(w.t("containers.healthy"));
        }
        let detail = if compact && up && !addr.is_empty() {
            addr.clone()
        } else {
            w.container_time(&c.since)
        };
        let touched = self.touched(vm, Section::Containers, Some(name));
        let mut state = row;
        if up && touched.is_none() {
            let mut mark = state.cut_left(12.);
            if !detail.is_empty() {
                mark = mark.center_v(36.).with_h(19.);
            }
            sidebar::dot(ui, mark, dark);
        }
        if !compact && up && touched.is_none() {
            let at = state.cut_right(if usage { 144. } else { state.w * 0.55 });
            if usage && let Some(stats) = &c.r#use {
                let mut metric = state.cut_right(103.);
                let cpu =
                    format!("{:.1} %", stats.cpu as f32 / 100.).replace('.', w.t("number.decimal"));
                let ink = ui.style().with_size(12.);
                metric = metric.center_v(36.);
                ui.label(metric.cut_top(18.), &cpu, ink, t.ink2);
                ui.label(metric, &size(w, stats.memory), ink, t.muted);
            }
            ui.label(at, &addr, ui.style().mono().with_size(12.), t.ink2);
        }
        if let Some(line) = touched {
            let ink = chat::coral(dark);
            ui.p.bordered(outline, 8., podbag_ui::Color::TRANSPARENT, 2., ink);
            ui.label(state, &line, ui.style().weight(600), ink);
        } else {
            pair(ui, state, &status, &detail);
        }
        let free = busy.is_none();
        if (stopped || up && port.is_some())
            && look::button(
                ui,
                id.with((action, &addr)),
                button,
                w.t(action),
                Kind::Soft,
                busy.is_none(),
            )
        {
            if stopped {
                self.session.inside.act(vm, Act::Start(name.into()));
            } else if let Some(p) = port {
                self.session.inside.address(vm, name, p.outside, browser);
            }
        }
        let mut entries = [
            Entry::new(id.with("shell"), w.t("containers.terminal"), up && free),
            Entry::new(id.with("restart"), w.t("containers.restart"), up && free),
            Entry::new(id.with("stop"), w.of(label::TURN_OFF), up && free),
            Entry::new(id.with("log"), w.t("containers.log"), true),
            Entry::new(
                id.with(("copy", &addr)),
                w.t("sandbox.copy_address"),
                up && port.is_some() && free,
            ),
            Entry::new(id.with("remove"), w.of(label::DELETE), free),
        ];
        entries[5].line_above = true;
        if let Some(choice) = look::menu(
            ui,
            id.with("more"),
            menu,
            (Icon::More, w.of(label::MORE)),
            &entries,
            Some(dark),
            &mut self.menu,
        ) {
            let pages = &mut self.session.inside;
            if choice == entries[0].id {
                pages.terminal(vm, name);
            } else if choice == entries[1].id {
                pages.act(vm, Act::Restart(name.into()));
            } else if choice == entries[2].id {
                pages.act(vm, Act::Stop(name.into()));
            } else if choice == entries[3].id {
                pages.choose(vm, Some(name));
                self.guest.selected = Some((vm.into(), name.into()));
                self.guest.detail = 0;
            } else if choice == entries[4].id
                && let Some(p) = port
            {
                pages.address(vm, name, p.outside, false);
            } else if choice == entries[5].id {
                pages.plan(
                    vm,
                    Act::Remove {
                        name: name.into(),
                        data: false,
                    },
                );
            }
            ui.repaint();
        }
    }

    fn details(&mut self, ui: &mut Ui, r: &mut Rect, vm: &str, c: &Container) {
        let w = self.words;
        let name = key(c);
        {
            let mut line = r.with_h(36.);
            for (i, text) in ["containers.log", "containers.info", "containers.processes"]
                .into_iter()
                .enumerate()
            {
                let id = Id::of(("detail", vm, name, i));
                if sections::tab(ui, &mut line, id, w.t(text), None, self.guest.detail == i) {
                    self.guest.detail = i;
                    if i == 2 {
                        self.session.inside.read_processes(vm, name);
                    }
                    ui.repaint();
                }
            }
            r.y += 46.;
        }
        let t = look::screen(self.dark(ui));
        let old = std::mem::replace(&mut ui.theme, t);
        let mut card = r.with_h(174.);
        ui.p.rounded(card, 10., t.page);
        let mut top = card.cut_top(42.).pad(16., 0.);
        let actions = c.state == State::Running && top.w > 478.;
        if actions {
            let ready = self.session.inside.busy(vm, name).is_none();
            let mut tools = Tools {
                right: top.right(),
                middle: top.y + 21.,
            };
            if tools.button(
                ui,
                Id::of(("log-stop", vm, &c.id)),
                w.of(label::TURN_OFF),
                Kind::Soft,
                ready,
            ) {
                self.session.inside.act(vm, Act::Stop(name.into()));
            }
            if tools.button(
                ui,
                Id::of(("log-restart", vm, &c.id)),
                w.t("containers.restart"),
                Kind::Soft,
                ready,
            ) {
                self.session.inside.act(vm, Act::Restart(name.into()));
            }
            if tools.button(
                ui,
                Id::of(("log-shell", vm, &c.id)),
                w.t("containers.terminal"),
                Kind::Soft,
                ready,
            ) {
                self.session.inside.terminal(vm, name);
            }
            top.w = tools.right - top.x;
        }
        let stream = self.session.inside.log_for(vm, name).map(|log| log.id);
        let id = Id::of(("log", vm, name, self.guest.detail, stream));
        self.guest.select_log(id);
        if self.guest.detail == 0
            && !self.guest.log.follow
            && look::icon_button(
                ui,
                id.with("follow"),
                top.cut_right(30.).center_v(26.),
                Icon::Down,
                w.t("containers.following"),
                false,
                true,
            )
        {
            ui.clear_selection();
            self.guest.log.follow = true;
            follow_now(&mut self.guest.log);
            ui.repaint();
        }
        let text = if !actions && self.guest.detail == 0 && self.guest.log.follow {
            w.t("containers.following")
        } else {
            ""
        };
        let width = ui.text(text, ui.style()).width.ceil() + 2.;
        ui.label(top.cut_right(width), text, ui.style(), t.muted);
        let label =
            w.t(["containers.log", "containers.info", "containers.processes"][self.guest.detail]);
        ui.label(
            top,
            &format!("{name}  ·  {label}"),
            ui.style().weight(600),
            t.ink,
        );
        ui.p.fill(card.with_h(1.), t.line);
        let pages = &self.session.inside;
        if self.guest.detail == 0 {
            if let Some(log) = pages.log_for(vm, name) {
                self.guest
                    .append_log(id, log.dropped, &log.lines, log.error.as_deref());
            }
        } else {
            let lines: Vec<String> = match self.guest.detail {
                1 => {
                    let mut lines = vec![c.image.clone(), c.id.clone()];
                    lines.extend(
                        c.ports
                            .iter()
                            .flatten()
                            .map(|p| format!("{} → {} / {}", p.outside, p.inside, p.protocol)),
                    );
                    lines.extend(c.volumes.iter().map(|v| format!("{} → {}", v.name, v.path)));
                    lines.extend(c.networks.iter().cloned());
                    lines
                }
                _ => match pages.processes(vm, name) {
                    View::Known { what, .. } => what.clone(),
                    View::Failed(text, details) => [text.into()]
                        .into_iter()
                        .chain(details.iter().cloned())
                        .collect(),
                    View::Lack(lack) => vec![lack.message(w)],
                    View::Reading => vec![w.of(label::LOADING).into()],
                },
            };
            if self.guest.log.lines != lines {
                self.guest.log.lines = lines;
            }
        }
        ui.theme.line = t.page;
        ui.theme.surface = t.page;
        self.guest
            .paint_log(ui, id, card.pad(12., 8.), w.t("containers.empty_logs"));
        ui.theme = old;
        r.y += 174.;
    }
}

pub(super) fn state_key(c: &Container) -> Text {
    match c.state {
        State::Running => "containers.on",
        State::Paused => "state.paused",
        State::Stopped { .. } => "scene.service.off",
        State::Starting => "state.starting",
        State::Unknown => "state.unknown",
    }
}
