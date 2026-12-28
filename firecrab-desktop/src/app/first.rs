use super::*;
use crate::first::View;

#[derive(Default)]
pub(super) struct Setup {
    scroll: ScrollState,
    show: Option<&'static str>,
}

impl Desktop {
    pub(super) fn setup_page(&mut self, ui: &mut Ui, area: Rect, v: View) {
        let mut scroll = std::mem::take(&mut self.setup.scroll);
        scroll_view(ui, Id::of("setup"), area, &mut scroll, |ui, r| {
            let limit = if ui.bounds().w < 520. { 380. } else { 440. };
            let w = (r.w - 48.).clamp(120., limit);
            let x = r.x + (r.w - w) / 2.;
            let mut y = r.y + ((area.h - 420.) * 0.44).max(18.);
            let t = ui.theme;
            if let Some(logo) = self.logo {
                ui.p.image(logo, Rect::new(x, y, 56., 56.));
                y += 72.;
            }
            let style = ui.style().line_height(20.);
            y += look::paragraph(
                ui,
                (x, y),
                w,
                v.title,
                style.with_size(17.).weight(600).line_height(24.),
                t.ink,
            ) + 6.;
            y += look::paragraph(ui, (x, y), w, v.about, style, t.ink2) + 22.;
            for row in &v.rows {
                let mark = Rect::new(x, y, 20., 20.);
                match row.state {
                    "running" => work::spinner(ui, mark),
                    "failed" => {
                        ui.label(mark, "!", style.weight(700), t.red);
                    }
                    "done" => {
                        ui.label(mark, "✓", style.weight(600), t.green);
                    }
                    _ => {
                        ui.label(mark, "·", style.weight(600), t.ink2);
                    }
                }
                let name = ui.text(row.name, style.weight(600)).width;
                let stack = w < 340. || name > 126.;
                ui.label(
                    Rect::new(x + 22., y, w - 22., 20.),
                    row.name,
                    style.weight(600),
                    t.ink,
                );
                let dx = if stack {
                    y += 21.;
                    22.
                } else {
                    154.
                };
                let color = if row.state == "failed" { t.red } else { t.ink2 };
                y += look::paragraph(ui, (x + dx, y), w - dx, &row.text, style, color).max(20.)
                    + 13.;
            }
            y += 5.;
            let mut left = x;
            if let Some(label) = v.fix {
                if button(ui, left, y, "setup-fix", label, Kind::Strong) {
                    self.setup.show = None;
                    self.session.start_setup(false, true);
                }
                left += look::button_width(ui, label) + 6.;
            }
            if let Some(label) = v.button {
                if left + look::button_width(ui, label) > x + w {
                    y += 36.;
                    left = x;
                }
                let kind = if v.plain { Kind::Soft } else { Kind::Strong };
                if button(ui, left, y, "setup-start", label, kind) {
                    self.setup.show = None;
                    if v.running {
                        self.session.stop_setup();
                    } else {
                        self.session.start_setup(false, false);
                    }
                }
                left += look::button_width(ui, label) + 6.;
            }
            for (id, label, text) in [
                ("setup-show", v.show, &v.commands),
                ("setup-details", v.more, &v.details),
            ] {
                if text.is_empty() {
                    continue;
                }
                let width = look::button_width(ui, label);
                if left + width > x + w {
                    y += 36.;
                    left = x;
                }
                if button(ui, left, y, id, label, Kind::Quiet) {
                    self.setup.show = (self.setup.show != Some(id)).then_some(id);
                }
                left += width + 4.;
            }
            y += 42.;
            if !v.note.is_empty() {
                y += look::paragraph(ui, (x, y), w, v.note, style, t.ink2) + 8.;
            }
            if let Some(open) = self.setup.show {
                let text = if open == "setup-show" {
                    &v.commands
                } else {
                    &v.details
                };
                if !text.is_empty() {
                    let (height, copied) = preview(ui, x, y, w, text, v.copy);
                    if copied {
                        self.messages.push(self.words.copied(None), false);
                    }
                    y += height;
                }
            }
            y - r.y + 22.
        });
        self.setup.scroll = scroll;
    }
}

fn preview(ui: &mut Ui, x: f32, y: f32, w: f32, text: &str, copy: &str) -> (f32, bool) {
    let style = ui.style().with_size(12.).line_height(18.);
    let lines = ui.p.layout_wrapped(text, style, w - 54.);
    let at = Rect::new(x, y, w, lines.height + 24.);
    ui.p.rounded(at, 10., ui.theme.page);
    ui.p.draw_text(&lines, x + 12., y + 12., ui.theme.ink);
    let copied = look::icon_button(
        ui,
        Id::of("setup-copy"),
        Rect::new(at.right() - 36., y + 7., 28., 28.),
        Icon::Copy,
        copy,
        false,
        true,
    );
    if copied {
        ui.p.clipboard().write(text.to_owned());
    }
    (at.h, copied)
}

fn button(ui: &mut Ui, x: f32, y: f32, id: &str, label: &str, kind: Kind) -> bool {
    let at = Rect::new(x, y, look::button_width(ui, label), 30.);
    look::button(ui, Id::of(id), at, label, kind, true)
}
