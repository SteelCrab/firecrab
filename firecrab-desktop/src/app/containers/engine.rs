use super::*;
use crate::guest::Lack;
use crate::nav::Tab;
use crate::session::inside::View;

impl Desktop {
    pub(in crate::app) fn engine_panel(
        &mut self,
        ui: &mut Ui,
        r: &mut Rect,
        vm: &Vm,
        lack: Option<&Lack>,
    ) {
        let w = self.words;
        let t = ui.theme;
        let dark = self.dark(ui);
        let id = vm.id.as_str();
        let key = Id::of(("engine", id));
        let panel = r.with_h(64.);
        let fill = if dark {
            rgb(0x8b65bf).with_alpha(0.16)
        } else {
            rgb(0xf4f0f9)
        };
        ui.p.rounded(panel.pad(-10., 0.), 10., fill);
        let cells = inside::columns(ui, panel, w);
        crate::icons::podbag(ui.p, cells.icon, 1.);
        let menu = cells.end;
        let busy = self.session.inside.busy(id, "@engine");
        let free = busy.is_none() && !self.session.is_busy(id);
        let version = match lack {
            Some(Lack::Podbag { found }) => found.as_deref(),
            _ => self
                .session
                .inside
                .engine(id)
                .known()
                .map(|e| e.version.as_str()),
        };
        let action = lack.map(|lack| {
            if version.is_some() {
                lack.prepare_label()
            } else {
                "containers.install"
            }
        });
        let mut prepare = false;
        let mut name = cells.title();
        if busy.is_none() && self.session.inside.error(id, "@engine").is_none() {
            name.w = cells.button.x - name.x;
        }
        if let Some((_, step)) = busy {
            let mut state = cells.state.with_w(cells.state.w + cells.button.w);
            work::spinner(ui, state.cut_left(20.));
            if let Some(line) = self.session.inside.installing(id, Some("@engine")) {
                crate::app::meter::line(ui, state, &line);
            } else {
                ui.caption(state, &progress(w, step), ui.style(), t.muted);
            }
        } else if let (Some(lack), Some(action)) = (lack, action) {
            let width = look::button_width(ui, w.t(action)).clamp(72., 104.);
            prepare = look::button(
                ui,
                Id::of(("lack", id, lack.prepare_label())),
                cells
                    .button
                    .with_w(width)
                    .translate(cells.button.w - width, 0.),
                w.t(action),
                Kind::Soft,
                free,
            );
        }
        let style = ui.style().with_size(14.).weight(600);
        let question = format!("▷ {}", w.t("about.what"));
        let button = look::button_width(ui, &question);
        let width = ui.text("Podbag", style).width.ceil() + 9.;
        let detail = version.unwrap_or_else(|| w.t("about.engine"));
        let group = width + button + ui.text(detail, ui.style()).width.ceil() + 12.;
        let link = if name.w < group {
            let area = name.with_h(27.).translate(-5., 31.);
            name.h = 32.;
            area
        } else {
            name.w = group;
            name.cut_right(button)
        };
        ui.caption(name.cut_left(width), "Podbag", style, t.ink);
        let shown = cut(ui, detail, name.w, ui.style());
        ui.caption(name, &shown, ui.style(), t.muted);
        self.podbag_link(ui, link.with_w(button.min(link.w)), id, &question);
        let entries = [
            Entry::new(
                key.with("update"),
                w.t("command.update.name"),
                free && lack.is_none(),
            ),
            Entry::new(
                key.with("storage"),
                w.t("containers.storage"),
                lack.is_none(),
            ),
            Entry::new(
                key.with("settings"),
                w.t("containers.settings"),
                lack.is_none(),
            ),
        ];
        let choice = look::menu(
            ui,
            key.with("more"),
            menu,
            (Icon::More, w.t("containers.settings")),
            &entries,
            Some(dark),
            &mut self.menu,
        );
        if prepare {
            self.session.inside.plan(id, Act::Prepare);
        } else if choice == Some(entries[0].id) {
            self.session.inside.plan(id, Act::Update);
        } else if let Some(choice) = choice {
            self.nav.containers(if choice == entries[1].id {
                Tab::Images
            } else {
                Tab::Engine
            });
            self.nav.narrow_to(Some(id));
        }
        if prepare || choice.is_some() {
            ui.repaint();
        }
        r.y += 82.;
        self.row_failure(ui, cells.state, id, "@engine", key.with("problem"));
        self.open_row_error(ui, r, id, "@engine");
        self.podbag_guide(ui, r, id);
    }

