use super::*;
use crate::guest::Lack;
use crate::nav::Tab;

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
        if let Some((_, step)) = busy {
            let mut state = cells.state.with_w(cells.state.w + cells.button.w);
            work::spinner(ui, state.cut_left(20.));
            ui.caption(state, &progress(w, step), ui.style(), t.muted);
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
        let width = ui.text("podbag", style).width.ceil() + 9.;
        ui.caption(name.cut_left(width), "podbag", style, t.ink);
        if let Some(version) = version {
            let shown = cut(ui, version, name.w, ui.style());
            ui.caption(name, &shown, ui.style(), t.muted);
        }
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
