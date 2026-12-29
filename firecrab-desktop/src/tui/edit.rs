use super::{
    Tui,
    form::{Edit, next},
    screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen},
};
use crate::host::Vm;
use crate::session::edit::{Draft, Field};
use ratatui::crossterm::event::KeyCode;
use unicode_width::UnicodeWidthStr;

pub(super) struct Form {
    draft: Draft,
    name: Edit,
    row: usize,
}

impl Tui {
    pub(super) fn edit_cpu(&mut self) {
        if let Some(form) = &mut self.edit {
            form.row = 1;
        }
    }

    pub(super) fn begin_edit(&mut self) {
        let Some(vm) = self.session.chosen() else {
            return;
        };
        self.edit = Some(Form {
            draft: self.session.draft(vm),
            name: Edit::new(vm.name.clone()),
            row: usize::from(vm.stack_managed()),
        });
        let news = self.session.load_limits();
        self.hear(news);
    }

    pub(super) fn paste_edit(&mut self, text: &str) {
        if let Some(form) = &mut self.edit
            && form.row == 0
            && self
                .session
                .vm(&form.draft.id)
                .is_some_and(|vm| !vm.stack_managed())
        {
            form.name.insert(text.lines().next().unwrap_or_default());
            form.draft.name = form.name.text.trim().into();
        }
    }

    pub(super) fn edit_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(form) = &mut self.edit else {
            return;
        };
        let Some(vm) = self.session.chosen().filter(|vm| vm.id == form.draft.id) else {
            self.edit = None;
            return;
        };
        let locked = vm.stack_managed();
        if locked && !matches!(form.row, 1 | 2) {
            form.row = 1;
        }
        match key {
            Esc => self.edit = None,
            Enter => {
                if self.session.can_save_edit(&form.draft) {
                    let news = self.session.save_edit(form.draft.clone());
                    self.edit = None;
                    self.hear(news);
                } else if form.draft.untouched() {
                    self.edit = None;
                }
            }
            Up | Down | Tab | BackTab if locked => form.row = if form.row == 1 { 2 } else { 1 },
            Up | Down | Tab | BackTab => form.row = next(form.row, 4, matches!(key, Up | BackTab)),
            _ if form.row == 0 => {
                form.name.key(key);
                form.draft.name = form.name.text.trim().into();
            }
            Left | Right => {
                let field = Field::ALL[form.row - 1];
                let choices: Vec<_> = self
                    .session
                    .options(vm, field)
                    .into_iter()
                    .filter(|o| o.reason.is_none())
                    .map(|o| o.value)
                    .collect();
                if let Some(i) = choices.iter().position(|&n| n == form.draft.get(field)) {
                    form.draft
                        .set(field, choices[next(i, choices.len(), key == Left)]);
                }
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
        let Some(form) = &self.edit else {
            return;
        };
        let w = self.words;
        let facts = w.facts(vm);
        let labels = [
            w.t("field.name"),
            facts[0].0,
            facts[1].0,
            facts[2].0,
            facts[3].0,
        ];
        let indent = labels
            .iter()
            .map(|label| label.width() + 2)
            .max()
            .unwrap_or(10)
            .min((s.w - x) / 2);
        let left = x + indent;
        let room = s.w.saturating_sub(left + 1);
        for (i, label) in labels.iter().enumerate() {
            let selected = i == 0 && form.row == 0 || i > 1 && i == form.row + 1;
            s.fit(
                x,
                top + i,
                indent - 1,
                label,
                if selected { BOLD } else { DIM },
            );
        }
        let lock = self.session.stack_reason(vm);
        if lock.is_some() {
            s.fit(left, top, room, &vm.name, NORMAL);
        } else {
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
        }
        s.fit(left, top + 1, room, &facts[0].1, NORMAL);
        for (i, field) in Field::ALL.into_iter().enumerate() {
            let mut pos = left;
            let y = top + i + 2;
            if field == Field::Disk && lock.is_some() {
                s.fit(left, y, room, &facts[3].1, NORMAL);
                continue;
            }
            for option in self.session.options(vm, field) {
                let style = if option.value == form.draft.get(field) {
                    if form.row == i + 1 { REVERSE } else { BOLD }
                } else if option.reason.is_some() {
                    DIM
                } else {
                    NORMAL
                };
                let value = field.short(option.value);
                let width = (room / 5).clamp(3, 6);
                pos = s.fit(pos, y, width, &format!("{value:^width$}"), style);
            }
            if field != Field::Cpu {
                s.put(pos, y, w.t("unit.gb").replace("{count}", "").trim(), DIM);
            }
        }
        if let Some(text) = self.session.edit_problem(&form.draft) {
            s.put(x, top + 5, text, s.colors.attention());
        } else if let Some(reason) = lock {
            s.put(x, top + 5, &reason, DIM);
        }
        let mut keys = vec![Button::new("↑↓", w.t("word.choose"))];
        if self.session.can_save_edit(&form.draft) {
            keys.push(Button::enter(w.t("edit.save")));
        }
        keys.push(Button::new("Esc", w.t("word.cancel")));
        s.buttons(2, buttons, s.w - 1, &keys);
    }
}
