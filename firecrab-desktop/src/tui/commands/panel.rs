use super::{Effect, Target, Tui};
use crate::session::panel::Card;
use crate::tui::input::Hit;
use crate::tui::screen::{BOLD, DIM, NORMAL, Screen, wrap};

impl Tui {
    pub(super) fn panel_action(&mut self, key: char) -> Option<Effect> {
        if self.on_updates() {
            self.update_key(ratatui::crossterm::event::KeyCode::Char(key));
            return Some(Effect::Redraw);
        }
        let group = self.cmd.group(&self.session)?;
        let b = self
            .session
            .panel(group.key)?
            .buttons
            .into_iter()
            .find(|b| b.key == key)?;
        if b.path == "notes" {
            self.cmd.notes = self.cmd.notes.is_none().then_some(0);
        } else if b.path == "check" {
            self.session.check_update(true);
        } else if b.path == "retry" {
            self.session.retry_service();
        } else if b.path == "start" {
            return self.start_service();
        } else if let Some(form) = self.session.commands.catalog().and_then(|c| b.form(c)) {
            self.open_command(form);
        }
        Some(Effect::Redraw)
    }
}

pub(super) fn draw(s: &mut Screen, mut y: usize, card: &Card) -> usize {
    let width = s.w.saturating_sub(6).max(1);
    let dot = match card.on {
        Some(true) => "● ",
        Some(false) => "○ ",
        None => "",
    };
    for (text, style) in [
        (&format!("{dot}{}", card.title), BOLD),
        (&card.detail, NORMAL),
        (&card.note, DIM),
    ] {
        if text.is_empty() {
            continue;
        }
        for line in wrap(text, width) {
            s.fit(4, y, width, &line, style);
            y += 1;
        }
    }
    let mut x = 4;
    for b in &card.buttons {
        let text = format!("[{}] {}", b.key, b.label);
        if x > 4 && x + ratatui::text::Span::raw(&text).width() >= s.w {
            x = 4;
            y += 1;
        }
        let end = s.fit(x, y, s.w.saturating_sub(x), &text, BOLD);
        s.hit(x, y, end, Hit::Command(Target::Panel(b.key)));
        x = end + 3;
    }
    (y + 1 + usize::from(!card.buttons.is_empty())).min(s.h.saturating_sub(4))
}

pub(super) fn notes(s: &mut Screen, top: &mut usize, card: &Card) {
    let width = s.w.saturating_sub(6).max(1);
    let first = s.top();
    let room = s.h.saturating_sub(first + 4);
    let mut lines = Vec::new();
    for line in &card.notes {
        for text in wrap(&line.text, width) {
            lines.push((text, line.heading));
        }
    }
    *top = (*top).min(lines.len().saturating_sub(room));
    if let Some(b) = card.buttons.iter().find(|b| b.path == "notes") {
        let end = s.fit(4, first, width, &format!("[d] {}  ↑ ↓", b.label), BOLD);
        s.hit(4, first, end, Hit::Command(Target::Panel('d')));
    }
    for (i, (text, heading)) in lines.iter().skip(*top).take(room).enumerate() {
        s.fit(
            4,
            first + i + 2,
            width,
            text,
            if *heading { BOLD } else { NORMAL },
        );
    }
}
