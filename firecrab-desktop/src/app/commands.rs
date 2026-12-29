//! Command search, management lists and the forms they open.

mod fields;
mod groups;
mod output;
mod resources;

use std::collections::HashMap;
use std::path::PathBuf;

use podbag_ui::ui::Ui;
use podbag_ui::widgets::dialog::{buttons_row, dialog};
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::{Cx, Id, NamedKey, Rect, TextInput, TextStyle};

use super::{Desktop, Dialog, column, menu, title};
use crate::commands::{At, Form, Kind as CommandKind, Line, News, Run};
use crate::host::Trouble;
use crate::icons::Icon;
use crate::look::{self, Kind};
use crate::nav::Page as Route;
use crate::words::{Words, label};

struct Origin {
    group: &'static str,
    list: ScrollState,
    form: Option<Form>,
}

pub(super) struct Page {
    pub(super) player: Option<super::film::Player>,
    pub film: Option<super::scene::Card>,
    paused: HashMap<&'static str, super::scene::Card>,
    unfolded: bool,
    notes: bool,
    find: TextInput,
    pub(super) all: bool,
    search_list: ScrollState,
    from_page: Option<Origin>,
    group: &'static str,
    cursor: usize,
    groups: ScrollState,
    across: f32,
    seen: Option<Id>,
    list: ScrollState,
    listed: Option<String>,
    editor: fields::Editor,
    resources: Option<resources::Editor>,
    output: output::Output,
    started: HashMap<String, Form>,
    auto: bool,
    picking: usize,
    warning: ScrollState,
}

pub(super) struct Question {
    line: Line,
    title: String,
    deleting: bool,
    warning: String,
    confirm: &'static str,
}

impl Page {
    pub(super) fn set_words(&mut self, words: Words) {
        self.find.set_placeholder(words.of(label::FIND_COMMAND));
    }

    pub fn new(words: Words) -> Self {
        let find = TextInput::new(
            Id::of("find-command"),
            words.of(label::FIND_COMMAND),
            TextStyle::new(13.).line_height(19.),
            look::window(false).ink,
        );
        Self {
            player: None,
            resources: None,
            film: None,
            paused: HashMap::new(),
            unfolded: false,
            notes: false,
            find,
            all: false,
            search_list: ScrollState::default(),
            from_page: None,
            group: "",
            cursor: 0,
            groups: ScrollState::default(),
            across: 0.,
            seen: None,
            list: ScrollState::default(),
            listed: None,
            editor: fields::Editor::default(),
            output: output::Output::default(),
            started: HashMap::new(),
            auto: false,
            picking: 0,
            warning: ScrollState::default(),
        }
    }
}

impl Desktop {
    pub(super) fn open_commands(&mut self, ui: &mut Ui) {
        if matches!(
            self.session.state(),
            Some(Err(Trouble::NoCommand | Trouble::Setup(_)))
        ) {
            return;
        }
        ui.open_popup(None);
        ui.focus(Some(self.commands.find.id));
        if self.nav.page() != &Route::Search && self.nav.origin() != Some(&Route::Search) {
            self.commands.from_page = Some(Origin {
                group: self.commands.group,
                list: std::mem::take(&mut self.commands.list),
                form: if matches!(self.nav.page(), Route::Command { .. }) {
                    self.session.commands.form.clone()
                } else {
                    None
                },
            });
        }
        self.commands.find.set_content("");
        self.commands.search_list.to_top();
        self.commands.cursor = 0;
        self.commands.all = false;
        self.nav.search();
        ui.repaint();
    }

