use super::*;
use crate::tui::form::{Edit, PathField};
use crate::words::Words;
use zeroize::Zeroize;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    File,
    Name,
    Public,
    Type,
    Pass,
    Repeat,
}

pub(super) struct Editor {
    pub change: Change,
    pub path: PathField,
    name: Edit,
    line: Edit,
    pub pass: Edit,
    pub repeat: Edit,
    pending: bool,
    replacing: bool,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.pass.text.zeroize();
        self.repeat.text.zeroize();
    }
}

impl Editor {
    pub fn new(change: Change) -> Self {
        Self {
            path: PathField::new(String::new()),
            name: Edit::new(change.name.clone()),
            change,
            line: Edit::default(),
            pass: Edit::default(),
            repeat: Edit::default(),
            pending: false,
            replacing: false,
        }
    }
    pub fn matches(&self) -> bool {
        self.pass.text.is_empty() || self.pass.text == self.repeat.text
    }
    fn edit(&mut self, field: Field) -> Option<&mut Edit> {
        Some(match field {
            Field::Name => &mut self.name,
            Field::File => &mut self.path.edit,
            Field::Public => &mut self.line,
            Field::Pass => &mut self.pass,
            Field::Repeat => &mut self.repeat,
            Field::Type => return None,
        })
    }
    pub fn fields(&self, rows: &mut Rows, w: Words) {
        let mode = self.change.mode;
        if mode.file() {
            rows.choice(
                format!("{}   {}", w.t("scene.ctl.file"), self.path.edit.text),
                Choice::Field(Field::File),
            );
            for (i, path) in self
                .path
                .paths
                .iter()
                .enumerate()
                .skip(self.path.chosen.saturating_sub(3))
                .take(4)
            {
                rows.label(
                    &format!("    {path}"),
                    if i == self.path.chosen { BOLD } else { DIM },
                );
            }
        }
        rows.choice(
            format!("{}   {}", w.t("field.name"), self.name.text),
            Choice::Field(Field::Name),
        );
        if mode == Op::Paste {
            rows.choice(
                format!("{}   {}", w.t("ssh.public"), self.line.text),
                Choice::Field(Field::Public),
            );
            rows.label(w.t("ssh.agent"), DIM)
        }
        if mode.creates() {
            rows.choice(
                format!(
                    "{}   {}",
                    w.t("ssh.type"),
                    if self.change.rsa {
                        "RSA 4096"
                    } else {
                        "Ed25519"
                    }
                ),
                Choice::Field(Field::Type),
            );
            for (field, title, value) in [
                (Field::Pass, "ssh.pass", &self.pass),
                (Field::Repeat, "ssh.repeat", &self.repeat),
            ] {
                if field == Field::Repeat && self.pass.text.is_empty() {
                    continue;
                }
                rows.choice(
                    format!(
                        "{}   {}",
                        w.t(title),
                        "•".repeat(value.text.chars().count().min(32))
                    ),
                    Choice::Field(field),
                );
            }
            if self.pass.text.len() > 1023 {
                rows.label(w.t("ssh.pass_limit"), DIM)
            } else if !self.matches() {
                rows.label(w.t("ssh.mismatch"), DIM)
            }
            if mode == Op::Create {
                rows.label(
                    &format!(
                        "~/.ssh/{}",
                        crate::session::ssh::new_key_file(&self.name.text)
                    ),
                    DIM,
                )
            }
        }
    }
    pub fn rows(&self, tui: &Tui, rows: &mut Rows) {
        let w = tui.words;
        let state = &tui.session.ssh;
        let data = &state.data;
        let mode = self.change.mode;
        let name = data
            .sandboxes
            .iter()
            .find(|v| v.id == self.change.target)
            .map_or("", |v| v.name.as_str());
        let copy = mode == Op::Connect && !self.replacing;
        let mut valid = true;
        let submit = if copy || self.replacing {
            rows.label(
                &w.fill(
                    if copy {
                        "ssh.copy_title"
                    } else {
                        "ssh.replace_title"
                    },
                    &[("name", name)],
                ),
                BOLD,
            );
            if copy {
                rows.label(w.t("ssh.copy_warning"), NORMAL);
                if data.inspected == Some(true) {
                    rows.label(w.t("ssh.each_time"), DIM)
                }
                "word.copy"
            } else {
                "word.change"
            }
        } else {
            rows.label(&format!("{}   {name}", w.t(mode.title())), BOLD);
            if mode == Op::Scope {
                let mark = |on| if on { "[x]" } else { "[ ]" };
                rows.choice(
                    format!("{} {}", mark(self.change.all), w.t("ssh.future")),
                    Choice::Toggle(String::new()),
                );
                for vm in &data.sandboxes {
                    rows.sandboxes.insert(rows.lines.len(), vm.id.clone());
                    rows.choice(
                        format!(
                            "{} {}",
                            mark(self.change.sandboxes.contains(&vm.id)),
                            vm.name
                        ),
                        Choice::Toggle(vm.id.clone()),
                    );
                }
                valid = self.change.all || !self.change.sandboxes.is_empty();
            } else {
                self.fields(rows, w);
                valid = self.matches()
                    && self.pass.text.len() <= 1023
                    && (mode == Op::Import || !self.name.text.trim().is_empty())
                    && (mode != Op::Paste || !self.line.text.trim().is_empty());
            }
            mode.save()
        };
        if let Some(issue) = state.issue(self.change.id()) {
            rows.label(w.t(issue), BOLD)
        }
        if self.pending {
            rows.label(w.t("word.loading"), DIM)
        } else if valid {
            rows.choice(w.t(submit), Choice::Save)
        } else {
            rows.label(w.t(submit), DIM)
        }
        rows.choice(w.t("word.cancel"), Choice::Back);
    }
}

