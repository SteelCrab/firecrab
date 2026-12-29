use super::{Effect, Tui, View, film};
use crate::service::{self, Allocation, Network};
use crate::tui::form::next;
use crate::tui::numbers::Fields;
use crate::tui::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, wrap};
use ratatui::crossterm::event::KeyCode::{self, *};

pub(super) struct Editor {
    pub numbers: Fields,
    network: Network,
    pub row: usize,
}

impl Editor {
    fn rows(&self, data: &Allocation) -> Vec<usize> {
        let mut rows = vec![0, 1, 2, 3];
        if !data.modes.is_empty() {
            rows.push(4);
        }
        if self.network.mode == "bridged" && !data.devices.is_empty() {
            rows.push(5);
        }
        rows
    }
}

impl Tui {
    pub(in crate::tui) fn command_number(
        &mut self,
        index: usize,
        key: Option<KeyCode>,
    ) -> Option<Effect> {
        if self.resource_open() {
            let data = self.session.around().service.as_ref()?.as_ref().ok()?;
            if !self.can_edit_resources(data) {
                return None;
            }
            let editor = self.cmd.resources.as_mut()?;
            if (1..=3).contains(&editor.row) && editor.row != index + 1 {
                let i = editor.row - 1;
                editor.numbers.0[i].blur(data.rules[i], self.words);
            }
            editor.row = index + 1;
        } else {
            self.cmd.fields.focus(index);
        }
        if let Some(key) = key {
            return self.command_key(key);
        }
        Some(Effect::Redraw)
    }

    pub(super) fn can_edit_resources(&self, data: &Allocation) -> bool {
        !data.applying
            && self
                .session
                .commands
                .form
                .as_ref()
                .is_some_and(|f| self.session.commands.can_run(&f.command.path))
    }

    pub(in crate::tui) fn resource_size(&mut self, index: usize) {
        if let Some(Ok(data)) = &self.session.around().service
            && self.can_edit_resources(data)
            && let Some(editor) = &mut self.cmd.resources
        {
            editor.row = 0;
            editor.numbers.choose(index, data.rules, self.words);
        }
    }

    pub(super) fn resource_open(&self) -> bool {
        self.cmd.view == View::Form
            && self
                .session
                .commands
                .form
                .as_ref()
                .is_some_and(|f| service::is_resource(&f.command.path))
    }

    pub(super) fn resource_key(&mut self, key: KeyCode) -> Option<Effect> {
        if key == Esc {
            self.back_from_form();
            return Some(Effect::Redraw);
        }
        if key == F(6) {
            if let Some(p) = &mut self.cmd.film {
                p.activate(film::Control::Play);
            }
            return Some(Effect::Redraw);
        }
        let Some(Ok(a)) = &self.session.around().service else {
            if key == Enter {
                self.session.retry_resources();
            }
            return Some(Effect::Redraw);
        };
        let form = self.session.commands.form.as_ref()?;
        if !self.can_edit_resources(a) {
            return None;
        }
        let editor = self.cmd.resources.as_mut()?;
        let row = editor.row;
        let w = self.words;
        match key {
            Enter | F(8) => {
                let values = editor.numbers.values(a.rules, w);
                if let Some(line) = a.line(form, values, &editor.network, key == F(8)) {
                    let news = self.session.run(line);
                    self.hear(news);
                    self.hear_commands();
                }
            }
            Tab | BackTab => {
                if (1..=3).contains(&row) {
                    editor.numbers.0[row - 1].blur(a.rules[row - 1], w);
                }
                let rows = editor.rows(a);
                let i = rows.iter().position(|v| *v == row).unwrap_or_default();
                editor.row = rows[next(i, rows.len(), key == BackTab)];
            }
            Left | Right | Down | Up if row == 0 => {
                editor.numbers.cycle(matches!(key, Left | Up), a.rules, w)
            }
            Left | Right | Down | Up if row >= 4 => {
                let (list, chosen) = if row == 4 {
                    (&a.modes, &mut editor.network.mode)
                } else {
                    (&a.devices, &mut editor.network.device)
                };
                if list.is_empty() {
                    return None;
                }
                let i = list.iter().position(|v| v == chosen).unwrap_or_default();
                chosen.clone_from(&list[next(i, list.len(), matches!(key, Left | Up))]);
                if editor.network.mode == "bridged" && !a.devices.contains(&editor.network.device) {
                    editor.network.device = a.devices.first().cloned().unwrap_or_default();
                }
            }
            _ if (1..=3).contains(&row) => editor.numbers.0[row - 1].key(key, a.rules[row - 1], w),
            _ => {}
        }
        Some(Effect::Redraw)
    }