    fn podbag_link(&mut self, ui: &mut Ui, link: Rect, id: &str, question: &str) {
        let key = Id::of(("engine", id));
        let link = link.center_v(26.);
        let text = cut(ui, question, link.w - 16., ui.style().weight(600));
        if look::button(ui, key.with("about"), link, &text, Kind::Quiet, true) {
            self.guest.about = if self.guest.about.as_ref().is_some_and(|(vm, _)| vm == id) {
                None
            } else {
                crate::scene::Scene::ready("podbag").map(|film| {
                    let mut card = scene::Card::new(film, None, &self.preferences);
                    card.folded = false;
                    (id.to_owned(), card)
                })
            };
            ui.repaint();
        }
        if text != question {
            ui.tooltip(key.with("about"), link, question);
        }
    }

    pub(in crate::app) fn podbag_guide(&mut self, ui: &mut Ui, r: &mut Rect, id: &str) {
        let dark = self.dark(ui);
        let w = self.words;
        if let Some((owner, card)) = &mut self.guest.about
            && owner == id
        {
            let visible = !self.hidden && !self.quitting && self.dialog.is_none();
            r.y += card.draw(ui, *r, w, dark, visible);
            if card.folded {
                self.guest.about = None;
            } else {
                legend(ui, r, w);
            }
        }
    }

    pub(in crate::app) fn podbag_heading(&mut self, ui: &mut Ui, mut r: Rect, vm: &Vm) {
        let style = ui.style().with_size(12.);
        let version = match self.session.inside.engine(&vm.id) {
            View::Known { what, .. } => Some(what.version.as_str()),
            View::Lack(Lack::Podbag { found }) => found.as_deref(),
            _ => None,
        };
        let name = version.map_or_else(
            || "Podbag".to_owned(),
            |v| self.words.fill("containers.service", &[("version", v)]),
        );
        let question = format!("▷ {}", self.words.t("about.what"));
        let width = look::button_width(ui, &question);
        if r.w >= 140. {
            crate::icons::podbag(ui.p, r.cut_left(18.).center_v(18.), 1.);
            r.cut_left(7.);
        }
        let span = (ui.text(&name, style).width.ceil() + 4.).min((r.w - width).max(r.w * 0.35));
        ui.label(r.cut_left(span), &name, style, ui.theme.muted);
        self.podbag_link(ui, r.cut_left(width.min(r.w)), &vm.id, &question);
    }

    pub(in crate::app) fn engine_version(&self, ui: &mut Ui, mut r: Rect, vm: &Vm) {
        let Some(engine) = self.session.inside.engine(&vm.id).known() else {
            return;
        };
        let style = ui.style().with_size(12.);
        if r.w >= ui.text(&engine.version, style).width + 26. {
            crate::icons::podbag(ui.p, r.cut_left(18.).center_v(18.), 1.);
            r.cut_left(7.);
        }
        ui.label(r, &engine.version, style, ui.theme.muted);
    }
}

fn legend(ui: &mut Ui, r: &mut Rect, w: Words) {
    let narrow = r.w < 460.;
    let width = if narrow { r.w } else { r.w / 3. };
    let mut height: f32 = 0.;
    let mut area = r.with_w(width).translate(0., 9.);
    for (index, (label, description)) in [
        (w.t("scene.all.sandbox"), "about.sandbox"),
        ("Podbag", "about.podbag"),
        (w.t("scene.ctl.container"), "about.container"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut col = area.pad(6., 0.);
        let at = col.cut_left(24.).with_h(20.).center_h(20.);
        match index {
            0 => {
                ui.p.icon(Icon::logo(crate::distro::Logo::Ubuntu), at, rgb(0xe95420))
            }
            1 => crate::icons::podbag(ui.p, at, 1.),
            _ => ui.p.icon(Icon::Box.id(), at, ui.theme.ink),
        }
        col.cut_left(6.);
        ui.label(col.with_h(20.), label, ui.style().weight(600), ui.theme.ink);
        let line = ui.p.layout_wrapped(
            w.t(description),
            ui.style().with_size(12.).line_height(17.),
            col.w.max(1.),
        );
        ui.p.draw_text(&line, col.x, col.y + 21., ui.theme.muted);
        let row = line.height + 29.;
        if narrow {
            area.y += row;
            height += row;
        } else {
            area.x += width;
            height = height.max(row);
        }
    }
    r.y += height + 24.;
}
