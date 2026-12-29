use crate::app::ask::Controls;
use crate::plans::{self, Asked, Control, When};
use std::collections::{BTreeSet, HashMap};

use podbag_ui::ui::Ui;
use podbag_ui::widgets::checkbox::checkbox;
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::{CursorIcon, FocusKind, Id, NamedKey, Rect, TextInput, layer, shortcut_modifier};

use super::{Desktop, Form, elsewhere, heading, title_row};
use crate::commands::{Field, Run, Value};
use crate::icons::Icon;
use crate::look::{self, Kind};
use crate::words::{Words, label};

#[derive(Default)]
pub(super) struct Editor {
    scroll: ScrollState,
    viewport: Rect,
    focused: Option<Rect>,
    inputs: HashMap<String, TextInput>,
    numbers: HashMap<String, (crate::sizes::Rule, crate::app::numbers::Number)>,
    more: bool,
    controls: Controls,
    pub(super) touched: BTreeSet<String>,
    first_problem: Option<Id>,
    pub reveal_run: bool,
    choices: Choices,
}

enum Edit {
    Value(String, String),
    Folder(String),
    Time(When),
}

fn field_id(name: &str) -> Id {
    Id::of(("field", name))
}

impl Desktop {
    pub(super) fn paint_form(&mut self, ui: &mut Ui, mut body: Rect) {
        self.session.watch_resources(ui.now());
        let Some(form) = &self.session.commands.form else {
            return;
        };
        let words = self.words;
        let dark = self.dark(ui);
        let state = &self.session.commands;
        let cmd = &form.command;
        let service_page = crate::service::is_resource(&cmd.path);
        let running = state.run(&cmd.path).is_some_and(Run::running);
        let last = state.run(&cmd.path).filter(|r| r.line == form.line());
        let fallback = last.is_some_and(Run::failed_to_start);
        let terminal = last
            .filter(|_| !fallback)
            .and_then(|r| r.terminal)
            .and_then(|id| self.session.terminals.row(id));
        let command = terminal.as_ref().map(|_| form.line().shown());
        let blocked = self.dialog.is_some() || self.quitting;
        let mut run = false;
        let mut response = None;
        let mut show_line = self.preferences.command_line;
        let mut row = title_row(&mut body).inset(-8., 0., 0., 0.);
        let back = look::icon_button(
            ui,
            Id::of("command-back"),
            row.cut_left(28.).center_v(28.),
            Icon::Left,
            words.of(label::BACK),
            false,
            true,
        );
        row.cut_left(6.);
        if terminal.is_none() {
            if cmd.path == "vm update" {
                crate::app::scene::title(
                    ui,
                    &mut row,
                    "edit",
                    words,
                    &self.preferences,
                    &mut self.commands.film,
                );
            } else if let Some(player) = &mut self.commands.player {
                player.title_button(ui, &mut row, words);
            }
        }
        heading(
            ui,
            row,
            cmd.name(words),
            Some(cmd.display_path()),
            cmd.about(words),
        );
        body.cut_top(12.);
        let screen = terminal.map(|row| {
            let height = (body.h * 0.53).floor();
            (body.cut_bottom(height).inset(0., 0., 0., 14.), row)
        });
        let none = plans::none(form);
        let mut service_action = None;
        let mut seen = false;
        let mut edit = None;
        let enter = ui
            .keys()
            .find(|(_, key)| key.is(NamedKey::Enter) && shortcut_modifier(key.mods) && !key.repeat)
            .map(|(i, _)| i);
        if let Some(key) = enter
            && !blocked
            && !self.terminal_keys(ui)
            && !ui.p.focused().is_some_and(|id| ui.popup_open(id))
        {
            ui.consume_key(key);
            run = !running && !fallback;
        }
        let editor = &mut self.commands.editor;
        let marks = &mut editor.controls.marks;
        marks.clear();
        for field in form.fields() {
            for choice in &field.choices {
                let id = &choice.value;
                let (target, on) = if field.takes(Value::Vm)
                    && let Some(vm) = self.session.vm(id)
                {
                    (crate::identity::Target::sandbox(vm), crate::app::lit(vm))
                } else if field.kind == Value::Network {
                    (crate::identity::Target::network(id), true)
                } else {
                    continue;
                };
                marks
                    .entry(field.kind)
                    .or_default()
                    .insert(id.clone(), (self.hints.icons().get(&target), on));
            }
        }
        let mut scroll = std::mem::take(&mut editor.scroll);
        let area = body.inset(-8., 0., -14., 0.);
        let resized = editor.viewport != area;
        let old_height = scroll.content_height();
        let old_offset = scroll.offset;
        let at_end = old_offset + editor.viewport.h >= old_height - 1.;
        editor.viewport = area;
        let reveal_field = resized || editor.first_problem.is_some();
        let mut origin = 0.;
        editor.focused = None;
        scroll_view(ui, Id::of("command-page"), area, &mut scroll, |ui, r| {
            origin = r.y;
            let mut at = Rect::new(body.x, r.y, body.w, 30.);
            let target = state
                .catalog()
                .and_then(|c| c.elsewhere(&cmd.path, &form.at()));
            at.y += elsewhere(ui, at, words, target);
            if let Some(error) = &cmd.error {
                at.y += ui.paragraph(at.x, at.y, at.w, error, ui.style(), ui.theme.red);
            }
            at.y += 14.;
            if cmd.path == "vm update" && screen.is_none() {
                at.y += crate::app::scene::card(
                    ui,
                    at,
                    words,
                    &mut self.commands.film,
                    !self.hidden && !blocked,
                );
            } else if let Some(player) = &mut self.commands.player
                && screen.is_none()
            {
                seen = player.draw(ui, &mut at, words, dark, !self.hidden && !blocked);
            }
            if crate::service::is_resource(&cmd.path) {
                service_action = super::resources::draw(
                    ui,
                    &mut at,
                    &self.session,
                    form,
                    &mut self.commands.resources,
                    &mut show_line,
                );
                return at.y + 12. - r.y;
            }
            if let Some(key) = &none {
                let text = words
                    .lang
                    .get(key)
                    .or_else(|| Words::EN.lang.get(key))
                    .unwrap_or_else(|| words.of(label::NO_CHOICES));
                at.y += ui.paragraph(at.x, at.y, at.w, text, ui.style(), ui.theme.muted);
                return at.y + 16. - r.y;
            }
            let line = ui.theme.line;
            ui.theme.line = look::raised(dark).line;
            edit = editor.fields(ui, &mut at, form, words, !running);
            ui.theme.line = line;
            if editor.bad_time() {
                return at.y + 16. - r.y;
            }
            at.y += 18.;
            at.h = body.h - (at.y - r.y) - 14.;
            let (height, clicked, copied) =
                self.commands
                    .output
                    .card(ui, at, &self.session, form, dark, &mut show_line);
            if copied {
                self.messages.push(words.copied(None), false);
            }
            run |= clicked;
            at.y += height + 8.;
            if let Some(mut issue) = state
                .run(&cmd.path)
                .filter(|r| r.line == form.line())
                .and_then(|r| self.session.command_issue(r))
            {
                if issue.details.is_none() {
                    issue.details = Some(issue.text.clone());
                }
                response = crate::app::messages::controls(ui, at, words, &issue);
                at.y += 34.;
            }
            at.y + 6. - r.y + self.foot
        });
        let follow = at_end
            && editor.focused.is_none()
            && scroll.offset >= old_offset
            && (resized || scroll.content_height() > old_height)
            && state
                .run(&cmd.path)
                .is_some_and(|run| run.line == form.line());
        if std::mem::take(&mut editor.reveal_run) || follow {
            scroll.to_bottom();
            ui.repaint();
        } else if reveal_field && let Some(field) = editor.focused {
            // Include the label and the problem below the control.
            let bottom = field.bottom() - origin - area.h;
            let top = field.y - origin;
            scroll.offset = scroll.offset.max(bottom).min(top);
            ui.repaint();
        }
        let spare = (body.h - scroll.content_height()).max(0.);
        editor.scroll = scroll;
        if let Some(action) = response {
            self.respond(ui, action);
            return;
        }
        let watched = seen.then(|| cmd.path.clone());
        if cmd.path == "vm update" {
            self.save_command_guide();
        } else if let Some(folded) = self.commands.player.as_mut().and_then(|p| p.choice.take()) {
            self.save(crate::app::menu::Preference::Fold(cmd.path.clone(), folded));
        }
        if show_line != self.preferences.command_line {
            self.save(crate::app::menu::Preference::CommandLine(show_line));
            ui.repaint();
        }
        if let Some(path) = watched {
            self.save(crate::app::menu::Preference::Watched(path));
        }
        if edit.is_some()
            && let Some(player) = &mut self.commands.player
        {
            player.pause();
        }
        if let Some((area, row)) = screen {
            self.terminal_screen(
                ui,
                area.inset(0., -spare, 0., 0.),
                None,
                &row,
                command.as_deref(),
            );
        }
        if blocked {
            return;
        }
        if back {
            self.back(ui);
            return;
        }
        if service_page {
            match service_action {
                Some(super::resources::Action::Run(line)) => self.start_line(ui, line),
                Some(super::resources::Action::Retry) => self.session.retry_resources(),
                None => {}
            }
            return;
        }
        let editor = &mut self.commands.editor;
        match edit {
            Some(Edit::Value(name, value)) => {
                self.commands.auto = false;
                editor.touched.insert(name.clone());
                if matches!(name.as_str(), "<ID>" | "--cron" | "--at") {
                    editor.controls.clear_time();
                }
                let news = self.session.set_field(&name, value);
                self.hear(news);
                ui.repaint();
            }
            Some(Edit::Folder(name)) => self.choose_folder(name),
            Some(Edit::Time(when)) => {
                let Some(form) = self.session.commands.form.as_ref() else {
                    return;
                };
                let zone = if form.value("--time-zone").is_empty() {
                    &self.session.around().time_zone
                } else {
                    form.value("--time-zone")
                }
                .to_owned();
                let zone = if zone.is_empty() { "UTC" } else { &zone };
                if let Some(form) = &mut self.session.commands.form
                    && when.put(form, zone)
                {
                    editor
                        .touched
                        .extend(["--at", "--cron", "--time-zone"].map(str::to_owned));
                    self.command_news();
                }
                ui.repaint();
            }
            None => {}
        }
        if run && fallback {
            if let Some(form) = &self.session.commands.form {
                let path = form.command.path.clone();
                let news = self.session.command_window(&path);
                self.hear(news);
            }
            return;
        }
        if run {
            self.commands.editor.dismiss_search();
            self.run_form(ui);
        }
    }
}

