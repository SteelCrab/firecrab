use super::ports::{action_width, caption};
use super::*;
use crate::look::grid::{Caption, PICTURE_ROW, Row as Grid, switch};
use crate::session::networks::{Form, Row, View};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Panel {
    id: String,
    pub form: Option<Editor>,
    confirm: Option<(String, Instant)>,
}

pub(super) struct Editor {
    draft: Form,
    name: TextInput,
    ip: TextInput,
}

impl Editor {
    fn new(draft: Form) -> Self {
        let mut ip = inside::input(Id::of("net-address"), "");
        ip.set_content(&draft.address);
        Self {
            draft,
            ip,
            name: inside::input(Id::of("net-name"), ""),
        }
    }
}

fn internet(
    ui: &mut Ui,
    w: Words,
    r: Rect,
    id: Id,
    on: &mut bool,
    offline: bool,
    enabled: bool,
) -> bool {
    if r.w < 28. {
        return false;
    }
    let at = r.with_w(28.).center_v(30.);
    ui.tooltip(
        id,
        at,
        w.t(if offline {
            "net.offline"
        } else {
            "option.--egress.label"
        }),
    );
    let mut value = *on && !offline;
    if switch(ui, id, at, &mut value, enabled && !offline) {
        *on = value;
        return true;
    }
    false
}

impl Desktop {
    fn edit_network(&mut self, vm: &Vm, old: Option<&str>) {
        self.network.confirm = None;
        self.network.form = self.session.network_form(&vm.id, old).map(Editor::new);
    }

    pub(super) fn paint_networks(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) -> f32 {
        let t = ui.theme;
        let w = self.words;
        let view = self.session.network_view(vm);
        if self.network.id != vm.id {
            self.network = Panel {
                id: vm.id.clone(),
                ..Default::default()
            };
        }
        if !view.editable {
            self.network.form = None;
            self.network.confirm = None;
        }
        if let Some((_, deadline)) = &self.network.confirm {
            if ui.now() >= *deadline {
                self.network.confirm = None;
            } else {
                ui.repaint_at(*deadline);
            }
        }
        let can =
            !self.session.is_busy(&vm.id) && !vm.state.moving() && vm.state != VmState::Unknown;
        let width = action_width(ui, w);
        let mut r = area.inset(0., grid::HEAD_GAP, 0., 0.);
        let head = r.cut_top(grid::HEAD);
        let h = Grid::new(head, width);
        let style = ui.style().with_size(13.);
        ui.caption(
            head.with_w(h.state.x - head.x),
            w.t("group.network.name"),
            style.weight(600),
            t.ink,
        );
        if h.state.w > 0. {
            caption(
                ui,
                h.state,
                w.t("option.--egress.label"),
                style,
                t.muted,
                Id::of("net-title"),
            );
        }
        if let Some(tip) = &view.reason {
            let id = Id::of("net-lock");
            ui.p.hitbox(head, id, CursorIcon::Default);
            ui.tooltip(id, head, tip);
        }
        if view.add
            && look::icon_button(
                ui,
                Id::of("net-add"),
                h.end,
                Icon::Plus,
                w.t("net.add"),
                false,
                can,
            )
        {
            self.edit_network(vm, None);
        }
        let mut form = self.network.form.take();
        if let Some(e) = &form
            && e.draft
                .old
                .as_ref()
                .is_some_and(|id| !view.rows.iter().any(|n| n.id == *id))
        {
            form = None;
        }
        let add = form.as_ref().is_some_and(|e| e.draft.old.is_none());
        let mut problem = None;
        for row in view.rows.iter().map(Some).chain(add.then_some(None)) {
            let rect = r.cut_top(PICTURE_ROW);
            ui.p.fill(rect.with_h(1.), t.line);
            let g = Grid::new(rect, width).with_detail();
            if let Some(e) = &mut form
                && e.draft.old.as_ref() == row.map(|r| &r.id)
            {
                if self.network_fields(ui, g, vm, &view, e) {
                    form = None;
                    ui.focus(None);
                } else if !e.draft.network.is_empty() || !e.draft.name.is_empty() {
                    problem = self.session.network_problem(&vm.id, &e.draft);
                }
            } else if let Some(row) = row {
                self.network_row(ui, g, vm, &view, row, can);
            }
        }
        if self.network.form.is_none() {
            self.network.form = form;
        }
        if let Some(error) = problem.or(view.error.as_deref()) {
            caption(ui, r.cut_top(24.), error, style, t.red, Id::of("net-error"));
        } else if let Some(warning) = view.warning {
            let mut line = r.cut_top(28.);
            let close = line.cut_right(28.);
            caption(ui, line, &warning, style, t.amber, Id::of("net-warning"));
            if look::icon_button(
                ui,
                Id::of("net-warning-close"),
                close,
                Icon::Close,
                w.of(label::CLOSE),
                false,
                true,
            ) {
                self.session.dismiss_network_warning(&vm.id);
            }
        }
        r.y - area.y
    }

