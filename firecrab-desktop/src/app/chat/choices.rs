//! The same raised selection appears in the chat, permissions and work views.

use super::*;
use ai::Preset;

pub(in crate::app) const PRESETS: [Preset; 4] =
    [Preset::LookOnly, Preset::Ask, Preset::Approve, Preset::All];

#[derive(Clone, Copy)]
pub(in crate::app) enum Mode {
    Bar,
    Presets(Words),
    Popup(Option<usize>),
    Busy,
}

pub(in crate::app) type Part<'a> = (Id, &'a str, Option<Icon>);

fn part_width(ui: &mut Ui, part: &Part, on: bool) -> f32 {
    let (_, label, icon) = *part;
    let style = ui.style().with_size(12.).weight(600);
    match icon {
        Some(_) if on => ui.text(label, style).width.ceil() + 39.,
        Some(_) => 33.,
        None => ui.text(label, style).width.ceil() + 20.,
    }
}

pub(in crate::app) fn width(ui: &mut Ui, parts: &[Part], chosen: Option<usize>) -> f32 {
    parts
        .iter()
        .enumerate()
        .map(|(i, part)| part_width(ui, part, chosen == Some(i)))
        .sum::<f32>()
        + 4.
}

pub(in crate::app) fn segments(
    ui: &mut Ui,
    at: Rect,
    parts: &[Part],
    chosen: Option<usize>,
    mode: Mode,
) -> Option<usize> {
    let t = ui.theme;
    let bar = if t.page == t.surface {
        t.gray_soft
    } else if matches!(mode, Mode::Bar | Mode::Presets(_)) {
        t.sunken
    } else {
        t.page
    };
    let raised = if t.page == t.surface {
        t.surface
    } else {
        t.accent_soft
    };
    let mut row = at.pad(2., 2.);
    let scale = row.w / (width(ui, parts, chosen) - 4.);
    ui.p.rounded(at, 7., bar);
    let mut click = None;
    for (i, &(id, label, icon)) in parts.iter().enumerate() {
        let on = chosen == Some(i);
        let natural = part_width(ui, &parts[i], on);
        let at = row.cut_left(natural * scale);
        if on {
            ui.p.shadow(at, 5., 2., t.shadow);
            ui.p.rounded(at, 5., raised);
        } else if ui.hovered(id) {
            ui.p.rounded(at, 5., t.accent_soft);
        }
        let ink = if on && !matches!(mode, Mode::Busy) {
            t.ink
        } else {
            t.muted
        };
        let style = ui.style().with_size(12.).weight(if on { 600 } else { 400 });
        let mut inner = at;
        if let Some(icon) = icon {
            let r = if on { inner.cut_left(28.) } else { inner };
            ui.p.icon(icon.id(), r.center(15., 15.), ink);
        }
        if icon.is_none() || on {
            let w = ui.text(label, style).width.ceil().min(inner.w);
            if icon.is_none() {
                inner = inner.center(w, inner.h);
            }
            ui.label(inner, label, style, ink);
        }
        let pressed = match mode {
            Mode::Bar => sidebar::hit(ui, id, at, label),
            Mode::Presets(w) => sidebar::hit(ui, id, at, view::preset(Some(PRESETS[i]), w).1),
            Mode::Busy => false,
            Mode::Popup(lit) => {
                if lit == Some(i) {
                    ui.p.bordered(at, 5., Color::TRANSPARENT, 1., t.muted);
                }
                ui.p.hitbox(at, id, CursorIcon::Pointer);
                ui.popup_hitbox(id);
                ui.clicked(id)
            }
        };
        if pressed {
            click = Some(i);
        }
    }
    click
}
