use super::rows::size;
use super::*;
use crate::tui::commands::moved;
use crate::tui::dialog::Panel;
use crate::tui::input::Hit;
use crate::tui::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, Width};
use crate::tui::sidebar::middle;
use ratatui::text::{Line, Span};

impl Entry {
    fn labels(&self) -> Vec<Text> {
        if matches!(self.kind, Add::Compose) {
            return vec!["containers.compose_name"];
        }
        let mut fields = vec![label::NAME];
        for _ in &self.draft.fields().ports {
            fields.extend(["containers.outside", "containers.inside"]);
        }
        fields.extend(["containers.memory", "containers.data"]);
        for _ in self.values[fields.len()..].as_chunks::<2>().0.iter() {
            fields.extend(["containers.variable", "containers.value"]);
        }
        fields
    }

    fn expand(&mut self) {
        self.chosen = true;
        self.expanded = true;
        self.field = 1;
        let fields = self.draft.fields();
        self.values = vec![Edit::new(fields.name.clone())];
        for port in &fields.ports {
            self.values.push(Edit::new(port.outside.to_string()));
            self.values.push(Edit::new(port.inside.to_string()));
        }
        self.values.push(Edit::new(
            fields.memory_mib.map(|n| n.to_string()).unwrap_or_default(),
        ));
        self.values
            .push(Edit::new(fields.data_at.clone().unwrap_or_default()));
        for (name, value) in &fields.environment {
            self.values
                .extend([Edit::new(name.clone()), Edit::new(value.clone())]);
        }
        self.values.extend([Edit::default(), Edit::default()]);
    }

    fn sync(&mut self) {
        self.error = None;
        if self.field == 0 {
            self.selected = 0;
            self.chosen = false;
            if matches!(self.kind, Add::New | Add::Pull) {
                self.draft.typed(&self.edit.text);
                self.expanded = false;
            }
            return;
        }
        if !matches!(self.kind, Add::New) {
            return;
        }
        let f = self.draft.fields_mut();
        f.name = self.values[0].text.clone();
        let mut at = 1;
        for port in &mut f.ports {
            port.outside = self.values[at].text.parse().unwrap_or_default();
            port.inside = self.values[at + 1].text.parse().unwrap_or_default();
            at += 2;
        }
        f.memory_mib = self.values[at].text.parse().ok();
        f.data_at =
            (!self.values[at + 1].text.is_empty()).then(|| self.values[at + 1].text.clone());
        f.environment = self.values[at + 2..]
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|pair| !pair[0].text.is_empty() || !pair[1].text.is_empty())
            .map(|pair| (pair[0].text.clone(), pair[1].text.clone()))
            .collect();
        if self.values[self.values.len() - 2..]
            .iter()
            .any(|v| !v.text.is_empty())
        {
            self.values.extend([Edit::default(), Edit::default()]);
        }
    }

    fn active(&mut self) -> &mut Edit {
        if self.field == 0 {
            &mut self.edit
        } else {
            &mut self.values[self.field - 1]
        }
    }

    fn suggesting(&self) -> bool {
        matches!(self.kind, Add::New | Add::Pull) && !self.chosen && self.field == 0
    }

    fn key(&mut self, key: KeyCode) -> bool {
        if self.suggesting() {
            let count = self.draft.suggestions().len().min(8);
            if matches!(key, Up | Down) && count > 0 {
                self.selected = moved(key, self.selected, count);
                return false;
            }
            if key == Enter || key == Tab && matches!(self.kind, Add::New) {
                if self.draft.choose(self.selected) {
                    self.edit = Edit::new(self.draft.image().into());
                }
                self.chosen = true;
                if key == Enter {
                    return matches!(self.kind, Add::Pull);
                }
            }
        }
        if key == Tab && matches!(self.kind, Add::New) && !self.expanded {
            self.expand();
        } else if self.expanded && matches!(key, Tab | BackTab | Down | Up) {
            self.field = super::super::form::next(
                self.field,
                self.labels().len() + 1,
                matches!(key, BackTab | Up),
            );
        } else if key == Enter {
            return true;
        } else if self.active().key(key) {
            self.sync();
        }
        false
    }
}