    pub(super) fn open_group(&mut self, key: &'static str) {
        if key == "kernel" {
            self.session.open_kernels();
            self.nav.manage(key);
            return;
        }
        if key == "image" {
            self.session.open_images();
            self.nav.manage(key);
            return;
        }
        if key == "ssh" {
            self.session.ssh_act(crate::session::ssh::Act::List);
            self.nav.manage(key);
            return;
        }
        self.session.open_panel(key);
        self.commands.notes = false;
        if self
            .commands
            .film
            .as_ref()
            .is_some_and(|card| card.player.scene.key != key)
            && let Some(mut old) = self.commands.film.take()
        {
            old.leave(&self.preferences);
            self.commands.paused.insert(old.player.scene.key, old);
        }
        if self.commands.film.is_none()
            && let Some(mut restored) = self.commands.paused.remove(key)
        {
            restored.reduced = crate::settings::reduced_motion();
            self.commands.film = Some(restored);
        }
        if self.commands.group != key {
            self.commands.list.to_top();
            self.commands.listed = None;
            self.commands.unfolded = false;
        }
        self.commands.group = key;
        self.nav.manage(key);
    }

    pub(super) fn close_commands(&mut self) {
        if self.nav.close_search() {
            if let Some(origin) = self.commands.from_page.take() {
                self.commands.group = origin.group;
                self.commands.list = origin.list;
                self.commands.listed = None;
                if let Some(form) = origin.form {
                    self.leave_form();
                    self.start_film(&form);
                    self.load_form(form);
                }
            }
        } else if let Some(vm) = self.session.chosen() {
            self.nav.open_sandbox(&vm.id);
        } else {
            self.nav.back();
        }
        if matches!(self.dialog, Some(Dialog::Run(_))) {
            self.dialog = None;
        }
    }

    fn leave_form(&mut self) {
        self.commands.auto = false;
        self.commands.picking += 1;
        self.session.commands.form = None;
        self.commands.editor = fields::Editor::default();
    }

    fn back(&mut self, ui: &mut Ui) {
        if matches!(self.nav.page(), Route::Command { .. }) {
            self.nav.back();
            if self.nav.page() == &Route::Search {
                ui.focus(Some(self.commands.find.id));
            }
        } else if self.nav.page() == &Route::Search && !self.commands.find.content().is_empty() {
            self.commands.find.set_content("");
            self.commands.search_list.to_top();
            self.commands.cursor = 0;
            ui.focus(Some(self.commands.find.id));
        } else {
            self.close_commands();
            ui.focus(None);
        }
        ui.repaint();
    }

    pub(super) fn open_boot_log(&mut self, ui: &mut Ui, id: &str) {
        self.open_console(ui, id, false);
    }

    pub(super) fn open_console(&mut self, ui: &mut Ui, id: &str, refused: bool) {
        if let Some(form) = self.session.console_log(id, refused) {
            self.open_form(ui, form);
        }
    }

    pub(super) fn save_command_guide(&mut self) {
        if let Some(key) = self
            .commands
            .film
            .as_mut()
            .and_then(|card| card.take_seen())
        {
            self.save(crate::app::menu::Preference::Watched(key));
        }
        if let Some((key, folded)) = self
            .commands
            .film
            .as_mut()
            .and_then(|card| card.take_fold())
        {
            self.save(crate::app::menu::Preference::Fold(key, folded));
        }
    }

    fn start_film(&mut self, form: &Form) {
        self.commands.player = Some(super::film::Player::new(
            &form.command,
            self.words,
            &self.preferences,
        ));
    }

    fn load_form(&mut self, form: Form) {
        self.commands.resources = None;
        self.commands.editor.touched = form
            .fields()
            .iter()
            .filter(|f| !f.value.is_empty())
            .map(|f| f.name.clone())
            .collect();
        let news = self.session.open_form(form);
        self.hear(news);
    }

