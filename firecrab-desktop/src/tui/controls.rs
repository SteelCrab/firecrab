use super::dialog::Panel;
use super::form::Edit;
use super::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, tail};
use super::sidebar::Link;
use super::{Action, Dialog, Effect, Hit, Tui};
use crate::host::Vm;
use crate::session::{controls::Control, edit::Draft};
use ratatui::crossterm::event::KeyCode;
use ratatui::text::Span;

pub(super) struct Rename {
    pub draft: Draft,
    pub ids: Vec<String>,
    pub original: String,
    field: Edit,
    selected: bool,
    invalid: bool,
}

impl Rename {
    pub fn paste(&mut self, text: &str) {
        if self.selected {
            self.field = Edit::default();
        }
        self.field.insert(text.lines().next().unwrap_or_default());
        self.selected = false;
        self.draft.name = self.field.text.trim().into();
    }
}

impl Tui {
    pub(super) fn open_controls(&mut self, id: &str) {
        let Some(vm) = self.session.vm(id) else {
            return;
        };
        if let Some(entry) = self
            .session
            .sandbox_menu(vm)
            .into_iter()
            .find(|e| e.enabled)
        {
            self.show(Dialog::Controls(id.into(), entry.name));
        }
    }

    pub(super) fn controls_panel(&self, s: &mut Screen<'_>, id: &str, selected: Control) -> usize {
        let Some(vm) = self.session.vm(id) else {
            return 0;
        };
        let mut panel = Panel::new(s, 52);
        let mut row = 0;
        for item in self.session.sandbox_menu(vm) {
            if item.separate {
                panel.space();
                row += 1;
            }
            let active = item.name == selected;
            if active {
                panel.focus = Some(row);
            }
            let ink = if !item.enabled {
                DIM
            } else if active {
                REVERSE
            } else if item.name == Control::Delete {
                s.colors.error()
            } else {
                NORMAL
            };
            panel.row(
                Span::styled(self.words.t(item.key), ink),
                item.enabled.then_some(Hit::Control(item.name)),
            );
            row += 1;
        }
        panel.draw(
            s,
            &self.words.fill("controls.menu", &[("name", &vm.name)]),
            &[Button::new("Esc", self.words.t("word.cancel"))],
            self.scroll,
            1,
            1,
        )
    }

    pub(super) fn control_key(&mut self, key: KeyCode) -> Effect {
        use KeyCode::*;
        let Some(Dialog::Controls(id, selected)) = &mut self.dialog else {
            return Effect::Redraw;
        };
        let Some(vm) = self.session.vm(id) else {
            self.close_dialog();
            return Effect::Redraw;
        };
        let choices: Vec<_> = self
            .session
            .sandbox_menu(vm)
            .into_iter()
            .filter(|e| e.enabled)
            .map(|e| e.name)
            .collect();
        match key {
            Enter => {
                let target = *selected;
                return self.run_control(target);
            }
            Up | Down | Home | End | PageUp | PageDown => {
                let index = choices
                    .iter()
                    .position(|n| n == selected)
                    .unwrap_or_default();
                *selected = choices[super::commands::moved(key, index, choices.len())];
            }
            _ => {}
        }
        Effect::Redraw
    }

    pub(super) fn run_control(&mut self, control: Control) -> Effect {
        let Some(Dialog::Controls(id, _)) = &self.dialog else {
            return Effect::Redraw;
        };
        let Some(vm) = self.session.vm(id).cloned() else {
            self.close_dialog();
            return Effect::Redraw;
        };
        if !self
            .session
            .sandbox_menu(&vm)
            .iter()
            .any(|e| e.enabled && e.name == control)
        {
            return Effect::Redraw;
        }
        self.close_dialog();
        self.bar.focus = None;
        let id = vm.id.clone();
        match control {
            Control::Start => self.act(Action::Start(id)),
            Control::Stop => self.turn_off(&id),
            Control::Log => self.open_console(&id, false),
            Control::Restart => {
                let news = self.session.restart_sandbox(&id);
                self.hear(news);
            }
            Control::Terminal => {
                self.open_link(Link::Sandbox(id));
                return self.sandbox_key(KeyCode::Enter).unwrap_or(Effect::Redraw);
            }
            Control::Rename => {
                let field = Edit::new(vm.name.clone());
                self.show(Dialog::Rename(Box::new(Rename {
                    draft: self.session.draft(&vm),
                    ids: self.session.sandbox_ids(),
                    original: vm.name,
                    field,
                    selected: true,
                    invalid: false,
                })));
            }
            Control::Resources => {
                self.open_link(Link::Sandbox(id));
                self.show_section(crate::nav::Section::Overview);
                self.begin_edit_at(true);
            }
            Control::Icon => self.open_icon(crate::identity::Target::sandbox(&vm)),
            Control::Copy => {
                if let Some(text) = self.session.ssh.command(&id) {
                    return Effect::CopyOutput(text);
                }
            }
            Control::Delete => {
                if let Some(request) = self.session.deletion(&id) {
                    self.show(Dialog::Delete(request));
                }
            }
        }
        Effect::Redraw
    }

