use super::{Button, DIM, Hit, Line, NORMAL, Panel, REVERSE, Screen, Span, Tui, label, wrap};
use crate::tui::pictures::TITLE;
use crate::tui::screen::Width;

impl Tui {
    pub(super) fn view(&self, s: &mut Screen<'_>, selected: usize) -> usize {
        let w = self.words;
        let mut panel = Panel::new(s, 50);
        let choices = [
            (w.t("pictures.auto"), w.t("pictures.auto_text")),
            (w.t("pictures.text"), w.t("pictures.text_text")),
            (w.t("pictures.graphics"), w.t("pictures.graphics_text")),
        ];
        let column = choices
            .iter()
            .map(|(name, _)| name.width() + 1)
            .max()
            .unwrap_or_default()
            .max(16);
        for (i, (name, text)) in choices.into_iter().enumerate() {
            let (mark, ink) = if selected == i {
                panel.focus = Some(panel.rows.len());
                ("› ", REVERSE)
            } else {
                ("  ", NORMAL)
            };
            let room = panel.width - panel.pad - 2;
            let mut line = vec![
                Span::styled(format!("{mark}{name}"), ink),
                Span::raw(" ".repeat(column.saturating_sub(name.width()))),
            ];
            for part in wrap(text, room.saturating_sub(column + 2)) {
                line.push(Span::styled(part, DIM));
                panel.row(Line::from(line), Some(Hit::Pictures(i)));
                line = vec![Span::raw(" ".repeat(column + 2))];
            }
        }
        panel.space();
        panel.text(
            &w.fill("word.now", &[("value", &self.pictures.now(w))]),
            DIM,
        );
        let keys = [
            Button::enter(w.t("word.choose")),
            Button::new("Esc", w.of(label::CANCEL)),
        ];
        panel.draw(s, w.of(TITLE), &keys, 0, 1, 1)
    }
}
