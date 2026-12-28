use super::{
    Dialog, Effect, Tui, dialog,
    form::{Edit, next},
    guest::Out,
    screen::{Button, Columns, DIM, NORMAL, REVERSE, Screen},
};
use crate::session::ports::{Protocol, Rule, number, scope};
use ratatui::{
    crossterm::event::KeyCode,
    text::{Line, Span},
};
use unicode_width::UnicodeWidthStr;

pub(super) struct Panel {
    pub id: String,
    at: usize,
    edit: Option<Form>,
}

struct Form {
    old: Option<Rule>,
    fields: [Edit; 2],
    at: usize,
    manual: bool,
    protocol: Protocol,
}

impl Form {
    fn new(old: Option<Rule>) -> Self {
        let host = old.map(|r| r.host.to_string()).unwrap_or_default();
        let guest = old.map(|r| r.guest.to_string()).unwrap_or_default();
        Self {
            old,
            fields: [Edit::new(host), Edit::new(guest)],
            at: 0,
            manual: old.is_some(),
            protocol: old.map_or(Protocol::Tcp, |r| r.protocol),
        }
    }
    fn rule(&self) -> Option<Rule> {
        Some(Rule {
            host: number(&self.fields[0].text)?,
            guest: number(&self.fields[1].text)?,
            protocol: self.protocol,
        })
    }

    fn key(&mut self, key: KeyCode) {
        use KeyCode::*;
        match key {
            Tab | BackTab | Down | Up => self.at = 1 - self.at,
            Char('u') if cfg!(target_os = "linux") => {
                self.protocol = if self.protocol == Protocol::Tcp {
                    Protocol::Udp
                } else {
                    Protocol::Tcp
                }
            }
            Char(c) if !c.is_ascii_digit() || self.fields[self.at].text.len() >= 5 => {}
            _ => {
                if self.fields[self.at].key(key) {
                    if self.at == 0 {
                        self.manual = true;
                    } else if !self.manual {
                        self.fields[0] = Edit::new(self.fields[1].text.clone());
                    }
                }
            }
        }
    }
}

impl Panel {
    pub fn new(id: String) -> Self {
        Self {
            id,
            at: 0,
            edit: None,
        }
    }
    pub fn editing(&self) -> bool {
        self.edit.is_some()
    }
}

impl Tui {
    pub(super) fn port_key(&mut self, key: KeyCode) -> Effect {
        use KeyCode::*;
        let Some(Dialog::Ports(panel)) = &mut self.dialog else {
            return Effect::Redraw;
        };
        let Some(vm) = self.session.vm(&panel.id) else {
            self.close_dialog();
            return Effect::Redraw;
        };
        let id = panel.id.clone();
        if let Some(form) = &mut panel.edit {
            match key {
                Esc => panel.edit = None,
                Enter => {
                    let new = form.rule();
                    if new.is_some() && self.session.can_publish(&id, form.old, new) {
                        let news = self.session.publish(&id, form.old, new);
                        panel.edit = None;
                        self.hear(news);
                    }
                }
                _ => form.key(key),
            }
            return Effect::Redraw;
        }
        let rows = self.session.port_rows(vm);
        let row = rows.get(panel.at);
        match key {
            Esc => self.close_dialog(),
            Up | Down | Tab | BackTab if !rows.is_empty() => {
                panel.at = next(panel.at, rows.len(), matches!(key, Up | BackTab))
            }
            Char('+') => panel.edit = Some(Form::new(None)),
            Char('e') => {
                if let Some(rule) = row.and_then(|r| r.rule) {
                    panel.edit = Some(Form::new(Some(rule)));
                }
            }
            Char('d') => {
                if let Some(row) = row {
                    panel.at = panel.at.saturating_sub(1);
                    if let Some(rule) = row.rule {
                        let news = self.session.publish(&id, Some(rule), None);
                        self.hear(news);
                    } else {
                        self.session.ignore_port(&id, row.guest);
                    }
                }
            }
            Char('c') => {
                if let Some(rule) = row.and_then(|row| row.rule) {
                    return Effect::Copy(rule.address());
                }
            }
            Enter => {
                if let Some(row) = row
                    && !row.waiting
                {
                    if let Some(rule) = row.retry {
                        let news = self.session.publish(&id, row.rule, Some(rule));
                        self.hear(news);
                    } else if let Some(rule) = row.rule {
                        if row.http {
                            self.guest.out.push_back(Out::Address(
                                format!("http://{}", rule.address()),
                                true,
                            ));
                        } else {
                            return Effect::Copy(rule.address());
                        }
                    } else if let Some(local) = row.local {
                        let _ = self.session.inside.address(&id, local, row.guest, true);
                    } else if let Some(host) = row.free {
                        let news =
                            self.session
                                .publish(&id, None, Some(Rule::tcp(host, row.guest)));
                        self.hear(news);
                    }
                }
            }
            _ => {}
        }
        Effect::Redraw
    }

