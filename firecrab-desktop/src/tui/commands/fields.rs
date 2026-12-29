use ratatui::crossterm::event::KeyCode::{self, *};

use crate::commands::{Choice, Field, Form, Run, Value};
use crate::sizes::Rule;
use crate::tui::form::{Edit, next};
use crate::tui::numbers::Number;
use crate::words::Words;

use super::{Dialog, Effect, Popup, Tui, View, moved};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Row {
    Value(usize, usize),
    More,
    Line,
}

#[derive(Default)]
pub(super) struct Fields {
    pub at: usize,
    numbers: std::collections::HashMap<String, Number>,
    pub expanded: bool,
    pub ready: bool,
    pub attempted: bool,
    pub preview: usize,
    cursor: Option<usize>,
    paths: Vec<String>,
    pub complete: bool,
    pub images: Vec<crate::images::Suggestion>,
    pub selected: usize,
}

pub(super) fn editable(field: &Field) -> bool {
    !field.loading
        && !field.kind.flag()
        && (field.kind == Value::VmOrText
            || field.error.is_some()
            || (field.kind.list().is_none() && field.choices.is_empty()))
}

pub(super) fn choices<'a>(field: &'a Field, query: &str) -> Vec<&'a Choice> {
    let query = query.to_lowercase();
    field
        .choices
        .iter()
        .filter(|choice| {
            query.is_empty()
                || choice.shown().to_lowercase().contains(&query)
                || choice.value.to_lowercase().contains(&query)
        })
        .collect()
}

impl Fields {
    pub(super) fn number(&mut self, field: &Field, rule: Rule, w: Words) -> &mut Number {
        let number = self
            .numbers
            .entry(field.name.clone())
            .or_insert_with(|| Number::from_argument(&field.value, rule, w));
        if crate::sizes::argument(&number.edit.text, number.value(rule, w)) != field.value {
            *number = Number::from_argument(&field.value, rule, w);
        }
        number
    }

    pub fn rows(&self, form: &Form) -> Vec<Row> {
        let mut rows = Vec::new();
        let asked = crate::plans::asked(form);
        let mut indices: Vec<_> = asked
            .iter()
            .filter_map(|a| form.fields().iter().position(|f| f.name == a.field.name))
            .collect();
        let shown = indices.len();
        if shown < form.fields().len() && self.expanded {
            for i in 0..form.fields().len() {
                if !indices.contains(&i) {
                    indices.push(i);
                }
            }
        }
        for (i, index) in indices.into_iter().enumerate() {
            if i == shown {
                rows.push(Row::More);
            }
            let field = &form.fields()[index];
            rows.push(Row::Value(index, 0));
            if field.kind == Value::List {
                rows.extend(
                    field
                        .value
                        .match_indices('\n')
                        .enumerate()
                        .map(|(line, _)| Row::Value(index, line + 1)),
                );
            }
        }
        if !self.expanded && shown < form.fields().len() {
            rows.push(Row::More);
        }
        rows.push(Row::Line);
        rows
    }

    pub(super) fn selected(&self, form: &Form) -> Row {
        self.rows(form).get(self.at).copied().unwrap_or(Row::Line)
    }

    pub fn field<'a>(&self, form: &'a Form) -> Option<&'a Field> {
        let Row::Value(i, _) = self.selected(form) else {
            return None;
        };
        form.fields().get(i)
    }

    pub fn edit(&self, text: &str) -> Edit {
        let mut edit = Edit::new(text.to_owned());
        if let Some(at) = self.cursor.filter(|&i| text.is_char_boundary(i)) {
            edit.cursor = at;
        }
        edit
    }

    pub(super) fn focus(&mut self, at: usize) {
        self.images.clear();
        self.at = at;
        self.preview = 0;
        self.cursor = None;
        self.paths.clear();
        self.complete = false;
    }

    pub fn first_problem(&mut self, form: &Form, hidden_only: bool) {
        if hidden_only && (self.expanded || self.ready || crate::plans::none(form).is_some()) {
            return;
        }
        let rows = self.rows(form);
        if let Some((index, _)) = form.fields().iter().enumerate().find(|(i, field)| {
            field.problem.is_some()
                && !field.loading
                && (!hidden_only || !rows.contains(&Row::Value(*i, 0)))
        }) {
            let row = Row::Value(index, 0);
            self.expanded |= !rows.contains(&row);
            if let Some(at) = self.rows(form).iter().position(|r| *r == row) {
                self.focus(at);
            }
        }
    }
}