    pub(super) fn resource_rows(&mut self, s: &mut Screen<'_>, mut y: usize) {
        let w = self.words;
        let Some(form) = self.session.commands.form.as_ref() else {
            return;
        };
        let path = &form.command.path;
        let Some(result) = &self.session.around().service else {
            return;
        };
        let Ok(data) = result else {
            s.fit(2, y, s.w - 4, w.t("sizes.failed"), s.colors.error());
            s.buttons(2, y + 2, s.w - 2, &[Button::enter(w.t("word.try_again"))]);
            return;
        };
        let busy = !self.can_edit_resources(data);
        let editor = self.cmd.resources.get_or_insert_with(|| Editor {
            numbers: Fields::new(data.values, data.rules, w),
            network: data.network.clone(),
            row: 0,
        });
        let x = if s.w > 82 { 20 } else { 13 };
        for i in editor.rows(data) {
            let label = match i {
                0 => "sandbox.size",
                4 => "option.service resorce:--network.label",
                5 => "option.--interface.label",
                _ => crate::sizes::LABELS[i - 1],
            };
            let focus = editor.row == i;
            s.fit(2, y, x - 3, w.t(label), if focus { BOLD } else { DIM });
            match i {
                0 => {
                    editor.numbers.sizes(s, (x, y), data.rules, w, focus);
                    y += 1;
                }
                4 => {
                    let mut pos = x;
                    for mode in &data.modes {
                        let ink = if *mode == editor.network.mode {
                            REVERSE
                        } else {
                            NORMAL
                        };
                        pos = s.put(pos, y, &format!(" {} ", service::mode(mode, w)), ink) + 1;
                    }
                }
                5 => {
                    s.fit(
                        x,
                        y,
                        s.w - x - 1,
                        &editor.network.device,
                        if focus { REVERSE } else { NORMAL },
                    );
                }
                _ => {
                    s.number_targets(x, y, i - 1);
                    editor.numbers.0[i - 1].show(s, (x, y), data.rules[i - 1], w, focus, None);
                }
            }
            y += 1;
            if i == 3 && data.shared {
                s.fit(2, y, s.w - 4, w.t("sizes.shared"), DIM);
                y += 1;
            }
        }
        let values = editor.numbers.values(data.rules, w);
        let save = data.line(form, values, &editor.network, false);
        let apply = data.line(form, values, &editor.network, true);
        let count = self.session.running_count();
        let message = data.note(w, save.is_some(), count);
        if busy {
            s.put(
                2,
                y,
                w.t(if data.applying {
                    "sizes.applying"
                } else {
                    "edit.saving"
                }),
                DIM,
            );
        } else {
            s.fit(
                2,
                y,
                s.w - 4,
                &message,
                if save.is_some() && count > 0 {
                    s.colors.attention()
                } else {
                    DIM
                },
            );
            if let Some(error) = data
                .error
                .clone()
                .or_else(|| self.session.resource_failure(path))
            {
                y += 1;
                s.fit(2, y, s.w - 4, &error, s.colors.error());
            }
        }
        y += 1;
        let show = self.hints.store().get().command_line;
        y = s.line_toggle(y, w, show, false);
        if show {
            let mut preview = |key: &str, line: &crate::commands::Line| {
                let x = if key.is_empty() { 3 } else { 10 };
                s.put(3, y, key, DIM);
                for text in wrap(&line.shown(), s.w.saturating_sub(x + 3)) {
                    s.put(x, y, &text, NORMAL);
                    y += 1;
                }
            };
            match (&save, &apply) {
                (Some(save), Some(apply)) => {
                    preview("Enter", save);
                    preview("F8", apply);
                }
                (Some(line), None) | (None, Some(line)) => preview("", line),
                (None, None) => preview("", &form.line()),
            }
        }
        let mut actions = vec![Button::new("Tab", w.t("word.move"))];
        if !busy && save.is_some() {
            actions.push(Button::new("Enter", w.t("sizes.save")));
        }
        if !busy && apply.is_some() {
            let key = if save.is_none() && data.pending {
                "containers.restart"
            } else {
                "sizes.apply"
            };
            actions.push(Button::new("F8", w.t(key)).strong());
        }
        actions.push(Button::new("Esc", w.t("word.cancel")));
        s.buttons(2, y.min(s.h.saturating_sub(2)), s.w - 2, &actions);
    }
}
