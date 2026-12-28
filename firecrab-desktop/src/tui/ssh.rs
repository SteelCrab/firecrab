//! A keyboard row for every action, including each sandbox's copy command.
use super::pictures::Picture;
use super::screen::{BOLD, DIM, NORMAL, REVERSE, Screen, wrap};
use super::{Effect, Hit, Tui};
use crate::session::ssh::Act;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;

#[derive(Default)]
pub(super) struct Page {
    selected: usize,
    deleting: Option<String>,
    usage: bool,
    previous: usize,
}

#[derive(Clone)]
enum Choice {
    Request(Act),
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

    fn ssh_rows(&self) -> Rows {
        let w = self.words;
        let state = &self.session.ssh;
        let mut rows = Rows::default();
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
        rows.label(w.t("ssh.into"), BOLD);
        rows.label(w.t("ssh.private"), DIM);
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
        for key in &state.data.keys {
            let mark = if key.on { "[x]" } else { "[ ]" };
            let line = format!("{mark} {}   {}", key.name, key.detail(w));
            if key.usable() {
                rows.choice(line, Choice::Request(key.switch()));
            } else {
                rows.label(&line, DIM);
            }
            if let Some(issue) = state.issue(&key.path) {
                rows.label(w.t(issue), BOLD);
            }
        }
        rows.choice(w.t("ssh.new"), Choice::Request(Act::New));
        if let Some(note) = state.notice_text(w) {
            rows.label(&note, DIM);
        } else if let Some(issue) = state.issue("new") {
            rows.label(w.t(issue), DIM);
        }
        if state.enabled() {
            for vm in &state.data.sandboxes {
                if let Some(command) = state.command(&vm.id) {
                    rows.choice(
                        format!("{}   {command}", w.t("word.copy")),
                        Choice::Copy(command),
                    );
                }
            }
            rows.label(w.t("ssh.vscode"), DIM);
        }
        rows.label(w.t("ssh.out"), BOLD);
        rows.label(w.t("ssh.push"), DIM);
        if state.data.sandboxes.is_empty() {
            rows.label(w.t("plan.vm logs.none"), DIM);
        }
        for vm in &state.data.sandboxes {
            rows.sandboxes.insert(rows.lines.len(), vm.id.clone());
            let line = format!("{}   {}", vm.name, vm.status(w));
            if !vm.running() {
                rows.label(&line, DIM);
                continue;
            }
            if let Some(key) = &vm.github {
                rows.label(&line, BOLD);
                rows.choice(w.t("word.copy"), Choice::Copy(key.public.clone()));
                rows.choice(w.t("ssh.add"), Choice::Add(key.public.clone()));
                let check = if key.connected() {
                    "ssh.again"
                } else {
                    "ssh.check"
                };
                rows.choice(w.t(check), Choice::Request(Act::Check(vm.id.clone())));
                rows.choice(w.t("ssh.remove"), Choice::Delete(vm.id.clone()));
            } else {
                rows.choice(
                    format!("{line}   {}", w.t("ssh.make")),
                    Choice::Request(Act::Make(vm.id.clone())),
                );
            }
            if let Some(issue) = state.issue(&vm.id).or_else(|| vm.github.as_ref()?.issue()) {
                rows.label(w.t(issue), BOLD);
            }
        }
        if state
            .data
            .sandboxes
            .iter()
            .filter_map(|vm| vm.github.as_ref())
            .any(|key| key.connected())
        {
            rows.label(w.t("ssh.git"), DIM);
        }
        if state.data.sandboxes.iter().any(|vm| vm.github.is_some()) {
            rows.label(w.t("ssh.warning"), DIM);
        }
        rows
    }

    pub(super) fn draw_ssh(&mut self, s: &mut Screen<'_>) {
        let w = self.words;
        let end = s.put(2, 2, w.t("ssh.title"), BOLD);
        let mut y = 3;
        if self.hints.store().get().films && self.ssh.deleting.is_none() {
            let (key, title) = if self.ssh.usage {
                ("use/ssh", "scene.card.usage")
            } else {
                ("guide/ssh", "scene.card.structure")
            };
            let x = s.put(end + 2, 2, &format!("g  {} ⇄", w.t(title)), NORMAL);
            s.hit(end + 2, 2, x, Hit::Key(KeyCode::Char('g')));
            y = self.scene_card(s, key, y, s.h.saturating_sub(14));
        } else if let Some(card) = &mut self.scene {
            card.pause();
        }
        let rows = self.ssh_rows();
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
            let room = if picture.is_some() {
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
            let x = if picture.is_some_and(|pic| s.picture(3, y, pic)) {
                6
            } else {
                3
            };
            s.put(x, y, &line, if active { REVERSE } else { style });
            if let Some(index) = index {
                s.hit(1, y, s.w, Hit::Ssh(index));
            }
            y += 1;
        }
        s.put(2, s.h - 1, "↑↓   Enter   Tab", DIM);
    }

    pub(super) fn ssh_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        match key {
            Up | Down | Home | End | PageUp | PageDown => {
                let count = self.ssh_rows().choices.len();
                self.ssh.selected = super::commands::moved(key, self.ssh.selected, count);
            }
            Enter => return self.ssh_click(self.ssh.selected),
            Esc if self.ssh.deleting.is_some() => {
                self.ssh.deleting = None;
                self.ssh.selected = self.ssh.previous;
            }
            Char('g') => self.ssh.usage = !self.ssh.usage,
            Char(' ') => self.scene.as_mut()?.toggle_pause(),
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    pub(super) fn ssh_click(&mut self, index: usize) -> Option<Effect> {
        let rows = self.ssh_rows();
        self.ssh.selected = index;
        match rows.choices.get(index)?.clone() {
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
    let rows = tui.ssh_rows();
    assert!(matches!(
        rows.choices.first(),
        Some(Choice::Request(Act::Off(path))) if path == "lost.pub"
    ));
}
