//! A keyboard row for every action, including each sandbox's copy command.
use super::pictures::Picture;
use super::screen::{BOLD, Columns, DIM, NORMAL, REVERSE, Screen, wrap};
use super::{Effect, Hit, Tui};
use crate::session::ssh::{Act, Change, Op};
mod editor;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;

#[derive(Default)]
pub(super) struct Page {
    selected: usize,
    edit: Option<editor::Editor>,
    deleting: Option<String>,
    usage: bool,
    help: bool,
    previous: usize,
}

#[derive(Clone)]
enum Choice {
    Request(Act),
    Start(Change),
    Field(editor::Field),
    Toggle(String),
    Save,
    Back,
    Copy(String),
    Add(String),
    Delete(String),
    Cancel,
    Settings,
}

#[derive(Default)]
struct Rows {
    lines: Vec<(String, Style, Option<usize>)>,
    sandboxes: std::collections::HashMap<usize, String>,
    choices: Vec<Choice>,
}

impl Rows {
    fn label(&mut self, text: &str, style: Style) {
        self.lines.push((text.into(), style, None));
    }

    fn choice(&mut self, text: impl Into<String>, choice: Choice) {
        self.lines
            .push((text.into(), NORMAL, Some(self.choices.len())));
        self.choices.push(choice);
    }
}

impl Tui {
    pub(super) fn ssh_page(&self) -> bool {
        matches!(self.nav.page(), crate::nav::Page::Manage(key) if key == "ssh") && !self.cmd.active
    }

    pub(super) fn open_ssh(&mut self) {
        self.cmd.active = false;
        self.ssh = Page::default();
        self.nav.manage("ssh");
        self.session.ssh_act(Act::List);
    }

