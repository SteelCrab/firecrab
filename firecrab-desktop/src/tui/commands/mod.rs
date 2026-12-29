//! Command search, management lists, forms and their output.

mod draw;
mod fields;
mod film;
mod group;
mod output;
mod panel;
mod popup;
mod resources;
mod updater;

use std::time::{Duration, Instant};

use ratatui::crossterm::event::KeyCode::{self, *};

use crate::commands::{At, Command, Form, Group, Item, Kind, Line, News, Table};
use crate::host::Trouble;
use crate::session::{Run, Session};

use super::form::Edit;
use super::{Dialog, Effect, Tui};

use fields::Fields;
use output::Scroll;

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum View {
    #[default]
    Groups,
    List,
    Find,
    Form,
    Output,
}

#[derive(Default)]
pub(super) struct Page {
    pub open: bool,
    pub active: bool,
    view: View,
    group: usize,
    row: usize,
    expanded: bool,
    notes: Option<usize>,
    pub(super) edition: usize,
    pub(super) update_top: usize,
    update_notes: bool,
    search: Edit,
    found: usize,
    before_search: Option<Form>,
    fields: Fields,
    resources: Option<resources::Editor>,
    film: Option<film::Player>,
    touched: std::collections::BTreeSet<String>,
    auto: bool,
    output: Scroll,
    clicked: Option<(usize, Instant)>,
    // The session owns the output. Keep the inputs until the command finishes.
    running: Vec<Form>,
}

#[derive(Clone, Copy)]
pub(super) enum Target {
    Film(film::Control),
    Group(usize),
    Row(usize),
    Menu(usize),
    Create,
    Panel(char),
    Result(usize),
    Field(usize),
    Image(usize),
    Option(usize, usize),
    Item(usize),
    Choice(usize),
    Run,
    Output,
}

pub(super) enum Popup {
    Item(Box<Item>, usize),
    Pick(Edit, usize),
    Confirm(Line, String),
    Quit(String),
}

pub(super) fn moved(key: KeyCode, at: usize, count: usize) -> usize {
    let last = count.saturating_sub(1);
    match key {
        Home => 0,
        End => last,
        Up => at.saturating_sub(1),
        Down => (at + 1).min(last),
        PageUp => at.saturating_sub(8),
        PageDown => at.saturating_add(8).min(last),
        _ => at.min(last),
    }
}

fn primary(group: &Group) -> Option<&Command> {
    group.commands.iter().find(|cmd| {
        matches!(
            cmd.path.split_whitespace().next_back(),
            Some("create" | "add" | "import")
        )
    })
}

impl Page {
    fn group<'a>(&self, session: &'a Session) -> Option<&'a Group> {
        session.commands.catalog()?.groups.get(self.group)
    }

    fn table<'a>(&self, session: &'a Session) -> Option<&'a Result<Table, String>> {
        session.commands.tables.get(self.group(session)?.list()?)
    }

    fn list_issue(&self, session: &Session) -> Option<crate::cli::Issue> {
        let error = if let Some(Err(error)) = &session.commands.catalog {
            error
        } else if self.view == View::List && self.row == 0 {
            self.table(session)?.as_ref().err()?
        } else {
            return None;
        };
        Some(crate::cli::explain(error, session.words, None))
    }

    fn rows(&self, session: &Session) -> usize {
        match self.table(session) {
            Some(Ok(table)) => table.items.len(),
            Some(Err(_)) => 1,
            None => 0,
        }
    }

    fn found(&self, session: &Session) -> Vec<crate::commands::search::Hit> {
        let vms = session.snapshot().map_or(&[][..], |s| s.vms.as_slice());
        session
            .commands
            .catalog()
            .map(|c| {
                c.search(
                    session.words,
                    &self.search.text,
                    vms,
                    &session.commands.recent,
                )
            })
            .unwrap_or_default()
    }

    fn run<'a>(&self, session: &'a Session) -> Option<&'a Run> {
        let form = session.commands.form.as_ref()?;
        session.commands.run(&form.command.path)
    }
}