    fn open_form(&mut self, ui: &mut Ui, mut form: Form) {
        self.nav.command(form.command.path.clone());
        self.start_film(&form);
        let path = &form.command.path;
        if let Some(old) = &self.session.commands.form
            && old.command.path == *path
            && !crate::service::is_resource(path)
            && form.fields().iter().all(|field| field.value.is_empty())
        {
            self.commands.editor.scroll_to_top();
            self.commands.editor.reveal_run = self
                .session
                .commands
                .run(path)
                .is_some_and(|r| r.terminal.is_some());
            ui.focus(None);
            ui.repaint();
            return;
        }
        self.leave_form();
        let running = self.session.commands.run(path).is_some_and(Run::running);
        if let Some(previous) = self.commands.started.get(path)
            && (running
                || form.fields().iter().all(|f| f.value.is_empty())
                    && (form.command.kind != CommandKind::Read || previous.needs_terminal()))
        {
            form = previous.clone();
        }
        self.commands.editor.reveal_run = self
            .session
            .commands
            .run(&form.command.path)
            .is_some_and(|r| r.terminal.is_some());
        self.commands.auto = !running
            && form.command.kind == CommandKind::Read
            && !form.needs_terminal()
            && form
                .fields()
                .iter()
                .all(|f| !f.required || !f.value.is_empty());
        self.load_form(form);
        ui.open_popup(None);
        ui.focus(None);
        ui.clear_selection();
        ui.repaint();
    }

    pub(super) fn paint_commands(&mut self, ui: &mut Ui, mut area: Rect) {
        let blocked = self.dialog.is_some() || self.quitting;
        if !blocked && !self.terminal_keys(ui) && ui.key_pressed(NamedKey::Escape).is_some() {
            if matches!(self.nav.page(), Route::Command { .. })
                && self.commands.editor.dismiss_search()
            {
                ui.repaint();
                return;
            }
            self.back(ui);
            return;
        }
        let search_page = self.nav.page() == &Route::Search;
        let mut body = column(area);
        if matches!(self.nav.page(), Route::Command { .. }) {
            if self.commands.auto && !blocked {
                self.auto_run(ui);
            }
            self.paint_form(ui, body);
            return;
        }
        let mut side = if search_page && !self.commands.all {
            area.cut_top(14.);
            body = column(area);
            let mut search = body.cut_top(42.).inset(-8., 0., 0., 0.);
            if look::icon_button(
                ui,
                Id::of("close-search"),
                search.cut_left(28.).with_h(30.).center_v(28.),
                Icon::Left,
                self.words.of(label::BACK),
                false,
                true,
            ) {
                self.close_commands();
                ui.repaint();
                return;
            }
            search.cut_left(6.);
            search
        } else if search_page && area.w >= 640. {
            area.cut_top(14.);
            body = column(area);
            let side = body.cut_left(164.);
            body.cut_left(28.);
            side
        } else if search_page {
            area.cut_top(12.);
            body = column(area);
            let side = body.cut_top(68.);
            body.cut_top(14.);
            side
        } else {
            body.with_h(0.)
        };
        if search_page {
            let search = side.cut_top(30.);
            side.cut_top(8.);
            let line = ui.theme.line;
            ui.theme.line = look::raised(self.dark(ui)).line;
            let changed = text_field(ui, &mut self.commands.find, search, None, true);
            ui.theme.line = line;
            if changed {
                self.commands.all = false;
                self.commands.search_list.to_top();
                self.commands.cursor = 0;
            }
        }
        if search_page && !self.commands.find.content().trim().is_empty() {
            let query = self.commands.find.content().to_owned();
            if self.chat_results(ui, &mut body, &query) {
                return;
            }
        }
        if self.session.updates.has_history()
            && matches!(self.nav.page(), Route::Manage(key) if key == "update")
        {
            self.update_page(ui, body);
            return;
        }
        let Some(result) = &self.session.commands.catalog else {
            ui.label(
                body.with_h(30.),
                self.words.of(label::LOADING),
                ui.style(),
                ui.theme.muted,
            );
            return;
        };
        let catalog = match result {
            Ok(catalog) if !catalog.groups.is_empty() => catalog,
            Ok(_) => {
                ui.label(
                    body.with_h(30.),
                    self.words.of(label::NOT_FOUND),
                    ui.style(),
                    ui.theme.muted,
                );
                return;
            }
            Err(error) => {
                let mut retry = false;
                let mut response = None;
                scroll_view(
                    ui,
                    Id::of("commands-list"),
                    body,
                    &mut self.commands.list,
                    |ui, r| {
                        let (height, clicked) = problem(ui, r, self.words, error, &mut response);
                        retry = clicked;
                        height
                    },
                );
                if let Some(action) = response {
                    self.respond(ui, action);
                }
                if retry {
                    self.session.commands.catalog = None;
                    let news = self.session.load_catalog();
                    self.hear(news);
                }
                return;
            }
        };
        if catalog.group(self.commands.group).is_none() {
            self.commands.group = catalog.groups[0].key;
        }
        if search_page
            && self.commands.all
            && let Some(group) = self
                .commands
                .navigation(ui, side, catalog, self.words, blocked)
        {
            self.commands.group = group;
            self.commands.find.set_content("");
            self.commands.list.to_top();
            self.commands.listed = None;
            ui.open_popup(None);
        }
        self.browse(ui, body);
    }

