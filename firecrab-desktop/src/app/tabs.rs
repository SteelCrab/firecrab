use super::*;
use crate::look::grid::Caption;

impl Desktop {
    /// The title bar with a tab for each sandbox.
    pub(super) fn paint_tabs(&mut self, ui: &mut Ui, strip: Rect) {
        let t = ui.theme;
        ui.p.fill(strip, t.sunken);
        ui.p.hitbox(strip, TITLEBAR, CursorIcon::Default);
        let mut row = strip;
        let frame = ui.p.window_frame();
        row.cut_left(match frame {
            WindowFrame::Overlay(lights) => lights.right() + 14.,
            _ => 10.,
        });
        if let WindowFrame::Client { maximized } = frame {
            let buttons = row.cut_right(3. * CAPTION);
            self.paint_caption(ui, buttons, maximized);
        }
        if let Some(text) = self.session.sample_label() {
            let style = ui.style().with_size(11.);
            let marker = ui.text(text, style);
            let tab = ui.text(text, ui.style().with_size(12.5).weight(500));
            let at = row.cut_left(marker.width.ceil() + 12.).cut_bottom(TAB);
            let baseline = at.y + (TAB - 1. - tab.height) / 2. + tab.baseline;
            ui.p.draw_text(&marker, at.x, baseline - marker.baseline, t.muted);
        }
        if self.hints.guide().is_some() && matches!(self.nav.page(), Page::Sandbox) {
            return;
        }
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let vms = snapshot.vms.clone();
        let narrow = strip.w < 640. && self.session.making().is_some();
        row.cut_right(if narrow { 8. } else { GRIP });
        self.paint_row(ui, row.cut_bottom(TAB), &vms);
    }

    /// The tabs from the left of `row`, and after them the button for a new sandbox.
    fn paint_row(&mut self, ui: &mut Ui, row: Rect, vms: &[Vm]) {
        let t = ui.theme;
        let style = ui.style().with_size(12.5).weight(500);
        let making = self.session.making().map(|name| {
            // Leave the scroll arrows and part of a tab beside the progress text.
            let room = MAKING.min(row.w - 96. - 36. - 30.);
            let rest = ui.text(&self.session.making_text(""), style).width;
            self.session.making_text(&cut(ui, name, room - rest, style))
        });
        let mut wide = |text: &str| ui.text(text, style).width.ceil();
        let making_width = if self.session.making_meter().is_some() {
            MAKING.min((row.w - 162.).max(0.))
        } else {
            making.as_deref().map_or(0., |text| wide(text) + 30.)
        };
        let marks = vms
            .iter()
            .map(|vm| {
                let heads = self.session.ai.as_ref()?.chats(&vm.id);
                if heads.iter().any(|h| h.asks > 0) {
                    Some(true)
                } else {
                    heads.iter().any(|h| h.phase.running()).then_some(false)
                }
            })
            .collect::<Vec<_>>();
        let wanted = vms
            .iter()
            .map(|vm| (wide(&vm.name) + 52.).clamp(84., TAB_MOST))
            .collect::<Vec<_>>();
        let room = (row.w - making_width - 36.).max(96.);
        let reserved = marks.iter().flatten().count() as f32 * 14.;
        let mut widths = look::tab_widths(&wanted, room - reserved, TAB_LEAST);
        for (width, mark) in widths.iter_mut().zip(&marks) {
            if mark.is_some() {
                *width += 14.;
            }
        }
        let whole: f32 = widths.iter().sum();
        // More tabs than fit scroll, with an arrow at each end.
        let arrow = if whole > room { 28. } else { 0. };
        let view = Rect::new(row.x + arrow, row.y, whole.min(room - 2. * arrow), row.h);

        let id = Id::of("tabs");
        let (dx, dy) = ui.take_scroll_xy(id, 40.);
        self.tabs_at -= if dx.abs() > dy.abs() { dx } else { dy };
        // A tab that was just chosen, or that the Tab key just reached, comes into view.
        let ids: Vec<Id> = vms.iter().map(|vm| tab_id(&vm.id)).collect();
        let reached = ids
            .iter()
            .position(|id| ui.focus_visible() && ui.has_focus(*id))
            .or_else(|| vms.iter().position(|vm| self.is_chosen(vm)));
        let seen = (reached.map(|i| ids[i]), view.w);
        if self.tabs_seen != seen
            && let Some(i) = reached
        {
            let start: f32 = widths[..i].iter().sum();
            let end = start + widths[i] + FADE - view.w;
            self.tabs_at = self.tabs_at.max(end).min(start - FADE);
        }
        self.tabs_seen = seen;
        let most = (whole - view.w).max(0.);
        self.tabs_at = self.tabs_at.clamp(0., most);
        let hit = tab_area(ui, view);
        ui.p.scroll_region(hit, id);
        ui.clip(hit, |ui| {
            let mut x = view.x - self.tabs_at;
            for ((vm, &width), &asking) in vms.iter().zip(&widths).zip(&marks) {
                self.paint_tab(ui, Rect::new(x, view.y, width - 2., view.h), vm, asking);
                x += width;
            }
        });
        if arrow > 0. {
            let tip = self.words.t("window.more_tabs");
            let ends = [
                ("tabs-left", Icon::Left, row.x, self.tabs_at, -view.w),
                (
                    "tabs-right",
                    Icon::Right,
                    view.right(),
                    most - self.tabs_at,
                    view.w,
                ),
            ];
            for (key, icon, x, hidden, page) in ends {
                let at = Rect::new(x, view.y + 3., arrow, 28.);
                if hidden > 1. {
                    fade(ui, view, page < 0., t.sunken);
                }
                if look::icon_button(ui, Id::of(key), at, icon, tip, false, hidden > 1.) {
                    self.tabs_at += page * 0.8;
                }
            }
        }

        let mut x = view.right() + arrow;
        if let Some(text) = making {
            let at = Rect::new(x, view.y, making_width, view.h - 1.);
            if let Some(meter) = self.session.making_meter() {
                meter::compact(
                    ui,
                    at.pad(10., 0.),
                    self.session.making().unwrap_or_default(),
                    &meter,
                );
            } else {
                ui.caption(at.inset(13., 0., 0., 0.), &text, style, t.muted);
            }
            x = at.right();
        }
        if self.session.snapshot().is_none() {
            return;
        }
        let free = !self.session.is_busy(CREATE);
        let tip = self.words.of(label::NEW);
        let at = Rect::new(x + 4., view.y + 3., 28., 28.);
        if look::icon_button(ui, Id::of("new"), at, Icon::Plus, tip, false, free) {
            self.open_new(Size::default());
        }
    }