    fn ssh_rows(&self, width: usize) -> Rows {
        let w = self.words;
        let state = &self.session.ssh;
        let mut rows = Rows::default();
        if let Some(edit) = &self.ssh.edit {
            edit.rows(self, &mut rows);
            return rows;
        }
        if let Some(id) = &self.ssh.deleting
            && let Some(vm) = state
                .data
                .sandboxes
                .iter()
                .find(|v| &v.id == id && v.github.is_some())
        {
            rows.label(&w.fill("ssh.confirm", &[("name", &vm.name)]), BOLD);
            rows.choice(w.t("ssh.remove"), Choice::Request(Act::Remove(id.clone())));
            rows.choice(w.t("word.cancel"), Choice::Cancel);
            rows.choice(w.t("ssh.settings"), Choice::Settings);
            return rows;
        }
        let grid = Columns::dialog(width.saturating_sub(9), 15);
        if self.ssh.help {
            for key in [
                "ssh.private",
                "ssh.vscode",
                "ssh.push",
                "ssh.git",
                "ssh.warning",
            ] {
                rows.label(w.t(key), DIM);
            }
        }
        if let Some(issue) = state.issue("list") {
            rows.choice(w.t(issue), Choice::Request(Act::List));
        }
        if state.data.keys.is_empty() {
            rows.label(
                w.t(if state.busy.is_some() {
                    "word.loading"
                } else {
                    "ssh.empty"
                }),
                DIM,
            );
        }
        let modern = state.data.version >= 2;
        rows.label(w.t("ssh.into"), BOLD);
        rows.label(&state.data.intro(w), DIM);
        for key in &state.data.keys {
            let mark = if key.on { "[x]" } else { "[ ]" };
            let kind = if key.problem.is_some() {
                w.t("cell.failed")
            } else {
                &key.kind
            };
            let file = if modern && key.file.is_empty() {
                w.t("ssh.pasted")
            } else {
                &key.file
            };
            let label = if key.name == file || file.is_empty() {
                key.name.clone()
            } else {
                format!("{} · {}", key.name, file)
            };
            let line = grid.line(
                &label,
                kind,
                &format!("{} {mark}", key.scope(&state.data, w)),
            );
            if key.usable() {
                rows.choice(line, Choice::Request(key.switch()));
            } else {
                rows.label(&line, DIM);
            }
            if modern {
                let mut name = Change::new(Op::Rename, &key.path);
                name.name = key.name.clone();
                rows.choice(w.t("ssh.rename"), Choice::Start(name));
                if let Some(line) = &key.public {
                    rows.choice(w.t("ssh.copy_public"), Choice::Copy(line.clone()));
                }
                let mut scope = Change::new(Op::Scope, &key.path);
                scope.all = key.sandboxes.is_none();
                scope.sandboxes = key.sandboxes.clone().unwrap_or_default();
                rows.choice(w.t("ssh.scope"), Choice::Start(scope));
                rows.choice(
                    w.t("ssh.forget"),
                    Choice::Request(Change::new(Op::Forget, &key.path).action()),
                );
            }
            if let Some(issue) = state.issue(&key.path) {
                rows.label(w.t(issue), BOLD);
                if issue == "ssh.config" {
                    let line = crate::session::ssh::CONFIG_LINE;
                    rows.choice(
                        format!("{}  {line}", w.t("word.copy")),
                        Choice::Copy(line.into()),
                    );
                }
            } else if key.problem.is_some() || self.ssh.help {
                rows.label(&key.detail(w), DIM);
            }
        }
        if modern {
            for mode in [Op::Import, Op::Paste, Op::Create] {
                rows.choice(w.t(mode.title()), Choice::Start(Change::new(mode, "")));
            }
        }
        if let Some(note) = state.notice_text(w) {
            rows.label(&note, DIM);
        } else if let Some(issue) = state.issue("new") {
            rows.label(w.t(issue), DIM);
        }
        rows.label(w.t("ssh.out"), BOLD);
        rows.label(w.t("ssh.push"), DIM);
        if state.data.sandboxes.is_empty() {
            rows.label(w.t("plan.vm logs.none"), DIM);
        }
        for vm in &state.data.sandboxes {
            rows.sandboxes.insert(rows.lines.len(), vm.id.clone());
            if !vm.running() {
                rows.label(&vm.name, DIM);
                continue;
            }
            let github = vm.github.as_ref();
            let status = github
                .map(|key| {
                    if key.encrypted {
                        w.t("ssh.encrypted")
                    } else if key.connected() {
                        key.name.as_deref().unwrap_or_default()
                    } else if key.issue().is_some() {
                        w.t("cell.failed")
                    } else {
                        w.t("ssh.unchecked")
                    }
                })
                .unwrap_or_default();
            let command = state.command(&vm.id);
            let line = grid.line(
                &format!(
                    "{} · {}",
                    vm.name,
                    github.map_or(w.t("ssh.none"), |k| k
                        .label
                        .as_deref()
                        .unwrap_or(w.t("ssh.github")))
                ),
                status,
                if command.is_some() {
                    w.t("word.copy")
                } else {
                    ""
                },
            );
            if let Some(command) = command {
                rows.choice(line, Choice::Copy(command));
            } else {
                rows.label(&line, BOLD);
            }
            if let Some(key) = github {
                rows.choice(w.t("ssh.copy_public"), Choice::Copy(key.public.clone()));
                if !key.connected() {
                    rows.choice(w.t("ssh.add"), Choice::Add(key.public.clone()));
                } else {
                    rows.choice(w.t("ssh.settings"), Choice::Settings);
                    if self.ssh.help {
                        rows.label(&key.status(w), DIM);
                    }
                }
                let check = if key.connected() {
                    "ssh.again"
                } else {
                    "ssh.check"
                };
                if !key.encrypted {
                    rows.choice(w.t(check), Choice::Request(Act::Check(vm.id.clone())));
                }
                if modern {
                    let mut name = Change::new(Op::Label, &vm.id);
                    name.name = key.label.as_deref().unwrap_or(w.t("ssh.github")).into();
                    rows.choice(w.t("ssh.rename"), Choice::Start(name));
                }
                rows.choice(w.t("ssh.remove"), Choice::Delete(vm.id.clone()));
            } else if !modern {
                rows.choice(w.t("ssh.make"), Choice::Request(Act::Make(vm.id.clone())));
            }
            if modern {
                let purpose = w.t(if github.is_some() {
                    "ssh.replace"
                } else {
                    "ssh.connect"
                });
                for mode in [Op::Inspect, Op::Generate] {
                    let mut change = Change::new(mode, &vm.id);
                    change.name = vm.name.clone();
                    rows.choice(
                        format!("{} · {}", purpose, w.t(mode.title())),
                        Choice::Start(change),
                    );
                }
            }
            if let Some(issue) = state.issue(&vm.id).or_else(|| vm.github.as_ref()?.issue()) {
                rows.label(w.t(issue), BOLD);
            }
        }
        rows
    }

