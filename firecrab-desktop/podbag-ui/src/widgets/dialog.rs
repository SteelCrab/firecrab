//! A modal dialog: a backdrop over the window and a centered card on the modal layer.
//! While it shows, Tab moves only through its widgets.

use std::time::{Duration, Instant};

use winit::keyboard::NamedKey;
use winit::window::CursorIcon;

use crate::geom::Rect;
use crate::scene::{Id, layer};
use crate::ui::Ui;

/// Paints a dialog `width` wide. `content(ui, inner)` paints from the top of `inner`
/// and returns the height it used; the card fits it from the next frame on.
/// Returns true when the user asks to close it (Escape that no widget inside used).
pub fn dialog(ui: &mut Ui, id: Id, width: f32, content: impl FnOnce(&mut Ui, Rect) -> f32) -> bool {
    paint_dialog(ui, id, width, 1., content)
}

/// A dialog that rises into place as its backdrop dims. The clock starts on first paint.
pub fn opening_dialog(
    ui: &mut Ui,
    id: Id,
    width: f32,
    first_frame: &mut Option<Instant>,
    content: impl FnOnce(&mut Ui, Rect, Duration) -> f32,
) -> bool {
    const DURATION: Duration = Duration::from_millis(240);
    let now = ui.now();
    let start = *first_frame.get_or_insert(now);
    let elapsed = now.saturating_duration_since(start);
    let progress = if elapsed < DURATION {
        ui.repaint_at((now + Duration::from_millis(16)).min(start + DURATION));
        let fraction = elapsed.as_secs_f32() / DURATION.as_secs_f32();
        1. - (1. - fraction).powi(3)
    } else {
        1.
    };
    paint_dialog(ui, id, width, progress, |ui, r| content(ui, r, elapsed))
}

fn paint_dialog(
    ui: &mut Ui,
    id: Id,
    width: f32,
    progress: f32,
    content: impl FnOnce(&mut Ui, Rect) -> f32,
) -> bool {
    let t = ui.theme;
    let bounds = ui.bounds();
    let w = width.min(bounds.w - 48.);
    let known = ui.mem.heights.get(&id).copied();
    let h = known.unwrap_or(160.) + 38.;
    let card = Rect::new(
        bounds.x + (bounds.w - w) / 2.,
        bounds.y + ((bounds.h - h) / 2.).max(24.) + 8. * (1. - progress),
        w,
        h.min(bounds.h - 48.),
    );
    let used = ui.on_layer(layer::MODAL, |ui| {
        ui.p.fill(bounds, t.backdrop.with_alpha(progress));
        ui.p.hitbox(bounds, id.with("backdrop"), CursorIcon::Default);
        let inner = card.inset(22., 20., 22., 18.);
        let body = Rect::new(inner.x, inner.y, inner.w, f32::MAX / 4.);
        if progress == 0. && known.is_none() {
            // Measure the translated text before showing the card at its starting position.
            return ui.clip(Rect::default(), |ui| content(ui, body));
        }
        ui.p.shadow(card, 12., 20., t.shadow);
        ui.p.bordered(card, 12., t.surface, 1., t.line);
        ui.p.hitbox(card, id.with("card"), CursorIcon::Default);
        ui.clip(card, |ui| content(ui, body))
    });
    if known.is_none_or(|k| (k - used).abs() > 0.5) {
        ui.mem.heights.insert(id, used);
        ui.repaint();
    }
    ui.key_pressed(NamedKey::Escape).is_some()
}

/// Right-aligned buttons along the bottom of a dialog: returns their rects, right to left.
pub fn buttons_row(x: f32, y: f32, w: f32, widths: &[f32]) -> Vec<Rect> {
    let mut right = x + w;
    widths
        .iter()
        .map(|bw| {
            right -= bw;
            let r = Rect::new(right, y, *bw, 32.);
            right -= 8.;
            r
        })
        .collect()
}
