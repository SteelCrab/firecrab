use super::{Card, button, ink};
use crate::words::Words;
use podbag_ui::ui::Ui;
use podbag_ui::{Id, Rect, TextStyle};

impl Card {
    pub(super) fn side_steps(&mut self, ui: &mut Ui, column: Rect, words: Words, dark: bool) {
        let ai = self.player.scene.key.contains('/');
        let rtl = words.lang.rtl();
        let steps = &self.player.scene.steps;
        let current = self.player.scene.step(self.player.time);
        let space = column.inset(0., if self.other.is_some() { 32. } else { 0. }, 0., 32.);
        let width = space.w - 30.;
        let mut style = TextStyle::new(13.).line_height(18.);
        let measure = |ui: &mut Ui, style: TextStyle| {
            steps
                .iter()
                .map(|(_, key)| {
                    let text = words.t(key);
                    let regular = ui.p.layout_wrapped(text, style, width);
                    let bold = ui.p.layout_wrapped(text, style.weight(600), width);
                    regular.height.max(bold.height)
                })
                .collect::<Vec<_>>()
        };
        let heights = measure(ui, style);
        let gaps = (steps.len() - 1) as f32 * 6.;
        let total = heights.iter().sum::<f32>() + gaps;
        let short = total > space.h;
        // The longest active step determines the space even when a shorter one is selected.
        let reserved = if short {
            style = TextStyle::new(12.5).line_height(17.);
            let longest = measure(ui, style).into_iter().fold(0., f32::max);
            longest + (steps.len() - 1) as f32 * 23.
        } else {
            total
        };
        let mut y = space.y + (space.h - reserved).max(0.) / 2.;
        let mut seek = None;
        for (i, &(_, key)) in steps.iter().enumerate() {
            let active = i == current;
            let label = words.t(key);
            let text_style = if active { style.weight(600) } else { style };
            let text = if short && !active {
                ui.p.layout(label, text_style, Some(width))
            } else {
                ui.p.layout_wrapped(label, text_style, width)
            };
            let height = if short { text.height } else { heights[i] };
            let row = Rect::new(column.x, y, column.w, height);
            let colour = ink(if active { "ink" } else { "muted" }, dark, ai);
            let line = Rect::new(
                if rtl { row.right() - 3. } else { row.x },
                y,
                3.,
                text.height,
            );
            ui.p.rounded(line, 1.5, ink("edge", dark, ai));
            if active {
                let progress = self.player.progress(i) as f32;
                if progress > 0. {
                    ui.p.rounded(line.with_h(line.h * progress), 1.5, colour);
                }
            }
            let number = ui.text(&format!("{}.", i + 1), text_style);
            let x = if rtl {
                row.right() - 10. - number.width
            } else {
                row.x + 10.
            };
            ui.p.draw_text(&number, x, y, colour);
            let x = if rtl { row.x } else { row.x + 30. };
            ui.p.draw_text(&text, x, y, colour);
            let id = Id::of(("film-step", self.player.scene.key, i));
            let name = words.fill("scene.card.step", &[("count", &(i + 1).to_string())]);
            if button(ui, id, row, &format!("{name} · {label}")) {
                seek = Some(i);
            }
            y += height + 6.;
        }
        if let Some(step) = seek {
            self.player.seek(step);
            ui.repaint();
        }
    }
}
