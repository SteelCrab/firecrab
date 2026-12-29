use super::{
    Tui,
    form::{Edit, next},
    numbers::Fields,
    screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen},
};
use crate::host::Vm;
use crate::session::edit::Draft;
use ratatui::crossterm::event::KeyCode;
use unicode_width::UnicodeWidthStr;

pub(super) struct Form {
    draft: Draft,
    name: Edit,
    pub(super) numbers: Fields,
    pub(super) row: usize,
}

impl Form {
    fn checked(&self, s: &crate::session::Session, vm: &Vm) -> Option<Draft> {
        let [Some(cpu), Some(ram), Some(disk)] = self.numbers.values(s.edit_rules(vm), s.words)
        else {
            return None;
        };
        if s.memory_error(&vm.id).is_some() && ram == self.draft.ram {
            return None;
        }
        let mut d = self.draft.clone();
        d.name = self.name.text.trim().into();
        d.cpu = cpu;
        d.ram = ram;
        d.disk_gb = disk;
        Some(d)
    }
}

impl Tui {
    pub(super) fn begin_edit(&mut self) {
        self.begin_edit_at(false);
    }
    pub(super) fn begin_edit_at(&mut self, cpu: bool) {
        let Some(vm) = self.session.chosen() else {
            return;
        };
        if let Some(form) = self.edit.as_mut().filter(|form| form.draft.id == vm.id) {
            if cpu {
                if form.row >= 2 {
                    let i = form.row - 2;
                    form.numbers.0[i].blur(self.session.edit_rules(vm)[i], self.words);
                }
                form.row = 2;
            }
            return;
        }
        let draft = self.session.draft(vm);
        self.edit = Some(Form {
            numbers: Fields::new(
                [draft.cpu, draft.ram, draft.disk_gb],
                self.session.edit_rules(vm),
                self.words,
            ),
            draft,
            name: Edit::new(vm.name.clone()),
            row: if !cpu && self.session.memory_error(&vm.id).is_some() {
                3
            } else if cpu || vm.stack_managed() {
                2
            } else {
                0
            },
        });
        let news = self.session.load_limits();
        self.hear(news);
    }

    pub(super) fn paste_edit(&mut self, text: &str) {
        if let Some(form) = &mut self.edit
            && let Some(vm) = self.session.vm(&form.draft.id)
        {
            if form.row == 0 && !vm.stack_managed() {
                form.name.insert(text.lines().next().unwrap_or_default());
            } else if form.row >= 2 && !(vm.stack_managed() && form.row == 4) {
                form.numbers.0[form.row - 2].edit.insert(text.trim());
            }
        }
    }

    pub(super) fn edit_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(form) = &mut self.edit else { return };
        let Some(vm) = self.session.chosen().filter(|vm| vm.id == form.draft.id) else {
            self.edit = None;
            return;
        };
        let locked = vm.stack_managed();
        if locked && !matches!(form.row, 1..=3) {
            form.row = 2;
        }
        let rules = self.session.edit_rules(vm);
        match key {
            Esc => self.edit = None,
            Enter => {
                if let Some(draft) = form.checked(&self.session, vm)
                    && self.session.can_save_edit(&draft)
                {
                    let news = self.session.save_edit(draft);
                    self.edit = None;
                    self.hear(news);
                }
            }
            Tab | BackTab | Up | Down if form.row < 2 || matches!(key, Tab | BackTab) => {
                if form.row >= 2 {
                    let i = form.row - 2;
                    form.numbers.0[i].blur(rules[i], self.words);
                }
                let back = matches!(key, BackTab | Up);
                form.row = if locked {
                    1 + next(form.row - 1, 3, back)
                } else {
                    next(form.row, 5, back)
                };
            }
            _ if form.row == 0 => {
                form.name.key(key);
            }
            Left | Right if form.row == 1 => form.numbers.cycle(key == Left, rules, self.words),
            _ if form.row >= 2 => {
                let i = form.row - 2;
                form.numbers.0[i].key(key, rules[i], self.words);
            }
            _ => {}
        }
    }

    pub(super) fn edit_rows(
        &self,
        s: &mut Screen<'_>,
        vm: &Vm,
        x: usize,
        top: usize,
        buttons: usize,
    ) {
        let Some(form) = &self.edit else { return };
        let w = self.words;
        let rules = self.session.edit_rules(vm);
        let labels = [
            "field.name",
            "sandbox.size",
            "field.cpu",
            "field.memory",
            "field.disk",
        ];
        let indent = labels
            .iter()
            .map(|k| w.t(k).width() + 2)
            .max()
            .unwrap_or(10)
            .min((s.w - x) / 3);
        let left = x + indent;
        let room = s.w.saturating_sub(left + 1);
        for (i, k) in labels.iter().enumerate() {
            s.fit(
                x,
                top + i + usize::from(i > 1),
                indent - 1,
                w.t(k),
                if form.row == i { BOLD } else { DIM },
            );
        }
        let lock = self.session.stack_reason(vm);
        let before = &form.name.text[..form.name.cursor];
        let skip = before.width().saturating_add(1).saturating_sub(room);
        let start = before
            .char_indices()
            .find(|(i, _)| before[..*i].width() >= skip)
            .map_or(before.len(), |(i, _)| i);
        s.fit(
            left,
            top,
            room,
            &form.name.text[start..],
            if form.row == 0 { REVERSE } else { NORMAL },
        );
        if form.row == 0 {
            s.cursor = Some(((left + before[start..].width()) as u16, top as u16));
        }
        form.numbers
            .sizes(s, (left, top + 1), rules, w, form.row == 1);
        for (i, rule) in rules.into_iter().enumerate() {
            if i == 2 && lock.is_some() {
                s.put(left, top + 5, &w.gb(vm.disk_gb), NORMAL);
                continue;
            }
            let error = self
                .session
                .memory_error(&vm.id)
                .filter(|_| i == 1 && form.numbers.0[i].value(rule, w) == Some(form.draft.ram));
            s.number_targets(left, top + 3 + i, i);
            form.numbers.0[i].show(s, (left, top + 3 + i), rule, w, form.row == 2 + i, error);
        }
        let draft = form.checked(&self.session, vm);
        let can = draft
            .as_ref()
            .is_some_and(|d| self.session.can_save_edit(d));
        if let Some(problem) = self
            .session
            .edit_name_problem(&form.draft, form.name.text.trim())
        {
            s.put(x, top + 6, problem, s.colors.attention());
        } else if let Some(note) = lock
            .as_deref()
            .or_else(|| (can && !vm.state.can_start()).then(|| w.t("edit.pending")))
        {
            s.put(x, top + 6, note, DIM);
        }
        let mut keys = vec![Button::new("Tab", w.t("word.move"))];
        if can {
            keys.push(Button::enter(w.t("edit.save")));
        }
        keys.push(Button::new("Esc", w.t("word.cancel")));
        s.buttons(2, buttons.max(top + 7), s.w - 1, &keys);
    }
}
