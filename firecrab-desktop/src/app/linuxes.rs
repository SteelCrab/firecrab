use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, NamedKey, Rect, layer, rgb};

use crate::create::Linux;
use crate::distro::Distro;
use crate::icons::Icon;
use crate::words::Words;

#[derive(Default)]
pub(super) struct Picker {
    expanded: bool,
    cursor: usize,
    top: usize,
    scroll: f32,
}

impl Picker {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        at: Rect,
        rows: &[Linux<'_>],
        selected: &mut usize,
        w: Words,
        dark: bool,
    ) {
        const HEIGHT: f32 = 28.;
        let id = Id::of("image");
        let open = ui.popup_open(id);
        let t = ui.theme;
        ui.p.bordered(at, 7., t.surface, 1., if open { t.accent } else { t.line });
        let mut inner = at.pad(10., 0.);
        ui.p.icon(Icon::Down.id(), inner.cut_right(14.).center_v(14.), t.muted);
        if let Some(row) = rows.get(*selected) {
            let distro = Distro::of(row.reference);
            let ink = rgb(distro.color(dark));
            ui.p.icon(
                Icon::logo(distro.logo),
                inner.cut_left(16.).center_v(16.),
                ink,
            );
            inner.cut_left(8.);
            let title = if row.installed {
                row.title()
            } else {
                row.source.label(w)
            };
            label(
                ui,
                inner,
                &title,
                if row.needs_update {
                    w.t("guest.needs_update")
                } else {
                    row.reference
                },
            );
        }
        ui.p.hitbox(at, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Activate, at, 7.);
        if ui.clicked(id)
            || !open && (ui.key_for(id, NamedKey::ArrowDown) || ui.key_for(id, NamedKey::ArrowUp))
        {
            self.cursor = *selected;
            self.scroll = 0.;
            ui.open_popup((!open).then_some(id));
            return;
        }
        if !open {
            return;
        }

        let shown = rows
            .iter()
            .take_while(|row| self.expanded || !row.more)
            .count();
        let count = shown + usize::from(shown < rows.len());
        if count == 0 {
            return;
        }
        if ui.key_for(id, NamedKey::ArrowDown) {
            self.cursor = (self.cursor + 1) % count;
        } else if ui.key_for(id, NamedKey::ArrowUp) {
            self.cursor = (self.cursor + count - 1) % count;
        } else if ui.key_for(id, NamedKey::Home) {
            self.cursor = 0;
        } else if ui.key_for(id, NamedKey::End) {
            self.cursor = count - 1;
        }
        self.cursor = self.cursor.min(count - 1);
        let choose = ui.key_for(id, NamedKey::Enter) || ui.key_for(id, NamedKey::Space);
        let visible = count.min(((ui.bounds().h - 24.) / HEIGHT).max(1.) as usize);
        let height = visible as f32 * HEIGHT + 8.;
        let y = (at.bottom() + 4.).min(ui.bounds().bottom() - height - 8.);
        let paper = Rect::new(at.x, y, at.w, height);
        let menu = id.with("menu");
        let (_, wheel) = ui.take_scroll_xy(menu, HEIGHT);
        self.top = self
            .top
            .min(self.cursor)
            .max((self.cursor + 1).saturating_sub(visible))
            .min(count - visible);
        if wheel != 0. {
            self.scroll -= wheel;
            let rows = (self.scroll / HEIGHT).trunc() as isize;
            self.scroll %= HEIGHT;
            self.top = self.top.saturating_add_signed(rows).min(count - visible);
            if self.top == 0 && self.scroll < 0. || self.top == count - visible && self.scroll > 0.
            {
                self.scroll = 0.;
            }
            self.cursor = self.cursor.clamp(self.top, self.top + visible - 1);
        }
        let mut picked = choose.then_some(self.cursor);
        ui.on_layer(layer::MODAL_POPUP, |ui| {
            ui.p.shadow(paper, 9., 14., t.shadow);
            ui.p.bordered(paper, 9., t.surface, 1., t.line);
            ui.p.hitbox(paper, menu, CursorIcon::Default);
            ui.p.scroll_region(paper, menu);
            ui.popup_hitbox(menu);
            let mut list = paper.pad(4., 4.);
            for (i, row) in rows.iter().enumerate().skip(self.top).take(visible) {
                let item = id.with(("item", i));
                let r = list.cut_top(HEIGHT);
                ui.p.hitbox(r, item, CursorIcon::Pointer);
                ui.popup_hitbox(item);
                if ui.clicked(item) {
                    picked = Some(i);
                }
                if ui.hovered(item) || self.cursor == i {
                    ui.p.rounded(r, 6., t.hover);
                }
                let mut line = r.pad(8., 0.);
                if i == shown {
                    ui.label(
                        line,
                        &crate::look::isolate(w.t("sandbox.find_more")),
                        ui.style(),
                        t.ink,
                    );
                    continue;
                }
                let distro = Distro::of(row.reference);
                let color = rgb(distro.color(dark));
                ui.p.icon(
                    Icon::logo(distro.logo),
                    line.cut_left(16.).center_v(16.),
                    color,
                );
                line.cut_left(8.);
                if !row.installed {
                    let text = w.t("sandbox.download");
                    let small = ui.style().with_size(12.);
                    let width = (ui.text(text, small).width.ceil() + 1.).min(line.w / 2.);
                    ui.label(
                        line.cut_right(width),
                        &crate::look::isolate(text),
                        small,
                        t.muted,
                    );
                    line.cut_right(6.);
                }
                label(
                    ui,
                    line,
                    &row.title(),
                    if row.needs_update {
                        w.t("guest.needs_update")
                    } else {
                        row.reference
                    },
                );
            }
        });
        if let Some(i) = picked {
            if i == shown {
                self.expanded = true;
                self.cursor = i;
                ui.repaint();
            } else {
                *selected = i;
                ui.open_popup(None);
            }
        }
    }
}

fn label(ui: &mut Ui, mut line: Rect, name: &str, alias: &str) {
    let name = crate::look::isolate(name);
    let width = ui.text(&name, ui.style()).width.ceil() + 10.;
    ui.label(
        line.cut_left(width.min(line.w)),
        &name,
        ui.style(),
        ui.theme.ink,
    );
    if line.w > 40. && name != alias {
        ui.label(
            line,
            alias,
            ui.style().mono().with_size(11.5),
            ui.theme.muted,
        );
    }
}