impl Tui {
    pub(super) fn entry(&mut self, id: &str, kind: Add, text: &str) {
        let mut draft = self.session.inside.draft(id);
        draft.typed(text);
        let e = Entry {
            id: id.into(),
            kind,
            draft,
            edit: Edit::new(text.into()),
            selected: 0,
            chosen: !text.is_empty(),
            expanded: matches!(kind, Add::Compose),
            field: 0,
            values: vec![Edit::default()],
            error: None,
        };
        self.show(Dialog::Guest(Box::new(Popup::Edit(Box::new(e)))));
    }

    pub(in crate::tui) fn guest_editing(&self) -> bool {
        matches!(&self.dialog,Some(Dialog::Guest(p)) if matches!(**p,Popup::Edit(_)))
    }

    pub(in crate::tui) fn paste_guest(&mut self, text: &str) {
        if let Some(Dialog::Guest(p)) = &mut self.dialog
            && let Popup::Edit(e) = p.as_mut()
        {
            e.active()
                .insert(&text.chars().filter(|c| !c.is_control()).collect::<String>());
            e.sync();
        }
    }

    pub(in crate::tui) fn guest_item(&mut self, i: usize) -> Option<Effect> {
        let Some(Dialog::Guest(p)) = &mut self.dialog else {
            return None;
        };
        match p.as_mut() {
            Popup::Edit(e) if e.suggesting() => {
                e.selected = i.checked_sub(1)?;
            }
            Popup::Edit(e) => {
                e.field = i;
                return Some(Effect::Redraw);
            }
            Popup::Menu { at, .. } | Popup::Choose { at, .. } => *at = i,
            _ => return None,
        }
        self.popup_guest(Enter)
    }