fn cycle(field: &Field, back: bool) -> String {
    if field.kind.flag() {
        return if field.value.is_empty() {
            "true".into()
        } else {
            String::new()
        };
    }
    let count = field.choices.len();
    let at = field
        .choices
        .iter()
        .position(|c| c.value == field.value)
        .unwrap_or(count);
    let to = next(at, count + usize::from(!field.required), back);
    let to = if field.required && at == count && !back {
        0
    } else {
        to
    };
    field
        .choices
        .get(to)
        .map(|choice| choice.value.clone())
        .unwrap_or_default()
}

impl Tui {
    pub(super) fn editing_value(&self) -> bool {
        self.session
            .commands
            .form
            .as_ref()
            .and_then(|form| self.cmd.fields.field(form))
            .is_some_and(editable)
            && !self.cmd.run(&self.session).is_some_and(Run::running)
    }

    pub(super) fn typing_path(&self) -> bool {
        if !self.in_form() || !self.editing_value() {
            return false;
        }
        // Paths, URLs, image references and shell arguments can include slashes.
        self.session
            .commands
            .form
            .as_ref()
            .and_then(|form| self.cmd.fields.field(form))
            .is_some_and(|field| field.kind != Value::Number && field.name != "--name")
    }

    pub(super) fn focus_field(&mut self, at: usize) -> Option<Effect> {
        self.cmd.fields.focus(at);
        let form = self.session.commands.form.as_ref()?;
        if self.cmd.fields.selected(form) == Row::More {
            self.cmd.fields.expanded = !self.cmd.fields.expanded;
            self.cmd.fields.first_problem(form, true);
        }
        Some(Effect::Redraw)
    }

    pub(in crate::tui) fn command_inside(&mut self, text: &str, paths: Vec<String>) {
        let Some(form) = self.session.commands.form.as_ref() else {
            return;
        };
        if let Some(field) = self.cmd.fields.field(form)
            && field.kind == Value::Folder
            && field.value == text
        {
            self.cmd.fields.paths = paths;
            if self.cmd.fields.complete {
                self.complete_path();
            }
        }
    }

    fn complete_path(&mut self) {
        self.cmd.fields.complete = false;
        if let Some(path) = self.cmd.fields.paths.first().cloned() {
            self.set_value(path);
            self.cmd.fields.cursor = None;
            self.cmd.fields.paths.clear();
        }
    }

    fn set_value(&mut self, value: String) {
        let Some(form) = self.session.commands.form.as_ref() else {
            return;
        };
        if let Some(field) = self.cmd.fields.field(form) {
            self.cmd.auto = false;
            let name = field.name.clone();
            self.cmd.touched.insert(name.clone());
            self.session.set_field(&name, value);
            self.pause_film();
            self.fill_form();
        }
    }

    pub(super) fn pick_key(&mut self, search: &mut Edit, at: &mut usize, key: KeyCode) -> bool {
        if search.key(key) {
            *at = 0;
            return false;
        }
        let Some(field) = self
            .session
            .commands
            .form
            .as_ref()
            .and_then(|f| self.cmd.fields.field(f))
        else {
            return true;
        };
        let found = choices(field, &search.text);
        *at = moved(key, *at, found.len());
        if key == Enter
            && let Some(choice) = found.get(*at)
        {
            self.set_value(choice.value.clone());
            self.cmd.fields.cursor = None;
            return true;
        }
        false
    }

    pub(super) fn select_option(&mut self, row: usize, i: usize) -> Option<Effect> {
        use crate::plans::Control;
        if self.cmd.run(&self.session).is_some_and(Run::running) {
            return None;
        }
        let form = self.session.commands.form.as_ref()?;
        let Row::Value(index, _) = *self.cmd.fields.rows(form).get(row)? else {
            return None;
        };
        let field = form.fields().get(index)?;
        let ask = crate::plans::asked(form)
            .into_iter()
            .find(|a| a.field.name == field.name)?;
        let value = match ask.control {
            Control::Cards => &field.choices.get(i)?.value,
            Control::Chips => ask.of.get(i)?,
            _ => return None,
        };
        self.cmd.fields.focus(row);
        self.set_value(value.clone());
        Some(Effect::Redraw)
    }

    pub(super) fn select_image(&mut self, index: usize) {
        if let Some(image) = self.cmd.fields.images.get(index) {
            self.set_value(image.value.clone());
            self.cmd.fields.images.clear();
            self.cmd.fields.cursor = None;
        }
    }