impl Editor {
    pub(super) fn fill(&mut self, form: &mut Form, known: &plans::Around) {
        plans::fill(form, &self.touched, known);
        if !form.check() {
            let asked = plans::asked(form);
            if form.fields().iter().any(|field| {
                field.problem.is_some() && !asked.iter().any(|a| a.field.name == field.name)
            }) {
                self.more = true;
            }
        }
        self.controls.installed = known
            .tables
            .get("image list")
            .into_iter()
            .flat_map(|t| &t.items)
            .map(|row| row.choice.value.clone())
            .collect();
    }

    pub(super) fn scroll_to_top(&mut self) {
        self.scroll.to_top();
    }
    pub(super) fn bad_time(&self) -> bool {
        self.controls.invalid
    }
    pub(super) fn dismiss_search(&mut self) -> bool {
        self.controls.search.dismiss()
    }

    pub(super) fn show_problem(&mut self, ui: &mut Ui, form: &Form) {
        let invalid = |f: &&Field| f.problem.is_some() || f.loading;
        if form.fields().iter().any(|f| {
            f.problem.is_some() && !plans::asked(form).iter().any(|a| a.field.name == f.name)
        }) {
            self.more = true;
        }
        if let Some(field) = form.fields().iter().find(invalid) {
            self.first_problem = Some(field_id(&field.name));
        } else {
            self.scroll.to_top();
        }
        ui.focus(None);
        ui.repaint();
    }