impl Tui {
    pub(super) fn quit(&mut self) -> Effect {
        if let Some(text) = self.session.unfinished() {
            self.show(Dialog::Command(Popup::Quit(text)));
            return Effect::Redraw;
        }
        self.close_dialog();
        Effect::Quit
    }

    pub(super) fn switch_tab(&mut self, back: bool) {
        self.pause_film();
        self.session.choose_next(back);
        if let Some(vm) = self.session.chosen() {
            self.open_link(super::sidebar::Link::Sandbox(vm.id.clone()));
        }
    }

    pub(super) fn in_list(&self) -> bool {
        self.cmd.view == View::List
    }

    pub(super) fn manage(&mut self, key: &str) {
        self.pause_film();
        if key == "kernel" {
            self.open_kernels();
            return;
        }
        if key == "image" {
            self.open_images();
            return;
        }
        let Some(index) = self
            .session
            .commands
            .catalog()
            .and_then(|c| c.groups.iter().position(|g| g.key == key))
        else {
            return;
        };
        self.cmd.active = true;
        self.cmd.open = true;
        self.cmd.group = index;
        self.cmd.view = View::List;
        self.nav.manage(key);
        self.session.open_panel(key);
        self.cmd.notes = None;
        self.load_group();
    }

    pub(super) fn open_commands(&mut self) {
        if matches!(
            self.session.state(),
            Some(Err(Trouble::NoCommand | Trouble::Setup(_)))
        ) {
            return;
        }
        self.message = None;
        self.cmd.active = true;
        self.bar.focus = None;
        self.cmd.open = true;
        self.find();
        self.catalog_loaded();
    }

    pub(super) fn close_commands(&mut self) {
        if self.nav.close_search() {
            if let crate::nav::Page::Manage(key) = self.nav.page().clone()
                && self
                    .session
                    .commands
                    .catalog()
                    .is_some_and(|c| c.group(&key).is_some())
            {
                self.manage(&key);
                return;
            }
            if matches!(self.nav.page(), crate::nav::Page::Command { .. })
                && let Some(form) = self.cmd.before_search.take()
            {
                self.prepare_form(&form);
                self.cmd.auto = false;
                self.cmd.view = View::Form;
                self.session.open_form(form);
                self.fill_form();
                return;
            }
        } else {
            self.nav.back();
        }
        self.clear_commands();
    }

    fn clear_commands(&mut self) {
        self.cmd = Page {
            running: std::mem::take(&mut self.cmd.running),
            ..Page::default()
        };
        self.session.commands.form = None;
        if matches!(self.dialog, Some(Dialog::Command(_))) {
            self.close_dialog();
        }
    }

    fn catalog(&mut self) {
        self.session.commands.catalog = None;
        self.session.load_catalog();
        self.catalog_loaded();
    }

    pub(super) fn catalog_loaded(&mut self) {
        if self.cmd.open
            && let Some(catalog) = self.session.commands.catalog()
        {
            self.cmd.group = self.cmd.group.min(catalog.groups.len().saturating_sub(1));
            self.load_group();
        }
    }

    fn load_group(&mut self) {
        self.cmd.row = 0;
        self.cmd.expanded = false;
        self.cmd.clicked = None;
        if let Some(path) = self
            .cmd
            .group(&self.session)
            .and_then(Group::list)
            .map(str::to_owned)
        {
            self.session.load_table(&path, At::default());
        }
    }

    pub(super) fn hear_commands(&mut self) {
        for News::Ended { path, text, failed } in self.session.commands.news() {
            self.cmd.running.retain(|form| form.command.path != path);
            if self.resource_open() && crate::service::is_resource(&path) {
                if !failed {
                    self.cmd.resources = None;
                }
                continue;
            }
            let visible = self.cmd.active
                && self.cmd.view == View::Output
                && self
                    .cmd
                    .run(&self.session)
                    .is_some_and(|run| run.line.path == path);
            let changed = self.session.commands.run(&path).is_some_and(Run::changed);
            if visible && changed {
                self.back_from_form();
            }
            if !visible || changed {
                if let Some(issue) = self
                    .session
                    .commands
                    .run(&path)
                    .and_then(|r| self.session.command_issue(r))
                {
                    self.issue(issue, true);
                } else {
                    self.say(text, failed);
                }
            }
        }
    }