    pub(in crate::tui) fn popup_guest(&mut self, key: KeyCode) -> Option<Effect> {
        if key == Esc {
            self.close_dialog();
            self.guest_news();
            return Some(Effect::Redraw);
        }
        let Some(Dialog::Guest(mut dialog)) = self.dialog.take() else {
            return None;
        };
        self.hits.clear();
        match dialog.as_mut() {
            Popup::Plan(k, _) => {
                if key == Char(' ')
                    && self
                        .session
                        .inside
                        .question(k)
                        .and_then(|q| q.install.as_ref())
                        .is_some_and(|v| !v.extra.is_empty())
                {
                    self.guest.expanded = !self.guest.expanded;
                    self.scroll = 0;
                }
                if key == Char('y') && self.session.inside.go(k) {
                    self.guest_news();
                    return Some(Effect::Redraw);
                }
                if key == Char(' ')
                    && let Some(data) = self.session.inside.question(k).and_then(|q| q.data)
                {
                    self.session.inside.data(k, !data);
                    self.guest_news();
                    return Some(Effect::Redraw);
                }
                self.scroll = moved(key, self.scroll, usize::MAX);
            }
            Popup::Choose { ids, at, add } => {
                *at = moved(key, *at, ids.len());
                if key == Enter {
                    let id = ids.get(*at)?;
                    if *add {
                        self.add_to(id);
                    } else {
                        self.nav.narrow_to((!id.is_empty()).then_some(id));
                    }
                    return Some(Effect::Redraw);
                }
            }
            Popup::Menu {
                vm,
                name,
                actions,
                at,
            } => {
                *at = moved(key, *at, actions.len());
                if key == Enter {
                    let action = actions.get(*at)?.1;
                    self.guest.at = self.guest.rows.iter().position(|r| {
                        &r.vm == vm
                            && &r.name == name
                            && r.actions.iter().any(|(_, a)| *a == action)
                    })?;
                    return self.perform(action);
                }
            }
            Popup::Edit(e) => {
                if e.key(key) {
                    let id = e.id.clone();
                    let value = e.edit.text.trim().to_owned();
                    e.error = if value.is_empty() {
                        Some(self.words.t("guest.invalid").into())
                    } else {
                        None
                    };
                    match e.kind {
                        Add::Find if e.error.is_none() => {
                            if let Some(key) = self.session.inside.find(&id, &value) {
                                let hits = self.session.inside.shelf_hits(&id, &value);
                                self.guest.search = Some(Search {
                                    key,
                                    text: value,
                                    found: (!hits.is_empty()).then_some(hits),
                                });
                                self.guest.at = 0;
                            }
                        }
                        Add::New => {
                            e.error = e.draft.problems().into_iter().next();
                            if e.error.is_none() {
                                let draft =
                                    std::mem::replace(&mut e.draft, self.session.inside.draft(&id));
                                match draft.finish() {
                                    Ok(act) => {
                                        self.session.inside.act(&id, act);
                                    }
                                    Err(errors) => {
                                        self.say(errors.join("\n"), true);
                                        return Some(Effect::Redraw);
                                    }
                                }
                            } else if !e.expanded {
                                e.expand();
                            }
                        }
                        Add::Pull if e.error.is_none() => {
                            self.session.inside.act(&id, Pod::Pull(value));
                        }
                        Add::Volume if e.error.is_none() => {
                            self.session.inside.act(&id, Pod::CreateVolume(value));
                        }
                        Add::Compose if e.error.is_none() => {
                            let name = e.values[0].text.trim().to_owned();
                            if name.is_empty() {
                                e.field = 1;
                                e.error = Some(self.words.t("guest.invalid").into());
                            } else {
                                self.session
                                    .inside
                                    .plan(&id, Pod::Up(podbag::Compose { name, file: value }));
                            }
                        }
                        _ => {}
                    }
                    if e.error.is_none() {
                        self.guest_news();
                        return Some(Effect::Redraw);
                    }
                }
            }
        }
        self.dialog = Some(Dialog::Guest(dialog));
        Some(Effect::Redraw)
    }