    pub(super) fn open_icon(&mut self, target: crate::identity::Target) {
        let selected = self.hints.icons().get(&target);
        let at = target
            .tiles()
            .0
            .iter()
            .position(|a| a == &selected)
            .unwrap_or_default();
        self.show(Dialog::Icon(target, at));
    }

    fn turn_off(&mut self, id: &str) {
        if self.session.stop_question(id).is_some() {
            self.show(Dialog::Stop(id.into()));
        } else {
            self.act(Action::Stop(id.into()));
        }
    }

    pub(super) fn toggle_power(&mut self) -> Option<Effect> {
        let vm = self.session.chosen()?;
        let power = self.session.power(vm);
        if !power.enabled || self.opening.is_some() {
            return None;
        }
        let id = vm.id.clone();
        if power.on {
            self.turn_off(&id);
        } else {
            self.act(Action::Start(id));
        }
        Some(Effect::Redraw)
    }

    pub(super) fn power_switch(&self, s: &mut Screen<'_>, vm: &Vm, x: usize, y: usize) -> usize {
        let power = self.session.power(vm);
        let moving = self.starting_for_terminal(vm) || power.moving;
        let mark = if moving {
            "[◐ ]"
        } else if power.on {
            "[ ●]"
        } else {
            "[● ]"
        };
        let ink = if power.on && !moving {
            s.colors.done()
        } else {
            DIM
        };
        let end = s.put(x, y, mark, ink);
        if power.enabled && !moving {
            s.hit(x, y, end, Hit::Power);
        }
        end
    }

    pub(super) fn rename_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(Dialog::Rename(r)) = &mut self.dialog else {
            return;
        };
        if key == Enter {
            if self.session.edit_problem(&r.draft).is_some() {
                r.invalid = true;
                return;
            }
            let draft = r.draft.clone();
            let valid = r.ids == self.session.sandbox_ids();
            self.close_dialog();
            if valid {
                let news = self.session.rename(&draft);
                self.hear(news);
            }
            return;
        }
        if r.selected && matches!(key, Char(_) | Backspace | Delete) {
            r.field = Edit::default();
        }
        r.selected = false;
        r.field.key(key);
        r.draft.name = r.field.text.trim().into();
    }

    pub(super) fn rename_row(&self, s: &mut Screen<'_>, r: &Rename) {
        let rect = s
            .hits
            .iter()
            .find(|(_, hit)| matches!(hit,Hit::Link(Link::Sandbox(id)) if *id==r.draft.id))
            .map(|(r, _)| *r);
        let x = rect.map_or(2, |r| usize::from(r.x) + 2);
        let y = rect.map_or(2, |r| usize::from(r.y));
        let w = rect
            .map_or(24, |r| usize::from(r.width).saturating_sub(3))
            .max(5)
            .min(s.w.saturating_sub(x));
        s.put(x, y, &" ".repeat(w), REVERSE);
        let (a, b) = r.field.text.split_at(r.field.cursor);
        let start = tail(a, w.saturating_sub(1));
        let end = s.put(x, y, &start, if r.selected { REVERSE } else { BOLD });
        s.fit(end, y, (x + w).saturating_sub(end), b, NORMAL);
        s.cursor = Some((end as u16, y as u16));
        if r.invalid
            && let Some(message) = self.session.edit_problem(&r.draft)
        {
            let y = if y + 1 < s.h { y + 1 } else { y - 1 };
            s.fit(x, y, s.w.saturating_sub(x), message, s.colors.error());
        }
        s.hits.clear();
    }
}