    fn auto_run(&mut self, ui: &mut Ui) {
        let Some(form) = &self.session.commands.form else {
            return;
        };
        if form.fields().iter().any(|field| field.loading) {
            return;
        }
        self.commands.auto = false;
        if crate::plans::none(form).is_none()
            && form.clone().check()
            && form.warning(self.words).is_none()
        {
            self.start_line(ui, form.line());
        }
    }

    fn run_form(&mut self, ui: &mut Ui) {
        let Some(form) = self.session.commands.form.as_mut() else {
            return;
        };
        let path = &form.command.path;
        if self
            .session
            .commands
            .runs
            .get(path)
            .is_some_and(Run::running)
        {
            let path = path.clone();
            self.session.stop(&path);
            return;
        }
        if crate::plans::none(form).is_some() || self.commands.editor.bad_time() {
            return;
        }
        if !form.check() {
            self.commands.editor.show_problem(ui, form);
            return;
        }
        let line = form.line();
        if let Some(warning) = form.warning(self.words) {
            self.commands.warning.to_top();
            self.dialog = Some(Dialog::Run(Box::new(Question {
                line,
                title: form.question(self.words),
                deleting: form.command.deletes(),
                warning,
                confirm: form.command.confirm(self.words),
            })));
            ui.focus(None);
            ui.open_popup(None);
        } else {
            self.start_line(ui, line);
        }
    }

    fn start_line(&mut self, ui: &mut Ui, line: Line) {
        let path = line.path.clone();
        let app_update = line.app_update();
        let terminal = line.outside_update();
        let news = match self.session.try_run(line) {
            Ok(news) => news,
            Err(text) => {
                self.messages.push(text.into(), true);
                return;
            }
        };
        ui.focus(None);
        ui.clear_selection();
        if app_update {
            self.open_group("update");
            ui.repaint();
            return;
        }
        if let Some(form) = &self.session.commands.form {
            self.commands.started.insert(path, form.clone());
        }
        self.commands.output = output::Output::default();
        self.commands.editor.reveal_run = true;
        if terminal && matches!(self.open, menu::Opener::Inline(_)) && news.is_empty() {
            self.terminal_opened();
        }
        self.hear(news);
        ui.repaint();
    }

    pub(super) fn terminal_opened(&mut self) {
        self.messages
            .push(self.words.of(label::TERMINAL_OPENED).to_owned(), false);
    }

