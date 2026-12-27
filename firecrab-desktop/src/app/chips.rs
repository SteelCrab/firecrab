//! A row of chips that scrolls sideways: the windows of a screen, the terminals of a sandbox.
use super::*;
use crate::look::Mark;

const TITLE: f32 = 160.;

pub(super) struct Chip<'a> {
    pub key: u64,
    pub name: &'a str,
    pub mark: Mark,
    pub chosen: bool,
    /// The tooltip of its ×.
    pub close: String,
}

/// How far the row is scrolled, and the chip it last brought into view with its place, its
/// width and the width of the row then.
#[derive(Default)]
pub(super) struct Strip {
    at: f32,
    seen: Option<(u64, f32, f32, f32)>,
}

pub(super) enum Picked {
    Show(u64),
    Close(u64),
}

pub(super) fn paint_mark(ui: &mut Ui, mark: Mark, at: Rect) {
    match mark {
        Mark::Image(image) => ui.p.image(image, at),
        Mark::Icon(icon) => ui.p.icon(icon.id(), at, ui.theme.ink2),
    }
}

/// One chip per entry, as high as `row`. Only with `free` can the person switch or close.
/// Also returns the width the chips take.
pub(super) fn chips(
    ui: &mut Ui,
    (id, row): (Id, Rect),
    chips: &[Chip],
    strip: &mut Strip,
    free: bool,
) -> (Option<Picked>, f32) {
    let t = ui.theme;
    let style = ui.style().with_size(12.5);
    let close = if free { 22. } else { 0. };
    let laid: Vec<_> = chips
        .iter()
        .map(|chip| {
            let title = cut(ui, chip.name, TITLE, style);
            let width = 8. + 16. + 6. + ui.text(&title, style).width.ceil() + 10. + close;
            (title, width)
        })
        .collect();
    let whole = laid.iter().map(|c| c.1 + 4.).sum::<f32>() - 4.;
    let most = (whole - row.w).max(0.);
    let mut scrolled = false;
    if most > 0. {
        let (dx, dy) = ui.take_scroll_xy(id, 40.);
        strip.at -= if dx.abs() > dy.abs() { dx } else { dy };
        scrolled = dx != 0. || dy != 0.;
        ui.p.scroll_region(row, id);
    }
    // The chosen chip comes into view, clear of the fades, when it, its place, its width or the
    // room changes. The person's own scrolling stays.
    let front = chips.iter().position(|c| c.chosen);
    let start = |i: usize| laid[..i].iter().map(|c| c.1 + 4.).sum::<f32>();
    let seen = front.map(|i| (chips[i].key, start(i), laid[i].1, row.w));
    if strip.seen != seen
        && !scrolled
        && let Some(i) = front
    {
        let start = start(i);
        strip.at = strip
            .at
            .max(start + laid[i].1 + FADE - row.w)
            .min(start - FADE);
    }
    strip.seen = seen;
    strip.at = strip.at.clamp(0., most);
    let mut picked = None;
    ui.clip(row, |ui| {
        let mut x = row.x - strip.at;
        for (chip, (title, width)) in chips.iter().zip(&laid) {
            let at = Rect::new(x, row.y, *width, row.h);
            x += width + 4.;
            let key = id.with(chip.key);
            let shut = key.with("close");
            let pointed = ui.hovered(key) || ui.hovered(shut);
            let fill = if chip.chosen {
                t.gray_soft
            } else if free && pointed {
                t.hover
            } else {
                podbag_ui::Color::TRANSPARENT
            };
            ui.p.rounded(at, 7., fill);
            let mut inner = at.pad(8., 0.);
            paint_mark(ui, chip.mark, inner.cut_left(16.).center_v(16.));
            inner.cut_left(6.);
            let button = inner.cut_right(close);
            let ink = if chip.chosen { t.ink } else { t.muted };
            ui.label(inner, title, style, ink);
            let cursor = if free {
                CursorIcon::Pointer
            } else {
                CursorIcon::Default
            };
            ui.p.hitbox(at, key, cursor);
            if title != chip.name {
                ui.tooltip(key, at, &look::isolate(chip.name));
            }
            if !free {
                continue;
            }
            ui.focusable(key, FocusKind::Activate, at, 7.);
            if ui.clicked(key) {
                picked = Some(Picked::Show(chip.key));
            }
            if chip.chosen || pointed {
                let at = button.with_w(20.).center_v(20.);
                if look::icon_button(ui, shut, at, Icon::Close, &chip.close, false, true) {
                    picked = Some(Picked::Close(chip.key));
                }
            }
        }
        // Chips past an edge fade out there, as the sandbox tabs do.
        for (hidden, left) in [(strip.at, true), (most - strip.at, false)] {
            if hidden > 1. {
                fade(ui, row, left, t.page);
            }
        }
    });
    if picked.is_some() {
        ui.repaint();
    }
    (picked, whole.clamp(0., row.w))
}
