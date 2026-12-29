//! Firecrab in the current terminal. Only the event loop reads from it.

mod chat;
mod commands;
mod controls;
mod dialog;
mod draw;
mod edit;
mod first;
mod form;
mod guest;
mod guide;
mod input;
mod kernels;
mod logos;
mod networks;
mod numbers;
mod pictures;
mod ports;
mod sandbox_images;
pub mod scene;
mod screen;
mod shell;
mod sidebar;
mod ssh;
mod usage;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use crate::create::Size;
use crate::hints::Hints;
use crate::host::{Action, Folder, Host, Keep};
use crate::session::{CREATE, Jobs, Msg, News, Session};
use crate::settings::Store;
use crate::tips::{Face, Place};
use crate::words::Words;

use form::{Form, PathField};
use input::Hit;
use logos::Colors;
pub use shell::{run, run_with_pictures};

enum Dialog {
    Controls(String, crate::session::controls::Control),
    Rename(Box<controls::Rename>),
    Icon(crate::identity::Target, usize),
    Networks(Box<networks::Panel>),
    Ports(Box<ports::Panel>),
    Help,
    Guest(Box<guest::Popup>),
    Menu(usize),
    Pictures(usize),
    Language(usize),
    Command(commands::Popup),
    New(Box<Form>),
    Path(PathField),
    Connect {
        vm: String,
        folder: PathBuf,
    },
    StopJob(u64),
    Stop(String),
    Delete(crate::session::Deletion),
    Conflict {
        vm: String,
        folder: PathBuf,
        keep: Keep,
    },
}

/// Work for the event loop, outside the screen.
#[derive(Debug, PartialEq)]
pub enum Effect {
    Redraw,
    Quit,
    Browser,
    Copy(String),
    CopyOutput(String),
    Github(Option<String>),
    Command(crate::commands::Line),
    Shell {
        vm: String,
        name: String,
        folder: Option<PathBuf>,
    },
    Inside(String),
    Check(String),
}

enum Opening {
    Sandbox(String),
    Command,
}

struct Message {
    guest: Option<String>,
    issue: crate::cli::Issue,
    expanded: bool,
    until: Option<Instant>,
}

pub struct Tui {
    edit: Option<edit::Form>,
    session: Session,
    chat: chat::State,
    guest: guest::State,
    usage: usage::PageState,
    scene: Option<scene::Card>,
    ssh: ssh::Page,
    kernels: kernels::Page,
    images: sandbox_images::Page,
    scope_folders: bool,
    covered: bool,
    remote: bool,
    reduced: bool,
    now: Instant,
    bar: sidebar::Bar,
    nav: crate::nav::Nav,
    hints: Hints,
    cmd: commands::Page,
    setup: first::Setup,
    words: Words,
    colors: Colors,
    pictures: pictures::Pictures,
    folder: Option<PathBuf>,
    dialog: Option<Dialog>,
    last_key: Option<Instant>,
    opened: Option<Instant>,
    scroll: usize,
    message: Option<Message>,
    opening: Option<Opening>,
    hits: Vec<(Rect, Hit)>,
    held_number: Option<(Instant, usize, ratatui::crossterm::event::KeyCode)>,
    small: bool,
    motion: crate::settings::Motion,
}

impl Tui {
    pub fn new(host: Arc<dyn Host>, jobs: Jobs, store: Store, words: Words) -> Self {
        let store = store.for_jobs(&jobs);
        let warn = words.lang == crate::lang::Lang::Ar && store.terminal_words().1;
        let words = if warn { Words::EN } else { words };
        let motion = crate::settings::Motion::new(&jobs);
        let mut session = Session::new(host.clone(), jobs, words);
        session.commands.use_calling_terminal();
        session.restore_selection(&store);
        let chat = chat::State::attach(&mut session, &store, host.as_ref(), words);
        let mut app = Self {
            edit: None,
            motion,
            session,
            chat,
            pictures: pictures::Pictures::new(store.pictures()),
            hints: Hints::new(store),
            guest: guest::State::default(),
            usage: usage::PageState::default(),
            scene: None,
            kernels: Default::default(),
            ssh: ssh::Page::default(),
            images: sandbox_images::Page::default(),
            scope_folders: false,
            covered: false,
            remote: std::env::var_os("SSH_CONNECTION").is_some()
                || std::env::var_os("SSH_TTY").is_some(),
            reduced: crate::settings::reduced_motion(),
            now: Instant::now(),
            bar: sidebar::Bar::default(),
            nav: crate::nav::Nav::default(),
            cmd: commands::Page::default(),
            setup: first::Setup::default(),
            words,
            colors: Colors::detect(),
            folder: None,
            dialog: None,
            last_key: None,
            opened: None,
            scroll: 0,
            message: None,
            opening: None,
            hits: Vec::new(),
            held_number: None,
            small: false,
        };
        app.refresh();
        app.session.load_catalog();
        if warn {
            app.say(words.t("language.terminal_ar").into(), false);
        }
        app
    }

