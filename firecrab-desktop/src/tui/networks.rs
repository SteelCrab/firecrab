use super::{
    Dialog, Effect, Tui, dialog,
    form::{Edit, next},
    screen::{Button, Columns, DIM, NORMAL, REVERSE, Screen},
};
use crate::session::networks::{Form, View};
use ratatui::{
    crossterm::event::KeyCode,
    text::{Line, Span},
};
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

pub(super) struct Panel {
    pub id: String,
    at: usize,
    edit: Option<Editor>,
    confirm: Option<(String, Instant)>,
}

impl Panel {
    pub fn new(id: String) -> Self {
        Self {
            id,
            at: 0,
            edit: None,
            confirm: None,
        }
    }
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }
}

struct Editor {
    draft: Form,
    name: Edit,
    ip: Edit,
    at: usize,
}

impl Editor {
    fn new(draft: Form) -> Self {
        Self {
            ip: Edit::new(draft.address.clone()),
            draft,
            name: Edit::new(String::new()),
            at: 0,
        }
    }

    fn key(&mut self, key: KeyCode, view: &View) {
        use KeyCode::*;
        let f = &mut self.draft;
        match key {
            Down | Tab | Up | BackTab => self.at = next(self.at, 3, matches!(key, Up | BackTab)),
            Left | Right if self.at == 0 => {
                let choices: Vec<_> = view.choices(f.old.as_deref()).collect();
                let i = choices
                    .iter()
                    .position(|n| n.id == f.network)
                    .unwrap_or(choices.len());
                let n = next(i, choices.len() + 1, key == Left);
                f.network = choices.get(n).map(|n| n.id.clone()).unwrap_or_default();
                f.address.clear();
                self.ip = Edit::new(String::new());
            }
            _ if self.at == 0 && f.network.is_empty() => {
                self.name.key(key);
                f.name = self.name.text.clone();
            }
            _ if self.at == 1 && !f.network.is_empty() => {
                self.ip.key(key);
                f.address = self.ip.text.clone();
            }
            Left | Right | Char(' ')
                if self.at == 2
                    && !view
                        .choices
                        .iter()
                        .any(|n| n.id == f.network && !n.internet_enabled) =>
            {
                f.internet = !f.internet
            }
            _ => {}
        }
    }
}

impl Tui {
    pub(super) fn network_key(&mut self, key: KeyCode) -> Effect {
        use KeyCode::*;
        let Some(Dialog::Networks(p)) = &mut self.dialog else {
            return Effect::Redraw;
        };
        let Some(vm) = self.session.vm(&p.id) else {
            self.close_dialog();
            return Effect::Redraw;
        };
        let id = p.id.clone();
        let view = self.session.network_view(vm);
        if let Some(editor) = &mut p.edit {
            match key {
                Esc => p.edit = None,
                Enter if self.session.network_problem(&id, &editor.draft).is_none() => {
                    let news = self.session.save_network(&id, editor.draft.clone());
                    p.edit = None;
                    self.hear(news);
                }
                Enter => {}
                _ => editor.key(key, &view),
            }
            return Effect::Redraw;
        }
        let row = view.rows.get(p.at);
        let confirm = p.confirm.take();
        match key {
            Esc => self.close_dialog(),
            Up | Down | Tab | BackTab => {
                p.at = next(p.at, view.rows.len(), matches!(key, Up | BackTab))
            }
            Char('x') if view.warning.is_some() => self.session.dismiss_network_warning(&id),
            Char('+') => p.edit = self.session.network_form(&id, None).map(Editor::new),
            Char('e') | Enter => {
                if let Some(row) = row {
                    p.edit = self
                        .session
                        .network_form(&id, Some(&row.id))
                        .map(Editor::new);
                }
            }
            Char('c') => {
                if let Some(row) = row
                    && !row.address.is_empty()
                {
                    return Effect::Copy(row.address.clone());
                }
            }
            Char(' ') => {
                if let Some(row) = row
                    && !row.offline
                    && let Some(mut form) = self.session.network_form(&id, Some(&row.id))
                {
                    form.internet = !form.internet;
                    let news = self.session.save_network(&id, form);
                    self.hear(news);
                }
            }
            Char('d') if view.editable && view.rows.len() > 1 => {
                if let Some(row) = row {
                    if confirm.is_some_and(|(id, end)| id == row.id && self.now < end) {
                        p.at = p.at.saturating_sub(1);
                        let news = self.session.remove_network(&id, &row.id);
                        self.hear(news);
                    } else {
                        p.confirm = Some((row.id.clone(), self.now + Duration::from_secs(5)));
                    }
                }
            }
            _ => {}
        }
        Effect::Redraw
    }