    pub(super) fn draw_ports(&self, s: &mut Screen<'_>, panel: &Panel) -> usize {
        let Some(vm) = self.session.vm(&panel.id) else {
            return 0;
        };
        let w = self.words;
        let mut p = dialog::Panel::new(s, 68);
        let mut keys = Vec::new();
        let rows = self.session.port_rows(vm);
        let retry = rows
            .get(panel.at)
            .and_then(|row| row.retry)
            .map(|r| r.host.to_string());
        if let Some(edit) = &panel.edit {
            for (i, label) in [w.t("ports.host"), w.t("containers.outside")]
                .into_iter()
                .enumerate()
            {
                let mut parts = vec![Span::raw(format!("{label}  "))];
                if i == edit.at {
                    parts.extend(p.edit(&edit.fields[i], label.width() + 2));
                    p.cursor_row = i;
                } else {
                    parts.push(Span::raw(edit.fields[i].text.clone()));
                }
                p.row(Line::from(parts), None);
            }
            if cfg!(target_os = "linux") {
                keys.push(Button::new("u", edit.protocol.text()));
            }
            if let Some(rule) = edit.rule()
                && self.session.can_publish(&panel.id, edit.old, Some(rule))
            {
                keys.push(Button::enter(w.t(if edit.old.is_some() {
                    "edit.save"
                } else {
                    "apps.add"
                })));
            }
        } else {
            keys.push(Button::new("+", w.t("apps.add")));
            let pictures = s.pictures.is_some() && rows.iter().any(|r| r.container.is_some());
            let columns = Columns::dialog(p.room().saturating_sub(if pictures { 3 } else { 0 }), 0);
            for (i, row) in rows.iter().enumerate() {
                let label = row.rule.map_or_else(|| row.guest.to_string(), Rule::label);
                let note = if row.waiting {
                    w.t("ports.checking")
                } else {
                    row.error.as_ref().unwrap_or(&row.program)
                };
                let style = if panel.at == i {
                    REVERSE
                } else if row.rule.is_some() {
                    NORMAL
                } else {
                    DIM
                };
                let mut line = columns.line(&label, note, "");
                if pictures {
                    let mark = row
                        .container
                        .as_ref()
                        .map(|target| self.hints.icons().get(target))
                        .or_else(|| {
                            row.logo.as_ref().and_then(|logo| {
                                crate::identity::Art::named(&format!("logo:{logo}"))
                            })
                        })
                        .unwrap_or(crate::identity::Art::Line("plug"));
                    p.icon(mark);
                    line.insert_str(0, "   ");
                }
                p.row(Span::styled(line, style), None);
                if panel.at == i {
                    p.focus = Some(i);
                    if let Some(number) = &retry {
                        keys.push(Button::enter(number));
                    } else if row.http || row.local.is_some() && row.rule.is_none() {
                        keys.push(Button::enter(w.t("word.open")));
                    } else if row.rule.is_none() && row.found {
                        keys.push(Button::enter(w.t("folder.connect")));
                    }
                    if row.rule.is_some() {
                        keys.push(Button::new("c", w.t("word.copy")));
                        keys.push(Button::new("e", w.t("word.change")));
                        keys.push(Button::new("d", w.t("word.delete")));
                    } else {
                        keys.push(Button::new(
                            "d",
                            w.t(if row.found {
                                "ports.ignore"
                            } else {
                                "word.close"
                            }),
                        ));
                    }
                }
            }
            p.text(scope(w), DIM);
        }
        keys.push(Button::new("Esc", w.t("word.cancel")));
        p.draw(s, w.t("containers.ports"), &keys, self.scroll, 1, 1)
    }
}