    fn place(&self) -> Place {
        Place {
            face: Face::Terminal,
            tray: false,
            abilities: self
                .session
                .snapshot()
                .map(|s| s.abilities)
                .unwrap_or_default(),
        }
    }

    fn folders(&self) -> impl Iterator<Item = &Folder> {
        let chosen = self.session.chosen();
        self.session
            .snapshot()
            .into_iter()
            .filter(|s| s.abilities.folder)
            .flat_map(|s| &s.folders)
            .filter(move |row| chosen.is_some_and(|vm| vm.id == row.vm_id))
    }

    fn row(&self) -> Option<&Folder> {
        let path = self.folder.as_ref()?;
        self.folders().find(|row| row.folder == *path)
    }

    fn returned_from_shell(&mut self) {
        self.covered = false;
        self.pictures.reset();
        self.refresh();
    }

    fn refresh(&mut self) {
        let news = self.session.refresh();
        self.hear(news);
    }

    fn act(&mut self, action: Action) {
        let news = self.session.act(action);
        self.hear(news);
    }

    pub fn apply(&mut self, message: Msg) -> bool {
        if let Msg::ReducedMotion(reduced) = message {
            self.reduced = reduced;
            self.update_motion(reduced);
            if let Some(card) = &mut self.scene {
                card.reduced = reduced;
                card.pause();
            }
            return true;
        }
        if matches!(message, Msg::Snapshot(_) | Msg::Refreshed(..)) {
            self.session.imports.opened = self.image_page() && !self.covered;
        }
        let same = !self.session.has_finished_actions()
            && matches!(&message, Msg::Snapshot(state) if Some(state) == self.session.state());
        let before = self.session.chosen().map(|vm| vm.id.clone());
        let catalog = matches!(&message, Msg::Commands(reply) if matches!(**reply, crate::session::Reply::Catalog(..)));
        if let Msg::Snapshot(Ok(snapshot)) | Msg::Refreshed(_, Ok(snapshot)) = &message
            && let Some(old) = self.session.snapshot()
        {
            for vm in &old.vms {
                if !snapshot.vms.iter().any(|new| new.id == vm.id) {
                    if self.nav.filter() == Some(&vm.id) {
                        self.nav.narrow_to(None);
                    }
                    self.guest.disconnect(&vm.id);
                    self.chat.disconnect(&vm.id);
                }
            }
        }
        if matches!(&message, Msg::Update(event) if event.error.as_deref() == Some("changed")) {
            self.cmd.edition = 0;
            self.cmd.update_top = 0;
        }
        let news = self.session.apply(message);
        self.guest_news();
        if catalog {
            if let Some(catalog) = self.session.commands.catalog()
                && let Some(group) = self.nav.keep(|page| page.exists(catalog))
            {
                self.session.commands.form = None;
                self.manage(group);
            } else {
                self.catalog_loaded();
            }
        }
        self.fill_form();
        self.read_ready();
        self.hear_commands();
        if let Some(id) = self.session.take_stop_question()
            && !self.session.is_busy(&id)
        {
            self.show(Dialog::Stop(id));
        }
        let changed = before.as_ref() != self.session.chosen().map(|vm| &vm.id);
        if changed {
            self.folder = None;
        }
        self.hear(news);
        self.resume_chat();
        let quitting = if matches!(self.dialog, Some(Dialog::Command(commands::Popup::Quit(_)))) {
            self.session.unfinished()
        } else {
            None
        };
        match &mut self.dialog {
            Some(Dialog::Command(commands::Popup::Quit(text))) => {
                if let Some(warning) = quitting {
                    *text = warning;
                } else {
                    self.close_dialog();
                }
            }
            Some(Dialog::Delete(r)) if self.session.deletion(&r.id).as_ref() != Some(r) => {
                self.close_dialog()
            }
            _ => {}
        }
        if !same || changed {
            self.hits.clear();
        }
        !same || changed
    }