    fn network_row(&mut self, ui: &mut Ui, g: Grid, vm: &Vm, view: &View, row: &Row, can: bool) {
        let w = self.words;
        let t = ui.theme;
        let key = row.id.as_str();
        let id = Id::of(("network", key));
        self.picker.button(
            ui,
            self.hints.icons(),
            w,
            (id.with("icon"), g.icon),
            crate::identity::Target::network(key),
            true,
        );
        caption(
            ui,
            g.name,
            &row.name,
            ui.style().weight(600).with_size(13.),
            t.ink,
            id.with("name"),
        );
        let address = if row.address.is_empty() {
            w.t("pictures.auto")
        } else {
            &row.address
        };
        let ink = if row.pending { t.amber } else { t.ink };
        let ip = if vm.micro_network_id == row.id {
            Id::of("address")
        } else {
            id.with("ip")
        };
        let font = ui
            .style()
            .mono()
            .with_size(if g.detail.h < 30. { 11.5 } else { 13. });
        let width = (ui.text(address, font).width.ceil() + 2.).min(g.detail.w - 4.);
        let at = g.detail.with_w(width).center_v(20.);
        if row.address.is_empty() {
            ui.label(at, address, font, ink);
        } else {
            selectable_line(ui, ip, at, address, font, ink);
            ui.tooltip(
                ip,
                at,
                row.current
                    .as_deref()
                    .unwrap_or(w.t("sandbox.copy_address")),
            );
            if ui.clicked(ip) {
                ui.p.clipboard().write(address.into());
            }
        }
        if !view.editable {
            return;
        }
        let mut on = row.internet;
        if internet(
            ui,
            w,
            g.state,
            id.with("internet"),
            &mut on,
            row.offline,
            can,
        ) && let Some(mut form) = self.session.network_form(&vm.id, Some(key))
        {
            form.internet = on;
            let news = self.session.save_network(&vm.id, form);
            self.hear(news);
        }
        if self.network.confirm.as_ref().is_some_and(|(n, _)| n == key) {
            if look::button(
                ui,
                Id::of(("net-confirm", key)),
                g.button,
                w.t("net.remove"),
                Kind::Danger,
                can,
            ) {
                let news = self.session.remove_network(&vm.id, key);
                self.network.confirm = None;
                self.hear(news);
            }
            if look::icon_button(
                ui,
                id.with("cancel"),
                g.end,
                Icon::Close,
                w.t("word.cancel"),
                false,
                true,
            ) {
                self.network.confirm = None;
            }
        } else {
            if look::button(
                ui,
                Id::of(("net-edit", key)),
                g.button,
                w.t("edit.open"),
                Kind::Soft,
                can,
            ) {
                self.edit_network(vm, Some(key));
            }
            let last = view.rows.len() == 1;
            let del = Id::of(("net-remove", key));
            if look::icon_button(
                ui,
                del,
                g.end,
                Icon::Close,
                w.t(if last { "net.last" } else { "net.remove" }),
                false,
                can && !last,
            ) {
                self.network.confirm = Some((key.into(), ui.now() + Duration::from_secs(5)));
                ui.repaint();
            }
        }
    }

    fn network_fields(
        &mut self,
        ui: &mut Ui,
        g: Grid,
        vm: &Vm,
        view: &View,
        e: &mut Editor,
    ) -> bool {
        let w = self.words;
        let f = &mut e.draft;
        if f.network.is_empty() {
            ui.p.icon(Icon::Globe.id(), g.icon.center(22., 22.), ui.theme.muted);
        } else {
            self.picker.button(
                ui,
                self.hints.icons(),
                w,
                (Id::of("net-form-icon"), g.icon),
                crate::identity::Target::network(&f.network),
                true,
            );
        }
        let pick = g
            .name
            .inset(0., 0., 8., 0.)
            .with_w((g.name.w - 8.).min(168.))
            .center_v(30_f32.min(g.name.h - 2.));
        if f.network.is_empty() {
            if text_field(ui, &mut e.name, pick, None, true) {
                f.name = e.name.content().trim().into();
            }
            ui.tooltip(Id::of("net-name"), pick, w.t("field.name"));
        } else {
            let choices: Vec<_> = view.choices(f.old.as_deref()).collect();
            let mut items: Vec<_> = choices.iter().map(|n| Item::Option(&n.name)).collect();
            items.push(Item::Option(w.t("net.new")));
            let index = choices
                .iter()
                .position(|n| n.id == f.network)
                .unwrap_or_default();
            if let Some(i) = select(ui, Id::of("net-pick"), pick, &items, index, true)
                && i != index
            {
                f.network = choices.get(i).map(|n| n.id.clone()).unwrap_or_default();
                f.address.clear();
                e.ip.set_content("");
                if f.network.is_empty() {
                    ui.focus(Some(Id::of("net-name")));
                }
            }
        }
        let ip = g
            .detail
            .with_w((g.detail.w - 8.).min(200.))
            .center_v(30_f32.min(g.detail.h - 2.));
        if !f.network.is_empty() {
            if text_field(ui, &mut e.ip, ip, None, true) {
                f.address = e.ip.content().trim().into();
            }
            ui.tooltip(Id::of("net-address"), ip, w.t("sandbox.address"));
        } else {
            ui.caption(ip, w.t("pictures.auto"), ui.style(), ui.theme.muted);
        }
        let offline = view
            .choices
            .iter()
            .any(|n| n.id == f.network && !n.internet_enabled);
        internet(
            ui,
            w,
            g.state,
            Id::of("net-internet"),
            &mut f.internet,
            offline,
            true,
        );
        let can = self.session.network_problem(&vm.id, f).is_none();
        let label = w.t(if f.old.is_some() {
            "edit.save"
        } else {
            "apps.add"
        });
        if look::button(ui, Id::of("net-save"), g.button, label, Kind::Strong, can)
            || can
                && (ui.key_for(Id::of("net-address"), NamedKey::Enter)
                    || ui.key_for(Id::of("net-name"), NamedKey::Enter))
        {
            let news = self.session.save_network(&vm.id, f.clone());
            self.hear(news);
            return true;
        }
        look::icon_button(
            ui,
            Id::of("net-cancel"),
            g.end,
            Icon::Close,
            w.t("word.cancel"),
            false,
            true,
        ) || ui.key_pressed(NamedKey::Escape).is_some()
    }
}