    pub(super) fn command_news(&mut self) {
        if let Some(mut form) = self.session.commands.form.take() {
            let known = self.session.around();
            self.commands.editor.fill(&mut form, known);
            self.session.commands.form = Some(form);
        }
        for News::Ended { path, text, failed } in self.session.commands.news() {
            if path.starts_with("host ") || path == "update" {
                self.commands.listed = None;
            }
            let here = !self.hidden
                && matches!(self.nav.page(), Route::Command { .. })
                && self
                    .session
                    .commands
                    .form
                    .as_ref()
                    .is_some_and(|form| form.command.path == path);
            let changed = self.session.commands.run(&path).is_some_and(Run::changed);
            if here && crate::service::is_resource(&path) {
                if !failed {
                    self.commands.resources = None;
                }
                self.commands.started.remove(&path);
                continue;
            }
            if changed {
                self.commands.started.remove(&path);
                if here {
                    self.nav.back();
                    self.leave_form();
                }
            }
            if !here || changed {
                if let Some(issue) = self
                    .session
                    .commands
                    .run(&path)
                    .and_then(|run| self.session.command_issue(run))
                {
                    self.messages.issue(issue);
                } else {
                    self.messages.push(text, failed);
                }
            }
        }
    }

    fn choose_folder(&mut self, name: String) {
        self.commands.picking += 1;
        let id = self.commands.picking;
        match &self.open {
            menu::Opener::Background(open) => {
                let _ = open.send(menu::Open::Folder(id, name, self.words));
            }
            menu::Opener::Inline(host) => {
                let folder = host.pick_folder(self.words.of(label::CHOOSE_FOLDER));
                self.command_folder(id, &name, folder);
            }
        }
    }

    pub(super) fn command_folder(&mut self, id: usize, name: &str, folder: Option<PathBuf>) {
        if id != self.commands.picking || self.dialog.is_some() {
            return;
        }
        if let Some(folder) = folder
            && let Some(form) = &self.session.commands.form
            && !self
                .session
                .commands
                .run(&form.command.path)
                .is_some_and(Run::running)
        {
            self.commands.editor.touched.insert(name.to_owned());
            let news = self.session.set_field(name, folder.to_string_lossy());
            self.hear(news);
        }
    }

    pub(super) fn run_dialog(&mut self, ui: &mut Ui, question: Box<Question>) -> Option<Dialog> {
        let mut answer = (false, false);
        let t = ui.theme;
        let width = 440_f32.min(ui.bounds().w - 48.);
        let line = (!question.deleting).then(|| question.line.shown());
        let escape = dialog(ui, Id::of("run-dialog"), width, |ui, r| {
            let y = r.y + title(ui, r, &question.title);
            let mono = ui.style().mono().line_height(20.);
            let text = ui.style().line_height(20.);
            let preview = line
                .as_deref()
                .map(|line| ui.p.layout_wrapped(line, mono, r.w - 10.));
            let warning = ui.p.layout_wrapped(&question.warning, text, r.w - 10.);
            let top = preview.as_ref().map_or(0., |p| p.height + 12.);
            let height = top + warning.height;
            let area = Rect::new(r.x, y, r.w, height.min(ui.bounds().h - 180.));
            scroll_view(
                ui,
                Id::of("warning"),
                area,
                &mut self.commands.warning,
                |ui, body| {
                    if let Some(p) = &preview {
                        ui.p.draw_text(p, body.x, body.y, t.ink);
                    }
                    ui.p.draw_text(&warning, body.x, body.y + top, t.ink2);
                    height
                },
            );
            let y = area.bottom() + 20.;
            answer = self.confirm(ui, r, y, question.confirm, Kind::Danger, true);
            self.focus_cancel(ui);
            y + 32. - r.y
        });
        if answer.0 {
            self.start_line(ui, question.line);
            return None;
        }
        if escape || answer.1 {
            ui.focus(None);
            return None;
        }
        Some(Dialog::Run(question))
    }