    fn suggest_image(&mut self, text: &str) {
        use crate::images::{Place, suggest};
        let installed = self
            .session
            .around()
            .tables
            .get("image list")
            .into_iter()
            .flat_map(|table| table.items.iter().map(|i| i.choice.name.clone()))
            .collect::<Vec<_>>();
        let mut found = suggest(text, Place::Sandbox, &installed, &[self.words.lang.tag()]);
        found.truncate(8);
        if found.iter().any(|r| r.value == text) {
            found.clear();
        }
        self.cmd.fields.images = found;
        self.cmd.fields.selected = 0;
    }

    pub(super) fn form_key(&mut self, key: KeyCode) -> Option<Effect> {
        if self.film_focus() {
            self.cmd.film.as_mut()?.focus = false;
            let form = self.session.commands.form.as_ref()?;
            let at = if key == BackTab {
                self.cmd.fields.rows(form).len() - 1
            } else {
                0
            };
            self.cmd.fields.focus(at);
            return Some(Effect::Redraw);
        }
        let fields = &mut self.cmd.fields;
        if !fields.images.is_empty() {
            match key {
                Up | Down => {
                    fields.selected = moved(key, fields.selected, fields.images.len());
                    return Some(Effect::Redraw);
                }
                Enter => {
                    let at = fields.selected;
                    self.select_image(at);
                    return Some(Effect::Redraw);
                }
                Esc => {
                    fields.images.clear();
                    return Some(Effect::Redraw);
                }
                _ => {}
            }
        }
        if key == Esc {
            self.back_from_form();
            return Some(Effect::Redraw);
        }
        if self.cmd.run(&self.session).is_some_and(Run::running) {
            return match key {
                Char('x' | 'c') | Enter => self.output_key(key),
                _ => None,
            };
        }
        let form = self.session.commands.form.as_ref()?;
        let fields = &mut self.cmd.fields;
        let row = fields.selected(form);
        if row == Row::Line && matches!(key, Home | End | PageUp | PageDown) {
            fields.preview = moved(key, fields.preview, usize::MAX);
            return Some(Effect::Redraw);
        }
        if let Some(field) = fields.field(form)
            && let Some(rule) = field.size_rule(&form.command.path)
        {
            if matches!(key, Tab | BackTab | PageUp | PageDown) {
                if let Some(number) = fields.numbers.get_mut(&field.name) {
                    number.blur(rule, self.words);
                }
            } else if key != Enter {
                return self.edit_line(0, key, None);
            }
        }
        let folder = fields
            .field(form)
            .is_some_and(|field| field.kind == Value::Folder);
        if matches!(key, Down | Up | BackTab | PageUp | PageDown) || (key == Tab && !folder) {
            let len = fields.rows(form).len();
            if (key == BackTab && fields.at == 0 || key == Tab && fields.at + 1 >= len)
                && let Some(f) = &mut self.cmd.film
            {
                f.focus = true;
                return Some(Effect::Redraw);
            }
            let at = match key {
                PageUp | PageDown => moved(key, fields.at, len),
                _ => next(fields.at, len, matches!(key, BackTab | Up)),
            };
            fields.focus(at);
        } else if row == Row::More && matches!(key, Enter | Left | Right | Char(' ')) {
            fields.expanded = match key {
                Left => false,
                Right => true,
                _ => !fields.expanded,
            };
            fields.first_problem(form, true);
        } else if let Row::Value(i, line) = row {
            let field = &form.fields()[i];
            if let Some(ask) = crate::plans::asked(form)
                .into_iter()
                .find(|a| a.field.name == field.name)
                && matches!(key, Left | Right)
            {
                if ask.control == crate::plans::Control::Chips && !ask.of.is_empty() {
                    let at = ask
                        .of
                        .iter()
                        .position(|v| v == &field.value)
                        .unwrap_or(ask.of.len());
                    let n = next(at, ask.of.len() + usize::from(ask.other()), key == Left);
                    self.set_value(ask.of.get(n).cloned().unwrap_or_default());
                    return Some(Effect::Redraw);
                }
                if ask.control == crate::plans::Control::When
                    && let Some(mut when) = crate::plans::When::read(form)
                {
                    use crate::plans::Days;
                    let days = [Days::Daily, Days::Weekdays, Days::Weekend];
                    let at = days
                        .iter()
                        .position(|d| *d == when.days)
                        .unwrap_or_default();
                    when.days = days[next(at, days.len(), key == Left)].clone();
                    if let Some(cron) = when.cron() {
                        self.set_value(cron);
                    }
                    return Some(Effect::Redraw);
                }
            }
            if key == Enter && field.kind != Value::List {
                if field.choices.len() > 8 {
                    let at = field
                        .choices
                        .iter()
                        .position(|c| c.value == field.value)
                        .unwrap_or_default();
                    self.show(Dialog::Command(Popup::Pick(Edit::default(), at)));
                } else {
                    return self.submit();
                }
            } else if folder && key == Tab {
                if fields.paths.is_empty() {
                    fields.complete = true;
                    return Some(Effect::Inside(field.value.clone()));
                }
                self.complete_path();
            } else if matches!(key, Left | Right | Char(' '))
                && !field.loading
                && (field.kind.flag() || (!field.choices.is_empty() && key != Char(' ')))
            {
                let value = cycle(field, key == Left);
                fields.cursor = None;
                self.set_value(value);
            } else if editable(field) {
                return self.edit_line(line, key, None);
            }
        } else if key == Enter {
            return self.submit();
        }
        Some(Effect::Redraw)
    }