    fn paint_tab(&mut self, ui: &mut Ui, r: Rect, vm: &Vm, asking: Option<bool>) {
        let t = ui.theme;
        let id = tab_id(&vm.id);
        self.controls.row(ui, vm, r, &mut self.picker);
        if self.controls.renaming(vm) {
            self.controls
                .field(ui, &self.session, r.pad(4., 0.), r, true);
            return;
        }
        ui.p.hitbox(tab_area(ui, r), id, CursorIcon::Default);
        ui.focusable(id, FocusKind::Activate, r.inset(5., 5., 5., 5.), 5.);
        if ui.clicked(id) {
            self.choose(vm.id.clone());
        }
        let chosen = self.nav.page() == &Page::Sandbox && self.is_chosen(vm);
        if chosen {
            // Round at the top only: the tab goes over into the window.
            ui.clip(r, |ui| ui.p.rounded(r.with_h(r.h + 9.), 9., t.page));
        }
        let mut inner = r.inset(13., 0., 13., 1.);
        let mark = inner.cut_left(14.).center_v(14.);
        inner.cut_left(8.);
        if vm.state == VmState::Error {
            ui.p.icon(Icon::Warning.id(), mark, t.amber);
        } else {
            self.sandbox_logo(ui, mark, vm);
        }
        let ink = if chosen || ui.hovered(id) {
            t.ink
        } else {
            t.muted
        };
        let style = ui.style().with_size(12.5).weight(500);
        if let Some(asking) = asking {
            if asking {
                ui.p.rounded(inner.cut_right(14.).center(7., 7.), 4., t.amber);
            } else {
                ui.p.bordered(
                    inner.cut_right(14.).center(10., 10.),
                    5.,
                    t.page,
                    1.6,
                    chat::coral(self.dark(ui)),
                );
            }
        }
        let name = cut(ui, &vm.name, inner.w, style);
        ui.p.label(inner, &name, style, ink);
        let mut tip = format!("{}: {}", vm.name, self.session.state_text(vm));
        if let Some(asks) = asking {
            tip.push_str(" · ");
            tip.push_str(
                self.words
                    .t(if asks { "sandbox.dot" } else { "sandbox.ring" }),
            );
        }
        ui.tooltip(id, r, &tip);
    }

    /// The window buttons where the system draws none (Windows and Linux).
    pub(super) fn paint_caption(&self, ui: &mut Ui, area: Rect, maximized: bool) {
        let t = ui.theme;
        let size = if maximized {
            (Icon::Restore, self.words.t("window.restore"))
        } else {
            (Icon::Maximize, self.words.t("window.maximize"))
        };
        let buttons = [
            (
                "minimize",
                (Icon::Minimize, self.words.t("window.minimize")),
                WindowRequest::Minimize,
            ),
            ("maximize", size, WindowRequest::Maximize(!maximized)),
            (
                "close",
                (Icon::Close, self.words.of(label::CLOSE)),
                WindowRequest::Close,
            ),
        ];
        ui.on_layer(layer::WINDOW_CONTROLS, |ui| {
            let mut area = area;
            for (key, (icon, tip), request) in buttons {
                let at = area.cut_left(CAPTION);
                let id = Id::of(key);
                let mut ink = t.ink2;
                if ui.hovered(id) {
                    let close = request == WindowRequest::Close;
                    let fill = if close { rgb(0xc42b1c) } else { t.accent_soft };
                    ui.p.fill(at, fill);
                    ink = if close { rgb(0xffffff) } else { t.ink };
                }
                ui.p.icon(icon.id(), at.center(16., 16.), ink);
                ui.p.hitbox(at, id, CursorIcon::Default);
                ui.focusable(id, FocusKind::Activate, at.inset(5., 5., 5., 5.), 5.);
                ui.tooltip(id, at, tip);
                if ui.clicked(id) {
                    ui.p.request_window(request);
                }
            }
        });
    }
}