    pub(super) fn ask_to_quit(&mut self, cx: &mut Cx) {
        if self.waiting_for_windows {
            return;
        }
        if self.session.unfinished().is_none() {
            if self.close_windows() {
                cx.quit();
            }
            return;
        }
        #[cfg(target_os = "macos")]
        crate::macos::reply_to_quit(false);
        self.quitting = true;
        cx.focus(None);
        self.show_again(cx);
        cx.notify();
    }

    pub(super) fn quit_dialog(&mut self, ui: &mut Ui) {
        let Some(text) = self.session.unfinished() else {
            self.quitting = false;
            ui.repaint();
            return;
        };
        let mut answer = (false, false);
        let escape = dialog(ui, Id::of("quit-dialog"), 440., |ui, r| {
            let y = r.y + title(ui, r, &text) + 8.;
            let yes = self.words.of(label::QUIT);
            let no = self.words.of(label::KEEP_RUNNING);
            let widths = [yes, no].map(|label| look::button_width(ui, label));
            let rects = buttons_row(r.x, y, r.w, &widths);
            answer.0 = look::button(ui, Id::of("confirm"), rects[0], yes, Kind::Danger, true);
            answer.1 = look::button(ui, Id::of("cancel"), rects[1], no, Kind::Soft, true);
            self.focus_cancel(ui);
            y + 32. - r.y
        });
        if answer.0 {
            self.quitting = false;
            if self.close_windows() {
                ui.p.quit();
            }
        } else if escape || answer.1 {
            self.quitting = false;
            ui.focus(None);
        }
    }

    fn focus_cancel(&self, ui: &mut Ui) {
        if !ui.has_focus(Id::of("confirm"))
            && !ui.has_focus(Id::of("cancel"))
            && !self.messages.focused(ui)
        {
            ui.focus(Some(Id::of("cancel")));
        }
    }
}

fn problem(
    ui: &mut Ui,
    r: Rect,
    words: Words,
    error: &str,
    response: &mut Option<super::messages::Response>,
) -> (f32, bool) {
    let issue = crate::cli::explain(error, words, None);
    let error = &issue.text;
    let mut y = r.y
        + ui.paragraph(
            r.x,
            r.y,
            r.w,
            error,
            ui.style().line_height(20.),
            ui.theme.red,
        );
    y += 8.;
    let retry = words.of(label::TRY_AGAIN);
    let width = look::button_width(ui, retry);
    let at = Rect::new(r.x, y, width, 28.);
    *response = super::messages::controls(ui, r.inset(0., y - r.y, 0., 0.), words, &issue);
    (
        at.bottom() - r.y,
        look::button(ui, Id::of("retry-list"), at, retry, Kind::Soft, true),
    )
}

/// The row of a page's name, level with the sandbox name above its tabs. Its buttons are taller.
fn title_row(area: &mut Rect) -> Rect {
    let row = area.cut_top(20.);
    area.cut_top(12.);
    row
}

fn heading(ui: &mut Ui, row: Rect, label: &str, path: Option<&str>, about: &str) {
    use crate::look::grid::Caption;
    let style = ui.style().with_size(14.).weight(600);
    ui.caption(row, label, style, ui.theme.ink);
    if !about.is_empty() {
        let id = Id::of("command-heading");
        let tip = path.map_or_else(
            || about.to_owned(),
            |path| format!("firecrab {path}\n{about}"),
        );
        ui.p.hitbox(row, id, podbag_ui::CursorIcon::Default);
        ui.tooltip(id, row, &tip);
    }
}

fn elsewhere(ui: &mut Ui, r: Rect, words: Words, target: Option<crate::commands::Choice>) -> f32 {
    let Some(target) = target else { return 0. };
    let message = words.elsewhere(&target.name, &target.detail);
    let ink = ui.theme.amber;
    ui.p.icon(Icon::Warning.id(), Rect::new(r.x, r.y + 2., 16., 16.), ink);
    ui.paragraph(
        r.x + 22.,
        r.y,
        r.w - 22.,
        &message,
        ui.style().line_height(20.),
        ink,
    )
}