    pub(super) fn command_editing(&self) -> bool {
        if matches!(self.dialog, Some(Dialog::Command(Popup::Pick(..)))) {
            return true;
        }
        if self.dialog.is_some() || !self.cmd.active {
            return false;
        }
        if self.resource_open() {
            return matches!(&self.session.around().service, Some(Ok(a)) if self.can_edit_resources(a))
                && !self.film_focus()
                && self
                    .cmd
                    .resources
                    .as_ref()
                    .is_some_and(|e| (1..=3).contains(&e.row));
        }
        self.cmd.view == View::Find
            || (self.cmd.view == View::Form && !self.film_focus() && self.editing_value())
    }

    pub(super) fn in_form(&self) -> bool {
        self.cmd.active && self.cmd.view == View::Form
    }

    pub(super) fn find(&mut self) {
        self.pause_film();
        if matches!(self.nav.page(), crate::nav::Page::Command { .. })
            && self.nav.origin() != Some(&crate::nav::Page::Search)
        {
            self.cmd.before_search = self.session.commands.form.clone();
        }
        self.nav.search();
        self.cmd.view = View::Find;
        self.cmd.auto = false;
        self.cmd.search = Edit::default();
        self.cmd.found = 0;
    }

    pub(super) fn command_key(&mut self, key: KeyCode) -> Option<Effect> {
        if self.on_updates() && !matches!(key, Tab | BackTab | Char('?' | '/' | 'q' | 'n')) {
            self.update_key(key);
            return Some(Effect::Redraw);
        }
        if matches!(key, Char('d' | 'u'))
            && let Some(issue) = self.cmd.list_issue(&self.session)
            && (key == Char('d') && issue.details.is_some()
                || key == Char('u') && issue.repair.is_some())
        {
            self.issue(issue, true);
            return self.error_key(key);
        }
        if key == F(7) && matches!(self.cmd.view, View::Form | View::Output) {
            self.hints
                .store_mut()
                .change(|s| s.command_line = !s.command_line);
            return Some(Effect::Redraw);
        }
        if self.film_focus() && !matches!(key, Tab | BackTab) {
            self.cmd.film.as_mut()?.key(key);
            return Some(Effect::Redraw);
        }
        if self.resource_open() {
            if let Some(player) = &mut self.cmd.film {
                player.focus = false;
            }
            return self.resource_key(key);
        }
        if key == Char('?') {
            self.show(Dialog::Help);
        } else if key == Char('/') && !self.typing_path() {
            self.find();
        } else if key == Char('q') && !self.command_editing() {
            return Some(self.quit());
        } else if matches!(key, Tab | BackTab) && self.cmd.view != View::Form {
            self.switch_tab(key == BackTab);
        } else if key == Char('n') && !self.command_editing() && self.session.snapshot().is_some() {
            self.new_form(Default::default());
        } else {
            match self.cmd.view {
                View::Groups => self.groups_key(key),
                View::List => {
                    if self.cmd.notes.is_none()
                        && let Char(k) = key
                        && let Some(effect) = self.panel_action(k)
                    {
                        return Some(effect);
                    }
                    if key == Char('c') {
                        self.toggle_chat();
                    } else {
                        self.list_key(key)
                    }
                }
                View::Find => self.find_key(key),
                View::Form => return self.form_key(key),
                View::Output => return self.output_key(key),
            }
        }
        Some(Effect::Redraw)
    }

