use ratatui::text::{Line, Span};

use crate::tui::dialog::Panel;
use crate::tui::input::Hit;
use crate::tui::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, wrap};
use crate::words::label;

use super::fields::choices;
use super::{Popup, Target, Tui};

impl Tui {
    pub(in crate::tui) fn command_popup(&self, s: &mut Screen<'_>, popup: &Popup) -> usize {
        let w = self.words;
        let cancel = Button::new("Esc", w.of(label::CANCEL));
        match popup {
            Popup::Item(item, at) => {
                let Some(group) = self.cmd.group(&self.session) else {
                    return 0;
                };
                let mut p = Panel::new(s, 40);
                for (i, command) in group.menu(item).iter().enumerate() {
                    let (mark, ink) = if i == *at {
                        ("› ", REVERSE)
                    } else {
                        ("  ", NORMAL)
                    };
                    p.row(
                        Span::styled(format!("{mark}{}", command.name(w)), ink),
                        Some(Hit::Command(Target::Item(i))),
                    );
                }
                p.focus = Some(*at);
                let keys = [Button::enter(w.t("word.open")), cancel];
                p.draw(s, &item.choice.name, &keys, 0, 1, 1)
            }
            Popup::Pick(search, at) => {
                let Some(field) = self
                    .session
                    .commands
                    .form
                    .as_ref()
                    .and_then(|form| self.cmd.fields.field(form))
                else {
                    return 0;
                };
                let mut p = Panel::new(s, 60);
                let input = p.edit(search, 0);
                p.row(input, None);
                p.space();
                let found = choices(field, &search.text);
                let room = (s.h - 8).min(10);
                let start = (at + 1).saturating_sub(room);
                for (i, choice) in found.iter().enumerate().skip(start).take(room) {
                    let (mark, ink) = if i == *at {
                        ("› ", REVERSE)
                    } else {
                        ("  ", NORMAL)
                    };
                    p.row(
                        Span::styled(format!("{mark}{}", choice.shown()), ink),
                        Some(Hit::Command(Target::Choice(i))),
                    );
                }
                if found.is_empty() {
                    p.text(w.of(label::NO_CHOICES), DIM);
                }
                let keys = [Button::enter(w.t("word.choose")), cancel];
                p.draw(s, field.label(w), &keys, 0, 1, 1)
            }
            Popup::Confirm(line, warning) => {
                let mut p = Panel::new(s, 64);
                let Some(form) = self.session.commands.form.as_ref() else {
                    return 0;
                };
                if !form.command.deletes() {
                    p.text(&line.shown(), BOLD);
                    p.space();
                }
                p.text(warning, NORMAL);
                let confirm = form.command.confirm(w);
                let keys = [Button::new("y", confirm), cancel.strong()];
                p.draw(s, &form.question(w), &keys, self.scroll, 2, 1)
            }
            Popup::Quit(text) => {
                let mut p = Panel::new(s, 64);
                p.text(text, NORMAL);
                let keys = [
                    Button::new("y", w.of(label::QUIT)),
                    Button::new("Esc", w.of(label::KEEP_RUNNING)).strong(),
                ];
                p.draw(s, w.of(label::QUIT), &keys, self.scroll, 2, 1)
            }
        }
    }

    pub(in crate::tui) fn command_help(&self, s: &mut Screen<'_>) -> usize {
        let w = self.words;
        let mut p = Panel::new(s, 68);
        for (key, text) in [
            ("/  Ctrl+/", w.of(label::FIND_COMMAND)),
            ("↑ ↓", w.t("keys.group")),
            ("Tab", w.t("sidebar.focus")),
            ("← →", w.t("keys.tabs")),
            ("Ctrl+Tab", w.t("keys.next_tab")),
            ("Enter", w.t("keys.enter")),
            ("Ctrl+Enter", w.of(label::RUN)),
            ("Backspace", w.t("keys.empty_line")),
            ("Tab", w.t("keys.path")),
            ("↑↓ PgUp PgDn", w.t("keys.scroll")),
            ("Home End", w.t("keys.ends")),
            ("r", w.of(label::RUN_AGAIN)),
            ("c", w.of(label::COPY_RESULT)),
            ("x", w.of(label::STOP)),
            ("y", w.t("keys.confirm")),
            ("Esc", w.t("keys.back")),
            ("q  Ctrl+C", w.of(label::QUIT)),
        ] {
            for (i, line) in wrap(text, p.room() - 14).into_iter().enumerate() {
                let name = if i == 0 { key } else { "" };
                p.row(
                    Line::from(vec![
                        Span::styled(format!("{name:14}"), BOLD),
                        Span::raw(line),
                    ]),
                    None,
                );
            }
        }
        p.draw(
            s,
            w.of(label::ALL_COMMANDS),
            &[Button::new("Esc", w.of(label::CLOSE)).strong()],
            self.scroll,
            1,
            1,
        )
    }
}