    pub(in crate::tui) fn paste_command(&mut self, text: &str) -> Option<Effect> {
        if self.resource_open() && self.command_editing() {
            let editor = self.cmd.resources.as_mut()?;
            editor.numbers.0[editor.row - 1].edit.insert(text);
            return Some(Effect::Redraw);
        }
        let list = self.in_form()
            && self.dialog.is_none()
            && self
                .session
                .commands
                .form
                .as_ref()
                .and_then(|form| self.cmd.fields.field(form))
                .is_some_and(|field| field.kind == Value::List);
        let text: String = text
            .chars()
            .filter(|c| !c.is_control() || (list && *c == '\n'))
            .collect();
        if let Some(Dialog::Command(Popup::Pick(search, at))) = &mut self.dialog {
            search.insert(&text);
            *at = 0;
        } else if self.cmd.view == View::Find {
            self.cmd.search.insert(&text);
            self.cmd.found = 0;
        } else {
            let form = self.session.commands.form.as_ref()?;
            if let Row::Value(_, line) = self.cmd.fields.selected(form) {
                return self.edit_line(line, Null, Some(&text));
            }
        }
        Some(Effect::Redraw)
    }

    fn edit_line(&mut self, line: usize, key: KeyCode, paste: Option<&str>) -> Option<Effect> {
        let fields = &mut self.cmd.fields;
        let form = self.session.commands.form.as_ref()?;
        let field = fields.field(form)?;
        if let Some(rule) = field.size_rule(&form.command.path) {
            let number = fields.number(field, rule, self.words);
            if let Some(text) = paste {
                number.edit.insert(text);
            } else {
                number.key(key, rule, self.words);
            }
            let value = crate::sizes::argument(&number.edit.text, number.value(rule, self.words));
            if value != field.value {
                self.set_value(value);
            }
            return Some(Effect::Redraw);
        }
        let search = crate::plans::asked(form)
            .iter()
            .any(|a| a.control == crate::plans::Control::Search && a.field.name == field.name);
        let folder = field.kind == Value::Folder;
        let mut lines: Vec<_> = field.value.split('\n').collect();
        let mut edit = fields.edit(lines.get(line)?);
        let mut at = fields.at;
        if field.kind == Value::List && key == Enter {
            lines.insert(line + 1, "");
            at += 1;
        } else if key == Backspace && lines.len() > 1 && edit.text.is_empty() {
            lines.remove(line);
            at = at.saturating_sub(usize::from(line != 0));
        } else {
            let changed = if let Some(text) = paste {
                edit.insert(text);
                at += text.matches('\n').count();
                true
            } else {
                edit.key(key)
            };
            fields.cursor = Some(edit.cursor);
            if !changed {
                return Some(Effect::Redraw);
            }
            lines[line] = &edit.text;
        }
        let value = lines.join("\n");
        if folder {
            fields.paths.clear();
            fields.complete = false;
        }
        self.set_value(value.clone());
        if search {
            self.suggest_image(&value);
        }
        if at != self.cmd.fields.at {
            self.cmd.fields.focus(at);
        }
        Some(if folder {
            Effect::Inside(value)
        } else {
            Effect::Redraw
        })
    }
}