impl Tui {
    pub(in crate::tui) fn ssh_typing(&self) -> bool {
        self.ssh_page()
            && self.ssh.edit.is_some()
            && self.dialog.is_none()
            && self.bar.focus.is_none()
    }
    pub(in crate::tui) fn ssh_paths(&mut self, text: &str, paths: Vec<String>) {
        if let Some(editor) = &mut self.ssh.edit
            && editor.path.edit.text == text
        {
            editor.path.paths = paths;
            editor.path.chosen = 0;
        }
    }
    pub(super) fn ssh_finished(&mut self) {
        if let Some(edit) = &mut self.ssh.edit
            && edit.pending
            && self.session.ssh.busy.is_none()
        {
            edit.pending = false;
            if self.session.ssh.error.is_some() {
                return;
            }
            if let Some(name) = &self.session.ssh.data.suggested {
                edit.name = Edit::new(name.clone());
                self.ssh.selected = 1;
            } else if edit.change.mode == Op::Inspect {
                edit.change.mode = Op::Connect;
                self.ssh.selected = 0;
            } else {
                self.ssh.edit = None;
                self.ssh.selected = self.ssh.previous;
                if let Some(id) = &self.session.ssh.data.id
                    && let Some(key) = self.session.ssh.data.keys.iter().find(|k| k.id == *id)
                    && let Some(index) =
                        self.ssh_rows(80).choices.iter().position(
                            |c| matches!(c,Choice::Request(Act::On(path) | Act::Off(path)) if path==&key.path),
                        )
                {
                    self.ssh.selected = index;
                }
            }
        }
    }

    pub(in crate::tui) fn ssh_paste(&mut self, text: &str) -> Option<Effect> {
        let rows = self.ssh_rows(80);
        let Choice::Field(field) = rows.choices.get(self.ssh.selected)? else {
            return None;
        };
        let edit = self.ssh.edit.as_mut()?;
        if text.trim_end().contains(['\r', '\n']) || text.contains("PRIVATE KEY") {
            return None;
        }
        edit.edit(*field)?
            .insert(text.trim_end_matches(['\r', '\n']));
        Some(if *field == Field::File {
            Effect::Inside(edit.path.edit.text.clone())
        } else {
            Effect::Redraw
        })
    }