    pub(super) fn draw_ssh(&mut self, s: &mut Screen<'_>) {
        let w = self.words;
        self.ssh_finished();
        let end = s.put(2, 2, w.t("ssh.title"), BOLD);
        let mut y = 3;
        if self.hints.store().get().films && self.ssh.deleting.is_none() && self.ssh.edit.is_none()
        {
            let (key, title) = if self.ssh.usage {
                ("use/ssh", "scene.card.usage")
            } else {
                ("guide/ssh", "scene.card.structure")
            };
            let x = s.put(end + 2, 2, &format!("g  {} ⇄", w.t(title)), NORMAL);
            s.hit(end + 2, 2, x, Hit::Key(KeyCode::Char('g')));
            y = self.scene_card(s, key, 2, y, s.h.saturating_sub(14));
        } else if let Some(card) = &mut self.scene {
            card.pause();
        }
        let rows = self.ssh_rows(s.w);
        self.ssh.selected = self.ssh.selected.min(rows.choices.len().saturating_sub(1));
        let width = s.w.saturating_sub(6).max(1);
        let mut lines = Vec::new();
        for (i, (mut line, style, at)) in rows.lines.into_iter().enumerate() {
            if let Some(at) = at
                && let Choice::Request(request) = &rows.choices[at]
                && self.session.ssh.busy.as_ref() == Some(request)
            {
                line = format!("◌ {}", w.t(request.word()));
            }
            let mut picture = rows
                .sandboxes
                .get(&i)
                .filter(|_| s.pictures.is_some())
                .and_then(|id| self.session.vm(id))
                .map(|vm| {
                    Picture::sandbox(
                        self.hints.icons(),
                        vm,
                        vm.state == crate::host::VmState::Running,
                        false,
                    )
                });
            let room = if s.pictures.is_some() {
                width.saturating_sub(3).max(1)
            } else {
                width
            };
            for text in wrap(&line, room) {
                lines.push((text, style, at, picture.take()));
            }
        }
        let room = s.h.saturating_sub(y + 2);
        let selected = lines
            .iter()
            .position(|l| l.2 == Some(self.ssh.selected))
            .unwrap_or(0);
        let top = selected
            .saturating_sub(room / 2)
            .min(lines.len().saturating_sub(room));
        for (line, style, index, picture) in lines.into_iter().skip(top).take(room) {
            let active = index == Some(self.ssh.selected);
            if active {
                s.put(1, y, "›", BOLD);
            }
            if let Some(pic) = picture {
                s.picture(3, y, pic);
            }
            let x = if s.pictures.is_some() { 6 } else { 3 };
            s.put(x, y, &line, if active { REVERSE } else { style });
            if let Some(index) = index {
                s.hit(1, y, s.w, Hit::Ssh(index));
            }
            y += 1;
        }
        s.put(2, s.h - 1, "↑↓   Enter   ?   Tab", DIM);
    }