    fn groups_key(&mut self, key: KeyCode) {
        match key {
            Esc => self.close_commands(),
            Left => self.focus_sidebar(),
            Enter | Right
                if self
                    .session
                    .commands
                    .catalog
                    .as_ref()
                    .is_some_and(Result::is_err) =>
            {
                self.catalog()
            }
            Enter | Right => {
                if let Some(group) = self.cmd.group(&self.session) {
                    self.manage(group.key);
                } else if let Some(catalog) = self.session.commands.catalog() {
                    use super::sidebar::Link;
                    let link = match self.cmd.group.saturating_sub(catalog.groups.len()) {
                        0 => Link::Containers,
                        1 => Link::Apps,
                        i => {
                            let Some(page) = super::chat::Page::ALL.get(i - 2) else {
                                return;
                            };
                            Link::Ai(*page)
                        }
                    };
                    self.open_link(link);
                }
            }
            _ => {
                let count = self
                    .session
                    .commands
                    .catalog()
                    .map_or(0, |c| c.groups.len() + 2 + super::chat::Page::ALL.len());
                let group = moved(key, self.cmd.group, count);
                if self.cmd.group != group {
                    self.cmd.group = group;
                    self.load_group();
                }
            }
        }
    }

    fn list_key(&mut self, key: KeyCode) {
        if let Some(top) = self.cmd.notes.as_mut() {
            match key {
                Up => *top = top.saturating_sub(1),
                Down => *top = top.saturating_add(1),
                PageDown => *top = top.saturating_add(10),
                PageUp => *top = top.saturating_sub(10),
                Home => *top = 0,
                End => *top = usize::MAX,
                Char('d') | Esc | Enter => self.cmd.notes = None,
                _ => {}
            }
            return;
        }
        let Some(group) = self.cmd.group(&self.session) else {
            self.cmd.view = View::Groups;
            return;
        };
        let rows = self.cmd.rows(&self.session);
        let first = rows + usize::from(rows > 0);
        let count = first
            + if rows == 0 || self.cmd.expanded {
                group.commands.len()
            } else {
                0
            };
        self.cmd.row = moved(key, self.cmd.row, count);
        match key {
            Esc | Left => {
                self.focus_sidebar();
            }
            Char(' ') => {
                if let Some(scene) = &mut self.scene {
                    scene.toggle_pause();
                }
            }
            Char(n @ '1'..='9') => {
                if let Some(scene) = &mut self.scene {
                    scene.seek(n as usize - '1' as usize);
                }
            }
            Enter if rows > 0 && self.cmd.row == rows => self.cmd.expanded = !self.cmd.expanded,
            Enter if self.cmd.row < rows => match self.cmd.table(&self.session) {
                Some(Err(_)) => self.load_group(),
                Some(Ok(table)) => {
                    let item = table.items[self.cmd.row].clone();
                    self.show(Dialog::Command(Popup::Item(Box::new(item), 0)));
                }
                None => {}
            },
            Enter => {
                if let Some(command) = group.commands.get(self.cmd.row - first) {
                    self.open_command(Form::new(command));
                }
            }
            _ => {}
        }
    }