    fn options(&mut self, ui: &mut Ui, at: &mut Rect, words: Words, form: &Form, count: usize) {
        let id = Id::of("command-options");
        let label = format!(
            "{} {}",
            words.more_options(count),
            if self.more { "▾" } else { "▸" }
        );
        let button = at
            .with_h(28.)
            .with_w(look::button_width(ui, &label))
            .translate(-12., 8.);
        if look::button(ui, id, button, &label, Kind::Quiet, true) {
            self.more = !self.more;
            ui.repaint();
        }
        let text = plans::summed(form)
            .into_iter()
            .map(|(f, value)| format!("{} {value}", plans::summary_label(f, words)))
            .collect::<Vec<_>>()
            .join("  ·  ");
        if !text.is_empty() {
            ui.tooltip(id, button, &text);
        }
        at.y += 44.;
    }

    fn fields(
        &mut self,
        ui: &mut Ui,
        at: &mut Rect,
        form: &Form,
        words: Words,
        enabled: bool,
    ) -> Option<Edit> {
        let mut edit = None;
        for field in form.fields() {
            if let Some(rule) = field.size_rule(&form.command.path) {
                self.numbers.entry(field.name.clone()).or_insert_with(|| {
                    (
                        rule,
                        crate::app::numbers::Number::new(
                            field_id(&field.name),
                            field.value.parse().ok(),
                            rule,
                            words,
                        ),
                    )
                });
            }
        }
        let asked = plans::asked(form);
        for ask in &asked {
            edit = self
                .field(ui, at, ask.field, Some((*ask, form)), words, enabled)
                .or(edit);
        }
        let others: Vec<_> = form
            .fields()
            .iter()
            .filter(|field| !asked.iter().any(|a| a.field.name == field.name))
            .collect();
        if !others.is_empty() {
            self.options(ui, at, words, form, others.len());
            if self.more {
                for field in others {
                    edit = self.field(ui, at, field, None, words, enabled).or(edit);
                }
            }
        }
        edit
    }