    pub(super) fn draw_networks(&self, s: &mut Screen<'_>, panel: &Panel) -> usize {
        let Some(vm) = self.session.vm(&panel.id) else {
            return 0;
        };
        let view = self.session.network_view(vm);
        let w = self.words;
        let attention = s.colors.attention();
        let mut p = dialog::Panel::new(s, 72);
        let mut keys = Vec::new();
        let internet = |on| w.t(if on { "state.running" } else { "state.off" });
        if let Some(editor) = &panel.edit {
            let f = &editor.draft;
            let choice = view.choices.iter().find(|n| n.id == f.network);
            let offline = choice.is_some_and(|n| !n.internet_enabled);
            for (i, (label, value)) in [
                (
                    "field.network",
                    choice.map_or(w.t("net.new"), |n| n.name.as_str()),
                ),
                (
                    "sandbox.address",
                    if f.address.is_empty() {
                        w.t("pictures.auto")
                    } else {
                        &f.address
                    },
                ),
                ("option.--egress.label", internet(f.internet && !offline)),
            ]
            .into_iter()
            .enumerate()
            {
                let label = w.t(label);
                let mut spans = vec![Span::raw(format!("{label}  "))];
                let edit = if i == 0 && f.network.is_empty() {
                    Some(&editor.name)
                } else if i == 1 && !f.network.is_empty() {
                    Some(&editor.ip)
                } else {
                    None
                };
                if editor.at == i
                    && let Some(field) = edit
                {
                    spans.extend(p.edit(field, label.width() + 2));
                    p.cursor_row = i;
                } else if i == 0 && !f.name.is_empty() {
                    spans.push(Span::raw(f.name.clone()));
                } else if editor.at == i {
                    spans.push(Span::styled(format!("‹ {value} ›"), REVERSE));
                } else {
                    spans.push(Span::raw(value.to_string()));
                }
                p.row(Line::from(spans), None);
            }
            if let Some(problem) = self.session.network_problem(&panel.id, f) {
                p.text(problem, attention);
            } else {
                keys.push(Button::enter(w.t(if f.old.is_some() {
                    "edit.save"
                } else {
                    "apps.add"
                })));
            }
            if offline {
                p.text(w.t("net.offline"), DIM);
            }
        } else {
            if view.add {
                keys.push(Button::new("+", w.t("apps.add")));
            }
            let states = [internet(true), internet(false), w.t("net.remove")];
            let width = states
                .iter()
                .map(|s| s.width())
                .max()
                .unwrap_or(0)
                .min(p.room() / 3);
            let columns = Columns::dialog(p.room(), width);
            for (i, row) in view.rows.iter().enumerate() {
                let confirm = panel
                    .confirm
                    .as_ref()
                    .is_some_and(|(id, end)| id == &row.id && self.now < *end);
                let style = if confirm {
                    attention
                } else if panel.at == i {
                    REVERSE
                } else if row.pending {
                    attention
                } else {
                    NORMAL
                };
                let ip = if row.address.is_empty() {
                    w.t("pictures.auto")
                } else {
                    &row.address
                };
                let value = if confirm {
                    w.t("net.remove")
                } else {
                    internet(row.internet)
                };
                p.row(
                    Span::styled(columns.line(&row.name, ip, value), style),
                    None,
                );
                if panel.at == i {
                    p.focus = Some(i);
                    if !row.address.is_empty() {
                        keys.push(Button::new("c", w.t("word.copy")));
                    }
                    if view.editable {
                        keys.push(Button::new("e", w.t("edit.open")));
                        if !row.offline {
                            keys.push(Button::new(" ", w.t("option.--egress.label")));
                        }
                        if view.rows.len() > 1 {
                            keys.push(Button::new("d", w.t("net.remove")));
                        }
                    }
                }
            }
            if let Some(note) = view.error.or(view.reason) {
                p.text(&note, attention);
            } else if let Some(warning) = view.warning {
                p.row(Span::styled(warning, attention), None);
                keys.push(Button::new("x", w.t("word.close")));
            }
        }
        keys.push(Button::new("Esc", w.t("word.cancel")));
        p.draw(s, w.t("group.network.name"), &keys, self.scroll, 1, 1)
    }
}