    pub(super) fn ssh_edit_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        self.ssh_finished();
        let rows = self.ssh_rows(80);
        let selected = self.ssh.selected;
        let edit = self.ssh.edit.as_mut()?;
        if key == Esc {
            return self.ssh_edit_click(Choice::Back);
        }
        if edit.pending {
            return Some(Effect::Redraw);
        }
        if let Some(Choice::Field(field)) = rows.choices.get(selected) {
            if *field == Field::File && key != Enter && key != BackTab {
                if edit.path.key(key) {
                    edit.path.paths.clear();
                    return Some(Effect::Inside(edit.path.edit.text.clone()));
                }
                if !edit.path.paths.is_empty() && matches!(key, Down | Up) {
                    return Some(Effect::Redraw);
                }
            } else if let Some(input) = edit.edit(*field)
                && !matches!(key, Enter | Tab | BackTab | Up | Down)
            {
                input.key(key);
                self.session.ssh.error = None;
                return Some(Effect::Redraw);
            }
        }
        match key {
            Enter if matches!(rows.choices.get(selected), Some(Choice::Field(f)) if *f != Field::Type) =>
            {
                if edit.change.mode == Op::Import && selected == 0 && edit.name.text.is_empty() {
                    let mut preview = Change::new(Op::Suggest, "");
                    preview.file = edit.path.edit.text.clone();
                    edit.pending = self.session.ssh_act(preview.action());
                }
                if matches!(edit.change.mode, Op::Label | Op::Rename) {
                    return self.ssh_edit_click(Choice::Save);
                }
                self.ssh.selected = (selected + 1).min(rows.choices.len().saturating_sub(1));
            }
            Enter | Char(' ') => return self.ssh_click(selected),
            Down | Tab => {
                self.ssh.selected = (selected + 1).min(rows.choices.len().saturating_sub(1))
            }
            Up | BackTab => self.ssh.selected = selected.saturating_sub(1),
            _ => {}
        }
        Some(Effect::Redraw)
    }

    pub(super) fn ssh_edit_click(&mut self, choice: Choice) -> Option<Effect> {
        let edit = self.ssh.edit.as_mut()?;
        match choice {
            Choice::Back => {
                self.ssh.edit = None;
                self.ssh.selected = self.ssh.previous;
                self.session.ssh.error = None;
            }
            Choice::Field(Field::Type) => edit.change.rsa = !edit.change.rsa,
            Choice::Field(_) => {}
            Choice::Toggle(id) => {
                if id.is_empty() {
                    edit.change.all = !edit.change.all;
                    if edit.change.all {
                        edit.change.sandboxes.clear();
                    }
                } else {
                    edit.change.all = false;
                    if edit.change.sandboxes.contains(&id) {
                        edit.change.sandboxes.retain(|v| v != &id);
                    } else {
                        edit.change.sandboxes.push(id);
                    }
                }
            }
            Choice::Save => {
                let change = &mut edit.change;
                change.name = edit.name.text.clone();
                if change.mode.file() {
                    change.file = edit.path.edit.text.clone();
                }
                if change.mode == Op::Paste {
                    change.public = edit.line.text.clone();
                }
                if change.mode == Op::Connect {
                    change.confirmed = true;
                }
                if matches!(change.mode, Op::Connect | Op::Generate)
                    && self.session.ssh.github(&change.target).is_some()
                {
                    if !edit.replacing {
                        edit.replacing = true;
                        self.ssh.selected = 0;
                        return Some(Effect::Redraw);
                    }
                    change.replace = true;
                }
                let mut request = change.clone();
                if request.mode.creates() {
                    request.passphrase = edit.pass.text.clone();
                }
                edit.pending = self.session.ssh_act(request.action());
            }
            _ => return None,
        }
        Some(Effect::Redraw)
    }
}
