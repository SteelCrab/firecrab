use super::screen::{BOLD, Button, DIM, NORMAL, Screen, button_rows, wrap};
use super::{Effect, Tui};
use crate::first::View;
use ratatui::crossterm::event::KeyCode::{self, *};

#[derive(Default)]
pub(super) struct Setup {
    panel: Option<char>,
    top: usize,
}

impl Tui {
    pub(super) fn setup_key(&mut self, key: KeyCode) -> Option<Effect> {
        let view = self.session.setup()?;
        let p = &mut self.setup;
        if let Some(panel) = p.panel {
            match key {
                Esc => *p = Setup::default(),
                Char('c') => {
                    return Some(Effect::CopyOutput(if panel == 'v' {
                        view.commands
                    } else {
                        view.details
                    }));
                }
                Up => p.top = p.top.saturating_sub(1),
                Down => p.top += 1,
                Home => p.top = 0,
                _ => return None,
            }
        } else {
            match key {
                Char('v') if !view.commands.is_empty() => p.panel = Some('v'),
                Char('d') if !view.details.is_empty() => p.panel = Some('d'),
                Enter if view.fix.is_some() => self.session.start_setup(true, true),
                Char('r') if view.fix.is_some() => self.session.start_setup(true, false),
                Enter if view.button.is_some() && !view.running => {
                    self.session.start_setup(true, false)
                }
                Esc if view.running => self.session.stop_setup(),
                _ => return None,
            }
        }
        Some(Effect::Redraw)
    }

    pub(super) fn setup_page(&self, s: &mut Screen<'_>, v: &View) {
        if let Some(panel) = self.setup.panel {
            let (title, text) = if panel == 'v' {
                (v.show, &v.commands)
            } else {
                (v.more, &v.details)
            };
            s.put(2, 3, title, BOLD);
            let rows: Vec<_> = text
                .lines()
                .flat_map(|line| wrap(line, s.w.saturating_sub(4).max(1)))
                .collect();
            let count = s.h.saturating_sub(7);
            let start = self.setup.top.min(rows.len().saturating_sub(count));
            for (i, line) in rows.iter().skip(start).take(count).enumerate() {
                s.put(2, 5 + i, line, NORMAL);
            }
            s.buttons(
                2,
                s.h - 2,
                s.w - 1,
                &[
                    Button::new("c", v.copy),
                    Button::new("Esc", self.words.t("word.close")),
                ],
            );
            return;
        }
        let wide = s.wide() && s.w >= 72 && s.h >= 22;
        if wide {
            s.crab();
        }
        let x = if wide { 32 } else { 2 };
        let width = s.w.saturating_sub(x + 1).clamp(8, 62);
        let mut buttons = Vec::new();
        if let Some(label) = v.fix {
            buttons.push(Button::enter(label));
        }
        if let Some(label) = v.button {
            buttons.push(if v.running {
                Button::new("Esc", label)
            } else if v.fix.is_some() {
                Button::new("r", label)
            } else if v.plain {
                Button::new("Enter", label)
            } else {
                Button::enter(label)
            });
        }
        if !v.commands.is_empty() {
            buttons.push(Button::new("v", v.show));
        }
        if !v.details.is_empty() {
            buttons.push(Button::new("d", v.more));
        }
        let bottom = s.h.saturating_sub(button_rows(&buttons, width).count());
        let mut y = if wide && s.h >= 27 { 6 } else { 3 };
        s.put(x, y, v.title, BOLD);
        y += 1;
        let note = wrap(v.about, width);
        if y + note.len() + 9 <= bottom {
            for line in note {
                s.put(x, y, &line, NORMAL);
                y += 1;
            }
            y += 1;
        }
        for row in &v.rows {
            let (mark, ink) = match row.state {
                "running" => (["◐", "◓", "◑", "◒"][self.session.setup.tick() % 4], BOLD),
                "done" => ("✓", s.colors.done()),
                "failed" => ("!", s.colors.error()),
                _ => ("·", DIM),
            };
            s.put(x, y, mark, ink);
            s.put(x + 2, y, row.name, BOLD);
            let dx = if width >= 46 {
                20
            } else {
                y += 1;
                2
            };
            let color = if row.state == "failed" { ink } else { NORMAL };
            for line in wrap(&row.text, width - dx) {
                if y >= bottom {
                    break;
                }
                s.put(x + dx, y, &line, color);
                y += 1;
            }
        }
        for line in wrap(v.note, width) {
            if y < bottom && !line.is_empty() {
                s.put(x, y, &line, DIM);
                y += 1;
            }
        }
        s.buttons(x, (y + 1).min(bottom), x + width, &buttons);
    }
}