    fn hear(&mut self, news: Vec<News>) {
        self.pending_stop();
        for item in news {
            match item {
                News::Deleted(id) => {
                    self.hints.deleted(&id);
                    self.nav.forget(&id);
                    self.guest.forget(&id);
                    self.chat.forget(&id);
                }
                News::Read => self.read(),
                News::Choices(choices) => {
                    if let Some(Dialog::New(form)) = &mut self.dialog {
                        form.loaded(choices);
                    }
                }
                News::Ai(item) => self.chat_news(item),
                News::Said(text, failed) => self.say(text, failed),
                News::Failed(issue) => self.issue(issue, true),
                News::Picked { vm, folder, .. } => {
                    self.show(Dialog::Connect { vm, folder });
                }
            }
        }
    }

    fn read(&mut self) {
        if let Some(message) = &mut self.message {
            message.issue.refresh(&self.session);
        }
        if let Some(snapshot) = self.session.snapshot()
            && self
                .message
                .as_ref()
                .is_some_and(|m| m.issue.resolved(snapshot))
        {
            self.message = None;
        }
        if self.session.setup().is_none() {
            self.setup = first::Setup::default();
        }
        if self.cmd.open
            && matches!(
                self.session.state(),
                Some(Err(
                    crate::host::Trouble::NoCommand | crate::host::Trouble::Setup(_)
                ))
            )
        {
            self.close_commands();
        }
        let Some(snapshot) = self.session.snapshot() else {
            if matches!(
                self.dialog,
                Some(
                    Dialog::Stop(_)
                        | Dialog::Controls(..)
                        | Dialog::Rename(_)
                        | Dialog::Delete(_)
                        | Dialog::Connect { .. }
                        | Dialog::Conflict { .. }
                )
            ) {
                self.close_dialog();
            }
            return;
        };
        if !self.cmd.active {
            self.hints.read(snapshot);
        }
        if self.row().is_none() {
            self.folder = None;
        }
        let gone = match &self.dialog {
            Some(Dialog::Controls(id, _)) => self.session.vm(id).is_none(),
            Some(Dialog::Rename(r)) => {
                self.session.sandbox_ids() != r.ids
                    || self
                        .session
                        .vm(&r.draft.id)
                        .is_none_or(|vm| vm.name != r.original)
            }
            Some(Dialog::Icon(target, _)) => target
                .key
                .strip_prefix("vm:")
                .is_some_and(|id| self.session.vm(id).is_none()),
            Some(Dialog::Networks(panel)) => self.session.vm(&panel.id).is_none(),
            Some(Dialog::Ports(ports)) => self.session.vm(&ports.id).is_none(),
            Some(Dialog::Stop(id)) => {
                self.session.is_busy(id) || self.session.stop_question(id).is_none()
            }
            Some(Dialog::Connect { vm, .. } | Dialog::Path(PathField { vm, .. })) => {
                !snapshot.abilities.folder || self.session.vm(vm).is_none()
            }
            Some(Dialog::Conflict { vm, folder, .. }) => !snapshot
                .folders
                .iter()
                .any(|row| row.vm_id == *vm && row.folder == *folder && !row.conflicts.is_empty()),
            _ => false,
        };
        if gone || self.hints.guide().is_some() {
            self.close_dialog();
        }
    }

    fn say(&mut self, text: String, failed: bool) {
        if !failed && self.failed() {
            return;
        }
        let issue = if failed {
            crate::cli::explain(&text, self.words, None)
        } else {
            crate::cli::Issue {
                text,
                ..Default::default()
            }
        };
        self.issue(issue, failed);
    }
    fn issue(&mut self, issue: crate::cli::Issue, failed: bool) {
        self.message = Some(Message {
            guest: None,
            issue,
            expanded: false,
            until: (!failed).then(|| Instant::now() + Duration::from_secs(5)),
        });
    }