    fn field(
        &mut self,
        ui: &mut Ui,
        at: &mut Rect,
        field: &Field,
        ask: Option<(Asked<'_>, &Form)>,
        words: Words,
        enabled: bool,
    ) -> Option<Edit> {
        let t = ui.theme;
        let id = field_id(&field.name);
        if self.first_problem == Some(id) {
            self.first_problem = None;
            ui.focus(Some(id));
        }
        let mut area = at.with_h(32.).translate(0., 4.);
        let label = if self.numbers.contains_key(&field.name) {
            plans::summary_label(field, words)
        } else {
            ask.map_or_else(|| field.label(words), |(a, _)| a.label(words))
        };
        if ui.bounds().w >= 640. {
            let left = area.cut_left(124.);
            area.cut_left(8.);
            if !field.kind.flag() {
                ui.label(left, label, ui.style(), t.ink2);
            }
        } else if !field.kind.flag() {
            ui.label(area.with_h(22.), label, ui.style(), t.ink2);
            area.y += 22.;
        }
        if let Some((rule, number)) = self.numbers.get_mut(&field.name) {
            if !ui.has_focus(id)
                && crate::sizes::argument(number.input.content(), number.value(*rule, words))
                    != field.value
            {
                *number =
                    crate::app::numbers::Number::new(id, field.value.parse().ok(), *rule, words);
            }
            let (n, edited) = number.show(ui, area, *rule, words, None, enabled);
            let end = area.bottom() + 8.;
            if ui.has_focus(id) {
                self.focused = Some(at.with_h(end - at.y));
            }
            at.y = end;
            if !edited {
                return None;
            }
            let value = crate::sizes::argument(number.input.content(), n);
            return (field.value != value).then(|| Edit::Value(field.name.clone(), value));
        }
        let problem = field.problem.filter(|_| !field.loading);
        if let Some(problem) = problem {
            ui.theme.line = t.red;
            ui.theme.accent = t.red;
            ui.tooltip(id, area, words.of(problem));
        }
        let edit = match ask {
            Some((a, _))
                if (a.control == Control::Cards && !field.choices.is_empty())
                    || a.control == Control::Chips =>
            {
                self.controls
                    .pick(ui, &mut area, a, words, enabled)
                    .map(|value| Edit::Value(field.name.clone(), value))
            }
            Some((a, form)) if a.control == Control::When => self
                .controls
                .when(ui, &mut area, form, words, enabled)
                .map(Edit::Time),
            Some((a, _)) if a.control == Control::Search => {
                let entry = self
                    .inputs
                    .entry(field.name.clone())
                    .or_insert_with(|| crate::app::inside::input(id, ""));
                let picker = &mut self.controls.search;
                if picker.highlighted().is_none() && entry.content() != field.value {
                    entry.set_content(&field.value);
                }
                let changed = text_field(ui, entry, area, Some(Icon::Search.id()), enabled);
                if changed {
                    picker.changed(entry.content());
                }
                let rows = crate::images::suggest(
                    entry.content(),
                    crate::images::Place::Sandbox,
                    &self.controls.installed,
                    &[words.lang.tag()],
                );
                let extra = picker.reserve(rows.len(), ui.bounds().h - 360.);
                let picked = picker.rows(ui, entry, area, &rows, words, false);
                area.h += extra + if extra > 0. { 8. } else { 0. };
                let candidate = picked
                    .or_else(|| picker.highlighted())
                    .and_then(|i| rows.get(i));
                let value = candidate.map_or(entry.content(), |row| row.value.as_str());
                (changed || value != field.value)
                    .then(|| Edit::Value(field.name.clone(), value.into()))
            }
            _ => self.control(ui, &mut area, field, words, enabled),
        };
        ui.theme = t;
        let small = ui.style().with_size(12.).line_height(17.);
        let mut y = area.bottom();
        for (text, ink) in [
            (problem.map(|p| words.of(p)).unwrap_or_default(), t.red),
            (field.error.as_deref().unwrap_or_default(), t.red),
            (if ask.is_none() { field.help(words) } else { "" }, t.muted),
        ] {
            if !text.is_empty() {
                y += 3.;
                y += ui.paragraph(area.x, y, area.w, text, small, ink) + 4.;
            }
        }
        if ui.has_focus(id) {
            self.focused = Some(at.with_h(y + 4. - at.y));
        }
        at.y = y + 4.;
        edit
    }

    fn control(
        &mut self,
        ui: &mut Ui,
        area: &mut Rect,
        field: &Field,
        words: Words,
        enabled: bool,
    ) -> Option<Edit> {
        let id = field_id(&field.name);
        let change = |value| Edit::Value(field.name.clone(), value);
        if field.kind.flag() {
            let mut checked = !field.value.is_empty();
            return checkbox(
                ui,
                id,
                *area,
                Some(&mut checked),
                field.label(words),
                enabled,
            )
            .then(|| {
                change(if checked {
                    "true".into()
                } else {
                    String::new()
                })
            });
        }
        let mut input = *area;
        let default = field.default.as_deref().unwrap_or_default();
        if field.kind == Value::Folder {
            let label = words.t("word.choose");
            let width = look::button_width(ui, label);
            if look::button(
                ui,
                id.with("choose"),
                input.cut_right(width),
                label,
                Kind::Soft,
                enabled,
            ) {
                return Some(Edit::Folder(field.name.clone()));
            }
            input.cut_right(8.);
        }
        let choice = !field.choices.is_empty() || field.kind.list().is_some();
        let editable = field.kind == Value::VmOrText;
        if field.loading || (choice && field.error.is_none() && !editable) {
            let t = ui.theme;
            let open = ui.popup_open(id);
            let border = if open || ui.has_focus(id) {
                t.accent
            } else {
                t.line
            };
            ui.p.bordered(
                input,
                7.,
                t.surface,
                if ui.has_focus(id) { 1.5 } else { 1. },
                border,
            );
            let value = field.shown();
            let (text, ink) = if field.loading {
                (words.of(label::LOADING), t.muted)
            } else if !value.is_empty() {
                (value.as_str(), t.ink)
            } else if field.choices.is_empty() && field.required {
                (words.of(label::NO_CHOICES), t.muted)
            } else {
                (default, t.muted)
            };
            let mut label = input.inset(10., 0., 30., 0.);
            choice_mark(ui, &mut label, &self.controls, field, &field.value);
            ui.label(label, text, ui.style(), ink);
            let arrow = input.with_w(14.).translate(input.w - 24., 0.).center_v(14.);
            ui.p.icon(Icon::Down.id(), arrow, t.muted);
            if !enabled || field.loading {
                return None;
            }
            return self
                .choices
                .show(ui, id, input, input, field, &self.controls)
                .map(change);
        }
        if editable && !field.choices.is_empty() {
            let button = input.cut_right(32.);
            ui.p.icon(Icon::Down.id(), button.center(14., 14.), ui.theme.muted);
            if enabled
                && let Some(value) =
                    self.choices
                        .show(ui, id.with("choose"), button, *area, field, &self.controls)
            {
                return Some(change(value));
            }
        }
        if field.kind == Value::Number {
            input.w = input.w.min(180.);
        }
        let multiline = matches!(field.kind, Value::List | Value::Words);
        if multiline {
            area.h = 73.;
            input.h = area.h;
        }
        let entry = self.inputs.entry(field.name.clone()).or_insert_with(|| {
            let mut style = ui.style();
            if multiline
                || field.kind == Value::Folder
                || field.name.contains("PATH")
                || field.name == "<REFERENCE>"
            {
                style = style.mono();
            }
            let field = TextInput::new(id, default, style, ui.theme.ink);
            if multiline { field.multiline() } else { field }
        });
        // The CLI takes shell words as a single argument string.
        let value = |text: &str| {
            if field.kind == Value::Words {
                text.replace('\n', " ")
            } else {
                text.to_owned()
            }
        };
        if value(entry.content()) != field.value {
            entry.set_content(&field.value);
        }
        text_field(ui, entry, input, None, enabled).then(|| change(value(entry.content())))
    }
}

#[derive(Default)]
struct Choices {
    cursor: usize,
    scroll: ScrollState,
}

fn choice_mark(ui: &mut Ui, line: &mut Rect, controls: &Controls, field: &Field, value: &str) {
    if let Some((art, on)) = controls
        .marks
        .get(&field.kind)
        .and_then(|marks| marks.get(value))
    {
        art.paint(
            ui,
            line.cut_left(23.).with_w(16.).center_v(16.),
            ui.theme.surface,
            *on,
        );
    }
}

impl Choices {
    fn show(
        &mut self,
        ui: &mut Ui,
        id: Id,
        button: Rect,
        at: Rect,
        field: &Field,
        controls: &Controls,
    ) -> Option<String> {
        let default = field.default.as_deref().unwrap_or_default();
        const ROW: f32 = 28.;
        ui.p.hitbox(button, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Activate, button, 7.);
        let open = ui.popup_open(id);
        if ui.clicked(id)
            || (!open && (ui.key_for(id, NamedKey::ArrowDown) || ui.key_for(id, NamedKey::ArrowUp)))
        {
            ui.focus(Some(id));
            ui.open_popup((!open).then_some(id));
            self.cursor = field
                .choices
                .iter()
                .position(|c| c.value == field.value)
                .map_or(0, |i| i + 1);
            self.scroll = ScrollState::default();
            return None;
        }
        if !open {
            return None;
        }
        if ui.p.current_clip().intersect(&at).h < at.h / 2. {
            ui.open_popup(None);
            return None;
        }
        let rows = field.choices.len() + 1;
        self.cursor = self.cursor.min(rows - 1);
        let was = self.cursor;
        if ui.key_for(id, NamedKey::ArrowDown) {
            self.cursor = (self.cursor + 1) % rows;
        } else if ui.key_for(id, NamedKey::ArrowUp) {
            self.cursor = (self.cursor + rows - 1) % rows;
        } else if ui.key_for(id, NamedKey::Home) {
            self.cursor = 0;
        } else if ui.key_for(id, NamedKey::End) {
            self.cursor = rows - 1;
        }
        let below = ui.bounds().bottom() - at.bottom() - 12.;
        let above = at.y - 12.;
        let h = (rows as f32 * ROW + 8.).min(288.).min(below.max(above));
        let y = if h <= below {
            at.bottom() + 4.
        } else {
            at.y - 4. - h
        };
        let paper = Rect::new(at.x, y, at.w, h);
        let mut picked = ui.key_for(id, NamedKey::Enter) || ui.key_for(id, NamedKey::Space);
        let t = ui.theme;
        ui.on_layer(layer::POPUP, |ui| {
            ui.p.shadow(paper, 9., 14., t.shadow);
            ui.p.bordered(paper, 9., t.surface, 1., t.line);
            ui.p.hitbox(paper, id.with("menu"), CursorIcon::Default);
            ui.popup_hitbox(id.with("menu"));
            let viewport = paper.pad(4., 4.);
            let first = self.scroll.content_height() == 0.;
            scroll_view(
                ui,
                id.with("choices"),
                viewport,
                &mut self.scroll,
                |ui, r| {
                    for i in 0..rows {
                        let row = r.with_h(ROW).translate(0., i as f32 * ROW);
                        if row.intersect(&viewport).h <= 0. {
                            continue;
                        }
                        let key = id.with(i);
                        if self.cursor == i || ui.hovered(key) {
                            ui.p.rounded(row, 6., t.hover);
                        }
                        let text = if i == 0 {
                            if default.is_empty() {
                                "—".to_owned()
                            } else {
                                default.to_owned()
                            }
                        } else {
                            field.choices[i - 1].shown()
                        };
                        let mut line = row.pad(10., 0.);
                        if i > 0 {
                            choice_mark(
                                ui,
                                &mut line,
                                controls,
                                field,
                                &field.choices[i - 1].value,
                            );
                        }
                        ui.label(
                            line,
                            &text,
                            ui.style(),
                            if i == 0 { t.muted } else { t.ink },
                        );
                        ui.p.hitbox(row, key, CursorIcon::Pointer);
                        ui.popup_hitbox(key);
                        if ui.clicked(key) {
                            self.cursor = i;
                            picked = true;
                        }
                    }
                    rows as f32 * ROW
                },
            );
            if first || self.cursor != was {
                let start = self.cursor as f32 * ROW;
                self.scroll.offset = self.scroll.offset.min(start).max(start + ROW - viewport.h);
                ui.repaint();
            }
        });
        if !picked {
            return None;
        }
        ui.open_popup(None);
        Some(if self.cursor == 0 {
            String::new()
        } else {
            field.choices[self.cursor - 1].value.clone()
        })
    }
}
