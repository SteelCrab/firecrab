use super::*;
use crate::session::panel::Card;

pub(super) fn draw(ui: &mut Ui, r: Rect, card: &Card, notes: bool) -> (f32, Option<usize>) {
    let mut press = None;
    let mut y = r.y + 10.;
    let width = (r.w - 28.).max(1.);
    for (line, text) in [&card.title, &card.detail, &card.note]
        .into_iter()
        .enumerate()
    {
        if text.is_empty() {
            continue;
        }
        let mut buttons = Vec::new();
        let mut space = 0.;
        for (i, b) in card.buttons.iter().enumerate() {
            if line != usize::from(b.key == 'e' || (b.key == 'd' && !card.detail.is_empty())) {
                continue;
            }
            let w = look::button_width(ui, &b.label).min(width);
            buttons.push((i, b, w));
            space += w + 6.;
        }
        let below = width - space < 260.;
        let mut x = r.x + 14.;
        if line == 0
            && let Some(on) = card.on
        {
            ui.p.rounded(
                Rect::new(x, y + 10., 8., 8.),
                4.,
                if on { ui.theme.green } else { ui.theme.muted },
            );
            x += 14.;
        }
        let (style, ink) = if line == 0 {
            (ui.style().weight(600), ui.theme.ink)
        } else {
            (ui.style().with_size(12.5), ui.theme.ink2)
        };
        let room = width - (x - r.x - 14.) - if below { 0. } else { space + 4. };
        let height = look::paragraph(
            ui,
            (x, y + 4.),
            room.max(1.),
            text,
            style.line_height(20.),
            ink,
        ) + 8.;
        if below {
            y += height;
        }
        x = r.x + 14. + (width - space + 6.).max(0.);
        for (i, b, w) in buttons {
            if x + w > r.x + r.w - 13. {
                x = r.x + 14.;
                y += 34.;
            }
            let at = Rect::new(x, y, w, 28.);
            let kind = if b.path == "update" {
                Kind::Strong
            } else {
                Kind::Soft
            };
            if look::button(ui, Id::of(("panel", b.key)), at, &b.label, kind, true) {
                press = Some(i);
            }
            x += w + 6.;
        }
        y += if !below {
            height.max(28.)
        } else if space > 0. {
            28.
        } else {
            0.
        };
        y += 4.;
    }
    if notes {
        for line in &card.notes {
            let style = ui
                .style()
                .with_size(13.)
                .line_height(21.)
                .weight(if line.heading { 600 } else { 400 });
            if line.heading {
                y += 6.;
            }
            y += look::paragraph(ui, (r.x + 14., y), width, &line.text, style, ui.theme.ink);
        }
    }
    let h = y + 6. - r.y;
    ui.p.bordered(
        r.with_h(h),
        10.,
        podbag_ui::Color::TRANSPARENT,
        1.,
        ui.theme.line,
    );
    (h + 14., press)
}