    fn find_key(&mut self, key: KeyCode) {
        if key == Esc {
            if self.cmd.search.text.is_empty() {
                self.close_commands();
            } else {
                self.cmd.search = Edit::default();
                self.cmd.found = 0;
            }
        } else if key == End && self.cmd.search.text.is_empty() {
            self.cmd.found = self.cmd.found(&self.session).len().saturating_sub(1);
        } else if self.cmd.search.key(key) {
            self.cmd.found = 0;
        } else {
            let results = self.cmd.found(&self.session);
            let chats = self
                .session
                .ai
                .as_ref()
                .map(|d| d.find(&self.cmd.search.text, 40))
                .unwrap_or_default();
            self.cmd.found = moved(key, self.cmd.found, results.len() + chats.len());
            if key == Enter
                && self.cmd.found >= results.len()
                && let Some(hit) = chats.get(self.cmd.found - results.len())
            {
                self.open_chat(&hit.head.vm, Some(hit.head.chat.clone()));
                return;
            }
            if key == Enter
                && let Some(hit) = results.get(self.cmd.found)
            {
                use super::chat::Page as Ai;
                use super::sidebar::Link;
                use crate::commands::search::Target as To;
                match &hit.target {
                    To::Page("commands") => {
                        self.cmd.view = View::Groups;
                        self.load_group();
                    }
                    To::Page("sandbox.new") => self.new_form(Default::default()),
                    To::Page("ai.new_chat") => {
                        if let Some(vm) = self.session.chosen() {
                            self.open_chat(&vm.id.clone(), None);
                        } else {
                            self.new_form(Default::default());
                        }
                    }
                    To::Page("containers") => self.open_link(Link::Containers),
                    To::Page("apps") => self.open_link(Link::Apps),
                    To::Page(key) => {
                        if let Some(page) = Ai::ALL.into_iter().find(|p| p.key() == *key) {
                            self.open_link(Link::Ai(page));
                        } else {
                            self.open_link(Link::Group(key));
                        }
                    }
                    To::Sandbox(id) => self.open_link(Link::Sandbox(id.clone())),
                    To::Command(path) => {
                        if let Some(command) = self
                            .session
                            .commands
                            .catalog()
                            .and_then(|c| c.command(path))
                        {
                            self.open_command(Form::new(command));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn open_boot_log(&mut self, id: &str) {
        self.open_console(id, false);
    }

    pub(in crate::tui) fn open_console(&mut self, id: &str, refused: bool) {
        if let Some(form) = self.session.console_log(id, refused) {
            self.cmd.active = true;
            self.cmd.open = true;
            self.open_command(form);
        }
    }

    fn prepare_form(&mut self, form: &Form) {
        self.cmd.touched = form
            .fields()
            .iter()
            .filter(|f| !f.value.is_empty())
            .map(|f| f.name.clone())
            .collect();
        let store = self.hints.store();
        let open = !self.remote
            && store.get().films
            && !store.get().seen_films.contains(&form.command.path);
        let mut player = film::Player::new(form, self.words, open, self.reduced);
        self.cmd.resources = None;
        if crate::service::is_resource(&form.command.path) || store.get().folded(&form.command.path)
        {
            player.open = false;
            player.pause();
        } else if store.get().open_films.contains(&form.command.path) {
            player.open = true;
        }
        self.cmd.film = Some(player);
        self.cmd.fields = Fields::default();
        if form.first().is_empty() && !form.more().is_empty() {
            self.cmd.fields.at = 1;
        }
        self.cmd.output = Scroll::default();
    }

    fn open_command(&mut self, form: Form) {
        self.nav.command(form.command.path.clone());
        self.prepare_form(&form);
        if let Some(running) = self
            .cmd
            .running
            .iter()
            .find(|f| f.command.path == form.command.path)
        {
            self.cmd.auto = false;
            self.cmd.view = View::Output;
            self.session.open_form(running.clone());
            return;
        }
        self.cmd.auto = form.command.kind == Kind::Read && !form.needs_terminal();
        self.cmd.view = View::Form;
        self.session.open_form(form);
        self.fill_form();
        if let Some(form) = self.session.commands.form.as_ref()
            && !self.cmd.fields.expanded
            && crate::plans::asked(form).is_empty()
        {
            self.cmd.fields.at = self.cmd.fields.rows(form).len().saturating_sub(1);
        }
        self.read_ready();
    }

    pub(super) fn fill_form(&mut self) {
        if !self.in_form() || self.cmd.run(&self.session).is_some_and(Run::running) {
            return;
        }
        if let Some(mut form) = self.session.commands.form.take() {
            let old = self.cmd.fields.selected(&form);
            crate::plans::fill(&mut form, &self.cmd.touched, self.session.around());
            self.cmd.fields.ready = form.check();
            if !self.cmd.fields.attempted {
                for field in &mut form.command.fields {
                    if !self.cmd.touched.contains(&field.name) {
                        field.problem = None;
                    }
                }
            }
            let rows = self.cmd.fields.rows(&form);
            if let Some(index) = rows.iter().position(|r| *r == old) {
                self.cmd.fields.at = index;
            } else if self.cmd.fields.at >= rows.len() {
                self.cmd.fields.focus(0);
            }
            self.cmd.fields.first_problem(&form, true);
            self.session.commands.form = Some(form);
        }
    }

    pub(super) fn read_ready(&mut self) {
        if !self.cmd.auto {
            return;
        }
        let Some(form) = self.session.commands.form.as_ref() else {
            return;
        };
        if form.fields().iter().any(|f| f.loading) {
            return;
        }
        self.cmd.auto = false;
        if crate::plans::none(form).is_some() {
            return;
        }
        if !form.needs_terminal() && form.warning(self.words).is_none() && form.clone().check() {
            self.start_command(form.line());
        }
    }

    fn back_from_form(&mut self) {
        self.pause_film();
        self.cmd.auto = false;
        self.nav.back();
        match self.nav.page() {
            crate::nav::Page::Search => self.cmd.view = View::Find,
            crate::nav::Page::Manage(_) => self.cmd.view = View::List,
            _ => self.clear_commands(),
        }
    }

    pub(super) fn submit(&mut self) -> Option<Effect> {
        if self.cmd.run(&self.session).is_some_and(Run::running) {
            self.cmd.view = View::Output;
            return Some(Effect::Redraw);
        }
        self.cmd.fields.complete = false;
        if !self.cmd.fields.images.is_empty() {
            self.select_image(self.cmd.fields.selected);
        }
        let form = self.session.commands.form.as_mut()?;
        if crate::plans::none(form).is_some() {
            return Some(Effect::Redraw);
        }
        self.cmd.fields.attempted = true;
        if !form.check() {
            self.cmd.fields.first_problem(form, false);
            return Some(Effect::Redraw);
        }
        let line = form.line();
        if let Some(warning) = form.warning(self.words) {
            self.show(Dialog::Command(Popup::Confirm(line, warning)));
            return Some(Effect::Redraw);
        }
        self.start_command(line)
    }

    fn start_command(&mut self, line: Line) -> Option<Effect> {
        if self
            .session
            .commands
            .run(&line.path)
            .is_some_and(Run::running)
        {
            self.cmd.view = View::Output;
            return Some(Effect::Redraw);
        }
        let app_update = line.app_update();
        let terminal = line.needs_terminal();
        if terminal && !app_update && self.opening.is_some() {
            return None;
        }
        let news = match self.session.try_run(line) {
            Ok(news) => news,
            Err(text) => {
                self.say(text.into(), true);
                return Some(Effect::Redraw);
            }
        };
        if app_update {
            self.manage("update");
            return Some(Effect::Redraw);
        }
        if terminal {
            self.hear(news);
            return self.foreground_command().or(Some(Effect::Redraw));
        }
        self.cmd.view = View::Output;
        self.cmd.output = Scroll::default();
        if let Some(form) = self.session.commands.form.as_ref() {
            self.cmd.running.push(form.clone());
        }
        self.hear(news);
        self.hear_commands();
        Some(Effect::Redraw)
    }

    pub(super) fn popup_key(&mut self, key: KeyCode) -> Option<Effect> {
        let Some(Dialog::Command(mut popup)) = self.dialog.take() else {
            return None;
        };
        if key == Esc {
            return Some(Effect::Redraw);
        }
        match &mut popup {
            Popup::Quit(_) if key == Char('y') => return Some(Effect::Quit),
            Popup::Confirm(line, _) if key == Char('y') => return self.start_command(line.clone()),
            Popup::Quit(_) | Popup::Confirm(..) if key == Enter => return Some(Effect::Redraw),
            Popup::Item(item, at) => {
                let menu = self.cmd.group(&self.session)?.menu(item);
                *at = moved(key, *at, menu.len());
                if key == Enter
                    && let Some(command) = menu.get(*at)
                {
                    self.open_command(Form::with(command, item));
                    return Some(Effect::Redraw);
                }
            }
            Popup::Pick(search, at) => {
                if self.pick_key(search, at, key) {
                    return Some(Effect::Redraw);
                }
            }
            _ => self.scroll = moved(key, self.scroll, usize::MAX),
        }
        self.dialog = Some(Dialog::Command(popup));
        Some(Effect::Redraw)
    }

    pub(super) fn command_click(&mut self, target: Target) -> Option<Effect> {
        if !matches!(target, Target::Film(_))
            && let Some(f) = &mut self.cmd.film
        {
            f.focus = false;
        }
        match target {
            Target::Film(control) => self.cmd.film.as_mut()?.activate(control),
            Target::Panel(k) => return self.panel_action(k),
            Target::Group(group) => {
                let key = self.session.commands.catalog()?.groups.get(group)?.key;
                self.manage(key);
            }
            Target::Row(row) | Target::Menu(row) => {
                let twice = self.cmd.clicked.is_some_and(|(i, time)| {
                    i == row && time.elapsed() < Duration::from_millis(450)
                });
                self.cmd.view = View::List;
                self.cmd.row = row;
                self.cmd.clicked = Some((row, Instant::now()));
                if twice || matches!(target, Target::Menu(_)) || row >= self.cmd.rows(&self.session)
                {
                    self.list_key(Enter);
                    self.cmd.clicked = None;
                }
            }
            Target::Create => {
                let command = primary(self.cmd.group(&self.session)?)?;
                self.cmd.view = View::List;
                self.open_command(Form::new(command));
            }
            Target::Result(row) => {
                self.cmd.found = row;
                self.find_key(Enter);
            }
            Target::Image(i) => self.select_image(i),
            Target::Option(row, i) => return self.select_option(row, i),
            Target::Field(at) => return self.focus_field(at),
            Target::Item(row) | Target::Choice(row) => {
                if let Some(Dialog::Command(Popup::Item(_, at) | Popup::Pick(_, at))) =
                    &mut self.dialog
                {
                    *at = row;
                    return self.popup_key(Enter);
                }
            }
            Target::Run => return self.submit(),
            Target::Output => self.cmd.view = View::Output,
        }
        Some(Effect::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    use ratatui::crossterm::event::{Event, KeyEvent, KeyModifiers};
    use std::sync::Arc;

    fn stop_form(path: &str) -> (Arc<Mock>, Tui, Line) {
        let host = Arc::new(Mock::basic());
        let mut app = Tui::new(host.clone(), Jobs::Inline, Store::sample(), Words::EN);
        app.open_commands();
        let mut form = Form::new(
            app.session
                .commands
                .catalog()
                .unwrap()
                .command(path)
                .unwrap(),
        );
        if path == "vm stop" {
            form.set("<VM>", "1");
            form.set("--json", "true");
        }
        app.open_command(form);
        let line = app.session.commands.form.as_ref().unwrap().line();
        assert!(line.stops_here() && line.needs_terminal());
        (host, app, line)
    }

    #[test]
    fn interactive_stops_leave_the_form_open_and_use_the_calling_terminal() {
        for path in ["vm stop", "service stop"] {
            let (host, mut app, line) = stop_form(path);
            let effect = app.event(Event::Key(KeyEvent::new(Enter, KeyModifiers::CONTROL)));
            assert!(
                matches!(effect, Some(Effect::Command(ref cmd)) if cmd == &line),
                "{path}: {effect:?}"
            );
            assert!(app.in_form() && app.cmd.running.is_empty());
            assert!(app.session.commands.run(path).is_none());
            assert_eq!(app.session.terminals.open_count(), 0);
            assert!(host.lines().is_empty());
        }
    }

    #[test]
    fn an_interactive_stop_waits_for_approval_before_taking_the_calling_terminal() {
        for answer in [Esc, Char('y')] {
            let (host, mut app, line) = stop_form("vm stop");
            app.session.foreign_write("1", Some(line.clone()));
            app.hear(Vec::new());
            assert!(matches!(app.dialog, Some(Dialog::StopJob(_))));
            assert!(app.opening.is_none());
            let effect = app.event_at(
                Event::Key(answer.into()),
                Instant::now() + Duration::from_secs(1),
            );
            if answer == Esc {
                assert!(matches!(effect, Some(Effect::Redraw)));
                assert!(app.opening.is_none());
            } else {
                assert!(matches!(effect, Some(Effect::Command(cmd)) if cmd == line));
            }
            assert!(app.in_form() && app.cmd.running.is_empty());
            assert_eq!(app.session.terminals.open_count(), 0);
            assert!(host.lines().is_empty());
        }
    }
}