    pub(in crate::tui) fn guest_dialog(&self, s: &mut Screen<'_>, p: &Popup) -> usize {
        let w = self.words;
        let mut panel = Panel::new(s, 72);
        let mut buttons = vec![Button::new("Esc", w.of(label::CANCEL))];
        let mut title;
        let heading;
        let button;
        match p {
            Popup::Plan(key, plan) => {
                let Some(question) = self.session.inside.question(key) else {
                    return 0;
                };
                heading = middle(&question.heading(w), panel.room().saturating_sub(2));
                title = heading.as_str();
                if question.install.is_none()
                    && question.deleting()
                    && let Some(vm) = self.session.vm(&key.vm)
                {
                    panel.text(&vm.name, DIM);
                }
                if question.changed {
                    panel.text(w.t("containers.changed"), s.colors.attention());
                }
                if let Some(message) = question.message(w) {
                    panel.text(&message, NORMAL);
                }
                match (plan, question.install.as_ref()) {
                    (_, Some(view)) => {
                        if !view.summary.is_empty() {
                            panel.text(
                                &view.summary,
                                if view.short.is_some() {
                                    s.colors.error()
                                } else {
                                    NORMAL
                                },
                            );
                        }
                        if let Some(text) = &view.short {
                            panel.text(text, s.colors.error());
                        }
                        if !view.gone.is_empty() {
                            panel.text(&view.removed, s.colors.attention());
                            for line in &view.gone {
                                panel.text(line, s.colors.attention());
                            }
                        }
                        if !view.extra.is_empty() {
                            let arrow = if self.guest.expanded { "▾" } else { "▸" };
                            panel.row(
                                format!("{arrow} {}  [Space]", view.more),
                                Some(Hit::Key(Char(' '))),
                            );
                            if self.guest.expanded {
                                for line in &view.extra {
                                    panel.text(line, NORMAL);
                                }
                            }
                        }
                    }
                    (Plan::Podbag(plan), _) => {
                        for name in &plan.comes {
                            panel.text(name, BOLD);
                        }
                        let kept = plan
                            .kept
                            .iter()
                            .map(|item| item.name.as_str())
                            .collect::<Vec<_>>();
                        let rebuild = plan
                            .kept
                            .iter()
                            .filter_map(|item| item.rebuild.as_deref())
                            .collect::<Vec<_>>();
                        for (key, names) in [
                            ("guest.podbag_kept", kept),
                            ("guest.podbag_rebuild", rebuild),
                        ] {
                            if !names.is_empty() {
                                panel.text(&w.fill(key, &[("names", &names.join(", "))]), NORMAL);
                            }
                        }
                        for row in &plan.goes {
                            let name = if row.name.is_empty() {
                                &row.id
                            } else {
                                &row.name
                            };
                            panel.text(&format!("{} {name}", row.kind.singular(w)), BOLD);
                        }
                        if let Some(bytes) = plan.bytes.filter(|n| *n > 0) {
                            panel.text(
                                &w.fill("containers.freed", &[("size", &size(w, bytes))]),
                                BOLD,
                            );
                        }
                        if let Some(data) = question.data {
                            panel.row(
                                format!(
                                    "[{}] {}",
                                    if data { "x" } else { " " },
                                    w.t("containers.also_data")
                                ),
                                Some(Hit::Key(Char(' '))),
                            );
                            buttons.insert(0, Button::new("Space", w.t("word.change")));
                        }
                        if !plan.goes.is_empty() {
                            panel.text(
                                w.t(if plan.data {
                                    "guest.loses_data"
                                } else {
                                    "containers.keeps_data"
                                }),
                                DIM,
                            );
                        }
                    }
                    (Plan::Apps(plan), _) => {
                        let changes = &plan.changes;
                        for (key, packages) in [
                            ("apps.added", &changes.packages),
                            ("apps.removed", &changes.goes),
                        ] {
                            if packages.is_empty() {
                                continue;
                            }
                            panel.text(w.t(key), BOLD);
                            for pkg in packages {
                                let name = if key == "apps.removed" {
                                    format!("{} {}", plan.removed_kind(w, pkg), pkg.name)
                                } else {
                                    pkg.name.clone()
                                };
                                panel.text(&format!("{name}  {}", pkg.version), NORMAL);
                            }
                        }
                        if let Some(bytes) = changes.download {
                            panel.text(
                                &w.fill("containers.download", &[("size", &size(w, bytes))]),
                                DIM,
                            );
                        }
                        if let Some(bytes) = changes.disk.filter(|n| *n != 0) {
                            panel.text(
                                &w.fill(
                                    if bytes < 0 {
                                        "containers.freed"
                                    } else {
                                        "apps.space"
                                    },
                                    &[("size", &size(w, bytes.unsigned_abs()))],
                                ),
                                DIM,
                            );
                        }
                    }
                }
                button = question.button(w, plan);
                if question.install.as_ref().is_none_or(|v| v.short.is_none()) {
                    buttons.insert(0, Button::new("y", &button).strong());
                } else {
                    panel.text(&button, DIM);
                }
            }
            Popup::Menu {
                vm,
                name,
                actions,
                at,
            } => {
                title = name;
                for (i, (key, _)) in actions.iter().enumerate() {
                    panel.row(
                        Span::styled(w.t(key), if i == *at { REVERSE } else { NORMAL }),
                        Some(Hit::GuestItem(i)),
                    );
                }
                panel.focus = Some(*at);
                if actions.iter().any(|(_, a)| *a == Do::App)
                    && let Some(app) = self
                        .session
                        .inside
                        .apps(vm)
                        .known()
                        .and_then(|rows| rows.iter().find(|a| a.id == *name))
                {
                    title = &app.name;
                    if !app.about.is_empty() {
                        panel.text(&app.about, DIM);
                    }
                    if let Some(bytes) = app.runs.as_ref().map(|r| r.memory).or(app.bytes) {
                        panel.text(&size(w, bytes), DIM);
                    }
                    if app.in_launcher {
                        panel.text(w.t("apps.in_launcher"), DIM);
                    }
                    if app.update.is_some() {
                        panel.text(w.t("apps.update_available"), DIM);
                    }
                    panel.text(w.t(self.system_key()), DIM);
                }
            }
            Popup::Choose { ids, at, .. } => {
                title = w.t("containers.select");
                for (i, id) in ids.iter().enumerate() {
                    let name = self
                        .session
                        .vm(id)
                        .map_or(w.t("containers.all"), |v| &v.name);
                    panel.row(
                        Span::styled(name.to_string(), if i == *at { REVERSE } else { NORMAL }),
                        Some(Hit::GuestItem(i)),
                    );
                }
                panel.focus = Some(*at);
            }
            Popup::Edit(e) => {
                let (heading, submit) = match e.kind {
                    Add::Find => ("apps.find", "word.find"),
                    Add::New => ("containers.add", "containers.run"),
                    Add::Pull => ("containers.find", "sandbox.download"),
                    Add::Volume => ("containers.volume_add", "containers.volume_add"),
                    Add::Compose => ("containers.compose", "guest.up"),
                };
                title = w.t(heading);
                let mut fields = vec![(None, &e.edit)];
                if e.expanded {
                    fields.extend(
                        e.labels()
                            .into_iter()
                            .zip(&e.values)
                            .map(|(key, v)| (Some(key), v)),
                    );
                }
                for (i, (key, edit)) in fields.into_iter().enumerate() {
                    let name = key.map_or("", |k| w.t(k));
                    let mask;
                    let edit = if key == Some("containers.value") {
                        mask = Edit {
                            text: "*".repeat(edit.text.chars().count()),
                            cursor: edit.text[..edit.cursor].chars().count(),
                        };
                        &mask
                    } else {
                        edit
                    };
                    let head = if name.is_empty() {
                        String::new()
                    } else {
                        format!("{name}  ")
                    };
                    let mut line = vec![Span::styled(head.clone(), DIM)];
                    if i == e.field {
                        line.extend(panel.edit(edit, head.width()));
                        panel.cursor_row = i;
                    } else {
                        line.push(Span::raw(edit.text.clone()));
                    }
                    panel.row(Line::from(line), Some(Hit::GuestItem(i)));
                }
                panel.focus = Some(e.field);
                let mut summary = None;
                if e.suggesting() {
                    for (i, item) in e.draft.suggestions().iter().take(8).enumerate() {
                        if e.selected == i && matches!(e.kind, Add::New) {
                            let mut preview = self.session.inside.draft(&e.id);
                            preview.typed(&item.value);
                            summary = Some(preview.summed());
                        }
                        panel.suggestion(s, w, item, e.selected == i, Hit::GuestItem(i + 1));
                    }
                    panel.focus = Some(e.selected + 1);
                }
                if matches!(e.kind, Add::New) && !e.edit.text.is_empty() {
                    panel.text(&summary.unwrap_or_else(|| e.draft.summed()), DIM);
                    buttons.insert(0, Button::new("Tab", w.t("word.change")));
                }
                if let Some(message) = &e.error {
                    panel.text(message, s.colors.attention());
                }
                buttons.insert(
                    0,
                    Button::enter(w.t(if e.suggesting() && matches!(e.kind, Add::New) {
                        "word.choose"
                    } else {
                        submit
                    })),
                );
            }
        }
        panel.draw(s, title, &buttons, self.scroll, 1, 1)
    }
}