    fn failed(&self) -> bool {
        self.message.as_ref().is_some_and(|m| m.until.is_none())
    }

    fn expire(&mut self, now: Instant) -> bool {
        if self.repeat_number(now)
            || self.session.start_tick(now)
            || self.chat_tick(now)
            || self.film_tick(now)
            || self.usage.next.is_some_and(|at| now >= at)
            || self.guest_tick(now)
            || self
                .scene
                .as_ref()
                .and_then(scene::Card::deadline)
                .is_some_and(|at| now >= at)
        {
            return true;
        }
        if self
            .message
            .as_ref()
            .and_then(|m| m.until)
            .is_some_and(|end| end <= now)
        {
            self.message = None;
            return true;
        }
        false
    }

    fn close_dialog(&mut self) {
        self.hits.clear();
        self.opened = None;
        if let Some(Dialog::StopJob(number)) = self.dialog {
            let _ = self.session.answer_stop(number, false);
        }
        if let Some(Dialog::Guest(popup)) = self.dialog.take()
            && let guest::Popup::Plan(key, _) = popup.as_ref()
        {
            self.session.inside.stop(key);
        }
        self.pending_stop();
    }

    fn pending_stop(&mut self) {
        let Some((number, ..)) = self.session.stop_prompt() else {
            return;
        };
        match self.dialog {
            None => {}
            Some(Dialog::StopJob(old)) if old != number => {}
            _ => return,
        }
        self.hits.clear();
        self.opened = Some(self.now.max(Instant::now()));
        self.dialog = Some(Dialog::StopJob(number));
        self.scroll = 0;
    }

    fn show(&mut self, dialog: Dialog) {
        self.close_dialog();
        self.opened = Some(self.now.max(Instant::now()));
        self.dialog = Some(dialog);
        self.scroll = 0;
    }

    fn new_form(&mut self, size: Size) {
        self.new_from_image(size, None);
    }

    fn new_from_image(&mut self, size: Size, alias: Option<String>) {
        if self.session.is_busy(CREATE) {
            return;
        }
        let mut form = Form::new(&self.session, size);
        form.alias = alias;
        self.show(Dialog::New(Box::new(form)));
        let news = self.session.new_sandbox_choices();
        self.hear(news);
    }
}

fn gauge(fraction: f32, width: usize) -> String {
    let filled = (fraction.clamp(0., 1.) * width as f32).round() as usize;
    format!("{}{}", "━".repeat(filled), "─".repeat(width - filled))
}
fn meter(progress: crate::guest::apps::install::Progress) -> String {
    if let Some(fraction) = progress.fraction {
        format!("{}  {}", progress.text, gauge(fraction, 10))
    } else {
        progress.text
    }
}

#[cfg(test)]
mod motion_tests {
    use super::*;

    #[test]
    fn updates_show_history_and_keys_for_install_and_cancel() {
        use ratatui::crossterm::event::KeyCode::*;
        let mut app = Tui::new(
            Arc::new(crate::mock::Mock::interactive()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        app.refresh();
        app.session.load_catalog();
        app.manage("update");
        app.command_key(Right);
        assert_eq!(app.cmd.edition, 1);
        app.command_key(Char('u'));
        assert!(app.session.updates.cancellable());
        app.command_key(Char('x'));
        assert!(!app.session.updates.running());
    }

    #[test]
    fn a_waiting_stop_preserves_the_open_dialog_until_it_closes() {
        let mut app = Tui::new(
            Arc::new(crate::mock::Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        app.refresh();
        app.show(Dialog::Help);
        app.session.foreign_write("1", None);
        app.hear(Vec::new());
        assert!(matches!(app.dialog, Some(Dialog::Help)));
        app.close_dialog();
        assert!(matches!(app.dialog, Some(Dialog::StopJob(_))));
    }

    #[test]
    fn a_new_motion_preference_reaches_the_open_card() {
        let mut tui = Tui::new(
            Arc::new(crate::mock::Mock::without_images()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let scene = crate::scene::Scene::new("network").unwrap();
        tui.scene = Some(scene::Card::new(scene, false, false));
        for value in [true, false] {
            assert!(tui.apply(Msg::ReducedMotion(value)));
            assert_eq!(tui.scene.as_ref().unwrap().reduced, value);
        }
    }
}