    pub(super) fn ssh_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        if self.ssh.edit.is_some() {
            return self.ssh_edit_key(key);
        }
        match key {
            Up | Down | Home | End | PageUp | PageDown => {
                let count = self.ssh_rows(80).choices.len();
                self.ssh.selected = super::commands::moved(key, self.ssh.selected, count);
            }
            Enter => return self.ssh_click(self.ssh.selected),
            Esc if self.ssh.deleting.is_some() => {
                self.ssh.deleting = None;
                self.ssh.selected = self.ssh.previous;
            }
            Char('?') => self.ssh.help = !self.ssh.help,
            Char('g') => self.ssh.usage = !self.ssh.usage,
            Char(' ') => self.scene.as_mut()?.toggle_pause(),
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    pub(super) fn ssh_click(&mut self, index: usize) -> Option<Effect> {
        let rows = self.ssh_rows(80);
        self.ssh.selected = index;
        match rows.choices.get(index)?.clone() {
            Choice::Start(change) => {
                self.ssh.previous = index;
                self.ssh.selected = 0;
                let mut editor = editor::Editor::new(change);
                let path = editor.change.mode.file();
                if path {
                    editor.path.edit = super::form::Edit::new("~/.ssh/".into());
                }
                self.session.ssh.error = None;
                self.ssh.edit = Some(editor);
                if path {
                    return Some(Effect::Inside("~/.ssh/".into()));
                }
            }
            choice @ (Choice::Field(_) | Choice::Toggle(_) | Choice::Save | Choice::Back) => {
                return self.ssh_edit_click(choice);
            }
            Choice::Request(act) => {
                self.ssh.deleting = None;
                self.session.ssh_act(act);
            }
            Choice::Copy(text) => return Some(Effect::CopyOutput(text)),
            Choice::Add(text) => {
                self.session.ssh.notice = Some("ssh.paste");
                return Some(Effect::Github(Some(text)));
            }
            Choice::Settings => return Some(Effect::Github(None)),
            Choice::Cancel => self.ssh.deleting = None,
            Choice::Delete(id) => {
                self.ssh.previous = index;
                self.ssh.deleting = Some(id);
                self.ssh.selected = 0;
            }
        }
        Some(Effect::Redraw)
    }
}

#[test]
fn the_keyboard_offers_to_forget_a_missing_public_key() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    let mut tui = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    tui.session.ssh.data.keys = vec![crate::session::ssh::Key {
        path: "lost.pub".into(),
        problem: Some("changed".into()),
        ..Default::default()
    }];
    let rows = tui.ssh_rows(80);
    assert!(matches!(
        rows.choices.first(),
        Some(Choice::Request(Act::Off(path))) if path == "lost.pub"
    ));
}

#[test]
fn the_terminal_masks_both_passphrases_and_requires_them_to_match() {
    let mut form = editor::Editor::new(Change::new(Op::Create, ""));
    form.pass = super::form::Edit::new("test-only".into());
    form.repeat = super::form::Edit::new("different".into());
    assert!(!form.matches());
    let mut rows = Rows::default();
    form.fields(&mut rows, crate::words::Words::EN);
    assert!(
        rows.lines
            .iter()
            .all(|(v, _, _)| !v.contains("test-only") && !v.contains("different"))
    );
}

#[test]
fn file_choices_use_arrows_and_clicking_a_field_keeps_it_selected() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    let mut app = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    app.open_ssh();
    app.session.ssh.data.version = 2;
    let choices = app.ssh_rows(90).choices;
    let import = choices
        .iter()
        .position(|c| matches!(c, Choice::Start(change) if change.mode==Op::Import))
        .unwrap();
    app.ssh_click(import);
    app.ssh_paths("~/.ssh/", vec!["~/.ssh/one".into(), "~/.ssh/two".into()]);
    app.ssh_key(KeyCode::Down);
    assert_eq!(app.ssh.selected, 0);
    assert!(matches!(app.ssh_key(KeyCode::Tab),Some(Effect::Inside(path)) if path=="~/.ssh/two"));
    app.ssh_click(1);
    assert_eq!(app.ssh.selected, 1);
}
