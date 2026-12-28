use super::{Target, Tui};
use crate::session::updates::{DOWNLOAD, STEPS};
use crate::tui::{
    input::Hit,
    screen::{BOLD, DIM, NORMAL, Screen, wrap},
};
use ratatui::crossterm::event::KeyCode::{self, *};

impl Tui {
    pub(in crate::tui) fn on_updates(&self) -> bool {
        self.cmd.active
            && self.in_list()
            && self.session.updates.has_history()
            && self
                .cmd
                .group(&self.session)
                .is_some_and(|g| g.key == "update")
    }

    pub(super) fn update_key(&mut self, key: KeyCode) {
        let count = self.session.updates.editions.len().max(1);
        let index = self.cmd.edition.min(count - 1);
        match key {
            Esc => self.focus_sidebar(),
            Down => self.cmd.update_top = self.cmd.update_top.saturating_add(1),
            Up => self.cmd.update_top = self.cmd.update_top.saturating_sub(1),
            PageDown => self.cmd.update_top = self.cmd.update_top.saturating_add(8),
            PageUp => self.cmd.update_top = self.cmd.update_top.saturating_sub(8),
            End => self.cmd.update_top = usize::MAX,
            Home => self.cmd.update_top = 0,
            Right | Left => {
                self.cmd.edition = if key == Right {
                    (index + 1) % count
                } else {
                    (index + count - 1) % count
                };
                self.cmd.update_top = 0;
                self.cmd.update_notes = false;
            }
            Char('a') => self.session.set_automatic(!self.session.updates.automatic),
            Char('d') => self.cmd.update_notes = !self.cmd.update_notes,
            Char('x') => self.session.cancel_update(),
            Char('c') => self.session.check_update(true),
            Char('u' | 'w') => {
                if key == Char('w') && self.session.unfinished().is_none() {
                    return;
                }
                self.cmd.update_top = 0;
                self.session.start_update(key == Char('w'), None)
            }
            _ => (),
        }
    }

    pub(super) fn draw_updates(&mut self, s: &mut Screen) {
        let u = &self.session.updates;
        let w = self.words;
        let panel = self.session.panel("update").unwrap_or_default();
        let width = s.w.saturating_sub(5).max(1);
        let mut rows = vec![];
        let mut add = |text: &str, style, action| {
            if !text.is_empty() {
                for line in wrap(text, width) {
                    rows.push((line, style, action))
                }
            }
        };
        let title = if u.latest.is_none()
            && !u.done
            && (u.automatic || self.session.update_problem())
            && !panel.title.is_empty()
        {
            panel.title
        } else {
            u.title(w)
        };
        add(&title, BOLD, None);
        add(&u.detail(w), NORMAL, None);
        if let Some(error) = &u.failure {
            add(error, NORMAL, None)
        }
        if u.command {
            add(w.t("update.hand"), NORMAL, None)
        }
        if let Some(command) = &u.manual_command {
            add(&format!("{} {command}", w.t("update.hand")), NORMAL, None)
        }
        if u.in_app && u.step.is_none() {
            add(w.t("update.in_app"), NORMAL, None)
        }
        if let Some(current) = u.step {
            for i in 0..STEPS.len() {
                let detail = if i == 0 {
                    format!(
                        " · {} / {} MB",
                        u.bytes / 1_000_000,
                        u.total.div_ceil(1_000_000)
                    )
                } else {
                    String::new()
                };
                add(
                    &format!(
                        "{} {}{detail}",
                        if i < current {
                            "✓"
                        } else if i == current {
                            "›"
                        } else {
                            "·"
                        },
                        w.t(u.step_key(i))
                    ),
                    if i == current { BOLD } else { DIM },
                    None,
                );
            }
        }
        if u.cancellable() {
            add(&format!("[x] {}", w.t("word.cancel")), BOLD, Some('x'))
        }
        if u.latest.is_some() && !u.running() {
            if u.download {
                add(DOWNLOAD, NORMAL, None);
            } else {
                if let Some(work) = self.session.unfinished() {
                    add(&work, NORMAL, None);
                    add(&format!("[w] {}", w.t("update.wait")), BOLD, Some('w'));
                }
                add(&format!("[u] {}", u.action(w)), BOLD, Some('u'));
            }
        }
        self.cmd.edition = self.cmd.edition.min(u.editions.len().saturating_sub(1));
        let tabs = u
            .editions
            .iter()
            .enumerate()
            .map(|(i, v)| {
                let dot = if crate::news::number(&v.version) > crate::news::number(&u.current) {
                    "•"
                } else {
                    ""
                };
                if i == self.cmd.edition {
                    format!("[{}{dot}]", v.version)
                } else {
                    format!("{}{dot}", v.version)
                }
            })
            .collect::<Vec<_>>()
            .join("  ");
        add(&format!("← {tabs} →"), BOLD, None);
        if let Some(edition) = u.editions.get(self.cmd.edition) {
            for feature in &edition.features {
                add(&feature.title, BOLD, None);
                add(&feature.sentence, NORMAL, None);
            }
            let local = crate::news::changelog(&edition.version)
                .and_then(|s| s.split_once('\n'))
                .map(|(_, n)| crate::session::panel::update::notes(n));
            let notes = if self.cmd.edition == 0 && !panel.notes.is_empty() {
                &panel.notes
            } else {
                local.as_ref().unwrap_or(&panel.notes)
            };
            if !notes.is_empty() || edition.other.is_some() {
                add(&format!("[d] {}", w.t("update.other")), BOLD, Some('d'));
                if self.cmd.update_notes || edition.features.is_empty() {
                    if let Some(other) = &edition.other {
                        add(&other.title, BOLD, None);
                        add(&other.sentence, NORMAL, None);
                    }
                    for line in notes {
                        add(&line.text, if line.heading { BOLD } else { NORMAL }, None)
                    }
                }
            } else if edition.known && edition.features.is_empty() {
                add(w.t("update.repairs"), DIM, None)
            }
        }
        if !u.running() {
            add(&format!("[c] {}", w.t("update.again")), BOLD, Some('c'))
        }
        add(
            &format!(
                "[a] {} {}",
                if u.automatic { "☑" } else { "☐" },
                w.t("update.automatic")
            ),
            NORMAL,
            Some('a'),
        );
        let top = s.top() + 1;
        let room = s.h.saturating_sub(top + 1);
        self.cmd.update_top = self.cmd.update_top.min(rows.len().saturating_sub(room));
        for (i, (line, style, action)) in
            rows.iter().skip(self.cmd.update_top).take(room).enumerate()
        {
            let x = s.fit(3, top + i, width, line, *style);
            if let Some(k) = action {
                s.hit(3, top + i, x, Hit::Command(Target::Panel(*k)))
            }
        }
        s.fit(3, s.h - 1, width, "↑ ↓   ← →   Esc", DIM);
    }
}
