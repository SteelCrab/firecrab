//! Sandboxes, management pages and commands in one window.

mod ai_pages;
mod apps;
mod art;
mod ask;
mod chat;
mod chips;
mod commands;
mod containers;
mod exit;
mod film;
mod first;
mod fonts;
mod guide;
mod icon_choice;
mod images;
mod inside;
mod language;
#[cfg(all(target_os = "linux", feature = "linux-tray"))]
pub(crate) mod linux;
mod linuxes;
mod live;
mod menu;
mod messages;
mod new;
mod notices;
mod review;
pub mod scene;
mod sections;
mod sidebar;
mod ssh;
mod tabs;
mod terminal;
mod updater;
mod work;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use podbag_ui::ui::{Theme, Ui, UiApp};
use podbag_ui::widgets::dialog::{buttons_row, dialog};
use podbag_ui::widgets::radio::radio_group;
use podbag_ui::widgets::scroll::{ScrollState, scroll_view};
use podbag_ui::widgets::select::{Item, select};
use podbag_ui::widgets::selectable::{selectable_line, selectable_text};
use podbag_ui::widgets::text_field::text_field;
use podbag_ui::{
    CursorIcon, Cx, FocusKind, Id, Image, NamedKey, Point, Rect, TextInput, TextStyle, WindowFrame,
    WindowRequest, layer, rgb,
};

use crate::create::{CPUS, DISKS, MEMORY, Size, free_name};
use crate::distro::Distro;
use crate::hints::Hints;
use crate::host::{
    Action, Choices, Folder, Host, Keep, NewSandbox, Snapshot, Trouble, Vm, VmState, short_path,
};
use crate::icons::Icon;
use crate::look::grid::INSET;
use crate::look::{self, Entry, Kind, MenuState};
use crate::nav::{Nav, Page, Section};
use crate::session::{CREATE, News, SERVICE, Session, Shutdown, key_of};
pub use crate::session::{Jobs, MenuChoice, Msg};
use crate::settings::Store;
use crate::words::{Text, Words, label};

/// The free part of the title bar: the window moves by it.
pub const TITLEBAR: Id = Id(u64::from_be_bytes(*b"firecrab"));

/// The size of the window at first, and the least.
pub const SIZE: (f32, f32) = (1000., 660.);
pub const LEAST: (f32, f32) = (500., 460.);
/// The title bar, and the tabs at its bottom.
const TABS: f32 = 44.;
const TAB: f32 = 35.;
/// Tabs shrink to the first width when there are many, and then scroll. Most names still fit.
const TAB_LEAST: f32 = 160.;
const TAB_MOST: f32 = 240.;
/// The most that the text about a sandbox in the making takes.
const MAKING: f32 = 240.;
/// The row fades at an end where the tabs go on.
const FADE: f32 = 24.;
/// Stays free at the end of a full title bar, to move the window by.
const GRIP: f32 = 40.;
/// One window button (Windows and Linux).
const CAPTION: f32 = 46.;
/// In a wide window the contents stay in its middle: a folder and its state belong together.
const WIDEST: f32 = 960.;
/// The part that looks like a terminal: what the sandbox is, and the line below it.
const FACTS: f32 = 200.;
const PROMPT: f32 = 53.;
/// One line of the folders.
const ROW: f32 = 42.;
/// Follows the sandboxes outside the window.
pub trait TrayView {
    fn show(&mut self, snapshot: Option<&Snapshot>, words: Words);
    fn show_with_questions(
        &mut self,
        snapshot: Option<&Snapshot>,
        words: Words,
        _names: Vec<String>,
    ) {
        self.show(snapshot, words);
    }

    fn update_version(&mut self, _version: Option<String>) {}

    fn visible(&self) -> bool {
        true
    }
}

pub enum WindowEvent {
    Show,
    WindowsClosed(bool),
    ProgramIcon(String, Option<Image>),
    Folder(usize, String, Option<PathBuf>),
    Failed(String),
    Appearance(Option<bool>),
}

enum Dialog {
    DeleteSshKey(String),
    RemoveScreen(String, Option<crate::words::Text>),
    StopChats,
    Details(String, ScrollState),
    InstallAgent {
        vm: String,
        provider: crate::ai::Provider,
        update: bool,
        details: bool,
    },
    Add(Box<containers::Add>),
    Review(Box<review::Review>),
    Language,
    New(Box<NewForm>),
    Run(Box<commands::Question>),
    Stop(String),
    Delete(crate::session::Deletion),
    Connect {
        vm: String,
        name: String,
        folder: PathBuf,
    },
    Conflicts {
        vm: String,
        folder: PathBuf,
        keep: usize,
    },
}

use new::NewForm;

pub struct Desktop {
    motion: crate::settings::Motion,
    #[cfg(target_os = "linux")]
    pointer_inside: bool,
    session: Session,
    local: Option<Arc<crate::session::inside::Guests>>,
    chats: chat::Chats,
    commands: commands::Page,
    setup: first::Setup,
    quitting: bool,
    waiting_for_windows: bool,
    cleaned_up: bool,
    last_stop_prompt: Option<u64>,
    stop_number: u64,
    stop_painted: Option<Id>,
    stop_ready: Option<std::time::Instant>,
    hidden: bool,
    remap: Option<Arc<dyn Fn(Msg) + Send + Sync>>,
    hints: Hints,
    picker: icon_choice::Picker,
    fonts: fonts::Fonts,
    preferences: crate::settings::Settings,
    shown_tip: Option<Text>,
    ignore_guide_enter: bool,
    open: menu::Opener,
    browser: Arc<OnceLock<Shutdown>>,
    updater: updater::State,
    sidebar: sidebar::Bar,
    nav: Nav,
    guest: inside::State,
    ssh: ssh::Page,
    appearance: Option<bool>,
    words: Words,
    dialog: Option<Dialog>,
    tray_stops: VecDeque<String>,
    messages: messages::Messages,
    menu: MenuState,
    main: ScrollState,
    /// How far the tabs are scrolled, and the tab and the room they were last scrolled for.
    tabs_at: f32,
    tabs_seen: (Option<Id>, f32),
    terms: terminal::Terms,
    logo: Option<Image>,
    tray: Option<Box<dyn TrayView>>,
}

/// The logo has its color: the sandbox is on, or on its way from there.
fn lit(vm: &Vm) -> bool {
    use VmState::{Paused, Pausing, Resuming, Running, Stopping};
    matches!(vm.state, Running | Pausing | Paused | Resuming | Stopping)
}

fn card_icon(r: Rect) -> Rect {
    Rect::new(r.x + 32., r.y + 44., 112., 112.)
}

/// The tabs disappear into the title bar at the left or the right end of the row.
fn fade(ui: &mut Ui, row: Rect, left: bool, paper: podbag_ui::Color) {
    for i in 0..FADE as u8 {
        let i = f32::from(i);
        let x = if left {
            row.x + i
        } else {
            row.right() - 1. - i
        };
        ui.p.overlay(
            Rect::new(x, row.y, 1., row.h),
            paper.with_alpha(1. - i / FADE),
        );
    }
}

/// The part of `area` that the contents of the window take.
fn column(area: Rect) -> Rect {
    let width = (area.w - 2. * INSET).min(WIDEST);
    let x = area.x + ((area.w - width) / 2.).round();
    Rect::new(x, area.y, width, area.h)
}

/// The name of a sandbox in `width`.
fn cut(ui: &mut Ui, name: &str, width: f32, style: TextStyle) -> String {
    look::cut_end(name, |text| ui.text(text, style).width <= width)
}

fn tab_area(ui: &Ui, r: Rect) -> Rect {
    if matches!(ui.p.window_frame(), WindowFrame::Client { maximized: true }) {
        Rect::new(r.x, 0., r.w, r.bottom())
    } else {
        r
    }
}

fn tab_id(vm: &str) -> Id {
    Id::of(("vm", vm))
}

/// Buttons from the right end of a line, each as wide as its text.
struct Tools {
    right: f32,
    middle: f32,
}

impl Tools {
    fn take(&mut self, width: f32) -> Rect {
        self.right -= width;
        let at = Rect::new(self.right, self.middle - 14., width, 28.);
        self.right -= 8.;
        at
    }

    fn button(&mut self, ui: &mut Ui, id: Id, label: &str, kind: Kind, enabled: bool) -> bool {
        let width = look::button_width(ui, label);
        look::button(ui, id, self.take(width), label, kind, enabled)
    }
}

/// A folder and how it is doing. A long explanation that does not fit next to the folder goes
/// below it, unless `short`. Returns the height.
fn folder_line(
    ui: &mut Ui,
    r: Rect,
    folder: &Path,
    text: &str,
    attention: bool,
    short: bool,
) -> f32 {
    let t = ui.theme;
    let ink = if attention { t.amber } else { t.muted };
    let style = ui.style().with_size(12.5);
    let mono = style.mono();
    let mut line = r;
    let mark = line.cut_left(16.).center_v(16.);
    line.cut_left(10.);
    ui.p.icon(Icon::Folder.id(), mark, t.muted);
    let path = short_path(folder);
    let width = ui.text(text, style).width.ceil() + 1.;
    let below = !short && ui.text(&path, mono).width + 20. + width > line.w;
    let mut height = r.h;
    let baseline = if below {
        let y = r.bottom() - 9.;
        height += 3. + look::paragraph(ui, (line.x, y), line.w, text, style, ink);
        look::baseline(ui, line, &path, mono)
    } else {
        let state = line.cut_right(width);
        ui.label(state, text, style, ink);
        line.cut_right(20.);
        look::baseline(ui, state, text, style)
    };
    let end = look::path_end(&path, |text| ui.text(text, mono).width <= line.w);
    if end != path {
        ui.tooltip(Id::of(("folder-path", folder)), line, &path);
    }
    look::line(ui, (line.x, baseline), line.w, &end, mono, t.ink);
    height
}

impl Desktop {
    pub fn new(host: Arc<dyn Host>, jobs: Jobs, words: Words) -> Self {
        Self::with_store(host, jobs, words, Store::sample(), true)
    }

    pub fn with_store(
        host: Arc<dyn Host>,
        jobs: Jobs,
        words: Words,
        store: Store,
        sample: bool,
    ) -> Self {
        let store = store.for_jobs(&jobs);
        let browser = Arc::new(OnceLock::new());
        let sidebar = sidebar::Bar::new(store.get().sidebar);
        #[cfg(any(target_os = "macos", windows))]
        scene::focus::listen(&jobs);
        let local = (!sample).then(|| host.guests());
        let access = local.as_ref().and_then(|guests| guests.access());
        let sample_desk = sample.then(|| {
            if host.sample_data() {
                crate::mock::Mock::chats(words)
            } else {
                crate::ai::Desk::sample(words == Words::KO)
            }
        });
        let motion = crate::settings::Motion::new(&jobs);
        let open = menu::start(&jobs, host.clone(), sample, browser.clone());
        let mut session = Session::new(host, jobs, words);
        session.restore_selection(&store);
        session.updates.window = true;
        session.sample = sample;
        let mut desktop = Self {
            motion,
            #[cfg(target_os = "linux")]
            pointer_inside: false,
            open,
            browser,
            session,
            local,
            commands: commands::Page::new(words),
            setup: first::Setup::default(),
            chats: chat::Chats::default(),
            quitting: false,
            waiting_for_windows: false,
            cleaned_up: false,
            last_stop_prompt: None,
            stop_number: 0,
            stop_painted: None,
            stop_ready: None,
            hidden: false,
            remap: None,
            fonts: fonts::Fonts::default(),
            preferences: store.get().clone(),
            hints: Hints::new(store),
            shown_tip: None,
            ignore_guide_enter: false,
            updater: updater::State::default(),
            sidebar,
            nav: Nav::default(),
            guest: inside::State::default(),
            ssh: ssh::Page::default(),
            appearance: None,
            words,
            dialog: None,
            picker: Default::default(),
            tray_stops: VecDeque::new(),
            messages: messages::Messages::default(),
            menu: MenuState::default(),
            main: ScrollState::default(),
            tabs_at: 0.,
            tabs_seen: (None, 0.),
            terms: terminal::Terms::default(),
            logo: Image::png(include_bytes!("../assets/icon.png")).ok(),
            tray: None,
        };
        if let Some(desk) = sample_desk {
            desktop.session.attach_ai(desk);
        } else {
            desktop.chats.access = access.clone();
            desktop.chats.lack = desktop
                .session
                .desktop_ai(desktop.hints.store(), "window", access)
                .err();
        }
        let news = desktop.session.refresh();
        desktop.hear(news);
        let news = desktop.session.load_catalog();
        desktop.hear(news);
        desktop
    }

    pub fn remap_on_open(&mut self, send: Arc<dyn Fn(Msg) + Send + Sync>) {
        self.remap = Some(send);
    }

    fn wake_for_stop(&mut self) -> bool {
        let queued = self.session.take_queued_tray_stop();
        let Some((number, tray)) = self.session.current_stop() else {
            return queued;
        };
        if self.last_stop_prompt == Some(number) || !self.hidden && !tray {
            return queued;
        }
        self.last_stop_prompt = Some(number);
        true
    }

    fn show_again(&mut self, cx: &mut Cx) {
        // Wayland cannot unminimize a toplevel. Show must arrive in a separate event.
        if let Some(send) = &self.remap {
            cx.hide_window();
            send(Msg::Window(WindowEvent::Show));
        } else {
            self.reopen(cx);
        }
    }

    pub fn set_tray(&mut self, tray: Box<dyn TrayView>) {
        self.tray = Some(tray);
        self.show_tray();
    }

    fn dark(&self, ui: &Ui) -> bool {
        self.appearance.unwrap_or(ui.p.system_dark())
    }

    fn has_tray(&self) -> bool {
        self.tray.as_ref().is_some_and(|tray| tray.visible())
    }

    fn show_tray(&mut self) {
        if let Some(tray) = &mut self.tray {
            let snapshot = self.session.snapshot();
            let mut questions = Vec::new();
            if let (Some(s), Some(d)) = (snapshot, self.session.ai.as_ref()) {
                for vm in &s.vms {
                    for _ in d.chats(&vm.id).iter().filter(|head| head.asks > 0) {
                        questions.push(self.words.fill("ai.notice.ask", &[("vm", &vm.name)]));
                    }
                }
            }
            tray.update_version(self.session.updates.latest.clone());
            tray.show_with_questions(snapshot, self.words, questions);
        }
    }

    fn is_chosen(&self, vm: &Vm) -> bool {
        self.session
            .chosen()
            .is_some_and(|chosen| chosen.id == vm.id)
    }

    fn choose(&mut self, vm: String) {
        self.nav.open_sandbox(&vm);
        self.session.choose(vm);
        self.main.to_top();
    }

    // ----- Work -----

    pub fn apply(&mut self, message: Msg) {
        if matches!(message, Msg::Snapshot(_) | Msg::Refreshed(..)) {
            self.update_exit_request();
        }
        if let Msg::Menu(MenuChoice::Stop(id)) = &message
            && !self.can_stop(id)
        {
            return;
        }
        if let Msg::Window(WindowEvent::Folder(id, name, folder)) = message {
            self.command_folder(id, &name, folder);
            return;
        }
        if let Msg::Done {
            action: Action::Start(vm),
            result: Err(_),
            ..
        } = &message
        {
            self.terminal_not_started(vm);
        }
        if matches!(&message, Msg::Commands(reply) if matches!(**reply, crate::session::Reply::Opened(_, Ok(()))))
        {
            self.terminal_opened();
        }
        let chat = matches!(message, Msg::Ai(_) | Msg::Panel(_) | Msg::Update(_));
        let catalog = matches!(&message, Msg::Commands(reply) if matches!(**reply, crate::session::Reply::Catalog(..)));
        let news = self.session.apply(message);
        if catalog && let Some(catalog) = self.session.commands.catalog() {
            self.nav.keep(|page| page.exists(catalog));
        }
        self.hear(news);
        if chat {
            self.show_tray();
        }
    }

    fn act(&mut self, action: Action) {
        let news = self.session.act(action);
        self.hear(news);
    }

    /// Shows what the session has to say.
    fn hear(&mut self, news: Vec<News>) {
        for one in news {
            match one {
                News::Deleted(id) => {
                    self.hints.deleted(&id);
                    self.nav.forget(&id);
                    self.guest.forget(&id);
                }
                News::Read => {
                    self.terminals_read();
                    self.chat_service();
                    if let Some(snapshot) = self.session.snapshot() {
                        self.hints.read(snapshot);
                        self.messages.resolved(&self.session, snapshot);
                    }
                    if matches!(
                        self.session.state(),
                        Some(Err(Trouble::NoCommand | Trouble::Setup(_)))
                    ) {
                        self.close_commands();
                    }
                    self.close_empty_dialog();
                    self.show_tray();
                }
                News::Choices(result) => {
                    if let Some(Dialog::New(form)) = &mut self.dialog {
                        form.choices = Some(result);
                        form.image = 0;
                        form.network = 0;
                    }
                }
                News::Picked { vm, name, folder } => {
                    if self.dialog.is_none() {
                        self.dialog = Some(Dialog::Connect { vm, name, folder });
                    }
                }
                News::Ai(event) => self.chat_news(event),
                News::Said(text, failed) => self.messages.push(text, failed),
                News::Failed(issue) => self.messages.issue(issue),
            }
        }
        self.command_news();
    }

    /// A dialog about something that went away has nothing left to ask.
    fn close_empty_dialog(&mut self) {
        self.tray_stops
            .retain(|id| self.session.stop_question(id).is_some());
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let empty = match &self.dialog {
            Some(Dialog::InstallAgent { vm, .. }) => self
                .session
                .vm(vm)
                .is_none_or(|v| v.state != VmState::Running),
            Some(Dialog::RemoveScreen(vm, _)) => self
                .session
                .vm(vm)
                .is_none_or(|v| v.state != VmState::Running),
            Some(Dialog::Stop(id)) => !self.can_stop(id),
            Some(Dialog::DeleteSshKey(vm)) => self.session.ssh.github(vm).is_none(),
            Some(Dialog::Delete(request)) => {
                self.session.deletion(&request.id).as_ref() != Some(request)
            }
            Some(Dialog::Connect { vm, .. }) => self.session.vm(vm).is_none(),
            Some(Dialog::Conflicts { vm, folder, .. }) => !snapshot
                .folders
                .iter()
                .any(|row| row.vm_id == *vm && row.folder == *folder && !row.conflicts.is_empty()),
            Some(Dialog::Add(add)) => self.session.vm(&add.vm).is_none(),
            Some(Dialog::Review(review)) => self.session.inside.question(&review.key).is_none(),
            Some(
                Dialog::Details(..)
                | Dialog::StopChats
                | Dialog::Language
                | Dialog::New(_)
                | Dialog::Run(_),
            )
            | None => false,
        };
        if empty {
            self.dialog = None;
        }
    }

    /// Ctrl+Tab goes to the next sandbox, with Shift to the one before.
    fn switch_tab(&mut self, ui: &mut Ui) {
        let pressed = ui
            .keys()
            .find(|(_, key)| key.is(NamedKey::Tab) && key.mods.control_key())
            .map(|(i, key)| (i, key.mods.shift_key()));
        let Some((key, back)) = pressed else {
            return;
        };
        ui.consume_key(key);
        ui.open_popup(None);
        ui.focus(None);
        if !matches!(self.nav.page(), Page::Sandbox) {
            if let Some(s) = self.session.snapshot()
                && let Some(vm) = if back { s.vms.last() } else { s.vms.first() }
            {
                self.choose(vm.id.clone());
            }
            return;
        }
        self.session.choose_next(back);
        self.main.to_top();
    }

    // ----- Painting -----

    /// What the sandbox is, as a terminal would say it, and what to do with it.
    fn paint_screen(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let dark = self.dark(ui);
        let window = std::mem::replace(&mut ui.theme, look::screen(dark));
        ui.p.rounded(r, 10., ui.theme.page);
        self.paint_facts(ui, r, vm);
        self.paint_prompt(ui, r.with_h(r.h).cut_bottom(PROMPT), vm);

        let off = vm.state.can_start();
        let free = !self.session.is_busy(&vm.id) && !self.session.opening(&vm.id);
        let mut entries = Vec::new();
        if off {
            entries.push(Entry::new(
                Id::of("menu-terminal"),
                self.words.of(label::ON_AND_TERMINAL),
                free,
            ));
        }
        let icon = Id::of(("sandbox-icon", &vm.id));
        entries.push(Entry::new(
            icon.with("change"),
            self.words.t("icon.change"),
            true,
        ));
        entries.push(Entry::new(
            Id::of("delete"),
            self.words.of(if off {
                label::DELETE_SANDBOX
            } else {
                label::STOP_DELETE_MENU
            }),
            self.session.deletion(&vm.id).is_some(),
        ));
        let at = Rect::new(r.right() - 38., r.y + 10., 28., 28.);
        let tip = self.words.of(label::MORE);
        let chosen = look::menu(
            ui,
            Id::of("more"),
            at,
            (Icon::More, tip),
            &entries,
            self.appearance,
            &mut self.menu,
        );
        if chosen == Some(Id::of("menu-terminal")) {
            ui.focus(None);
            self.show_terminal(&vm.id, true);
        } else if chosen == Some(icon.with("change")) {
            self.picker.open(
                ui,
                self.hints.icons(),
                icon,
                card_icon(r),
                crate::identity::Target::sandbox(vm),
            );
        } else if chosen == Some(Id::of("delete")) {
            self.dialog = self.session.deletion(&vm.id).map(Dialog::Delete);
        }
        ui.theme = window;
    }

    fn paint_facts(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let t = ui.theme;
        let distro = Distro::of(&vm.template);
        let key_color = if lit(vm) {
            rgb(distro.color(true))
        } else {
            look::OFF_LABEL
        };
        let at = card_icon(r);
        self.picker.button(
            ui,
            self.hints.icons(),
            self.words,
            (Id::of(("sandbox-icon", &vm.id)), at),
            crate::identity::Target::sandbox(vm),
            lit(vm),
        );

        let x = at.right() + 34.;
        let mut y = r.y + 28.;
        let mono = ui.style().mono().line_height(20.);
        let big = mono.with_size(17.).weight(600);
        let at = Rect::new(x, y, r.right() - 48. - x, 26.);
        let name = cut(ui, &vm.name, at.w, big);
        ui.label(at, &name, big, t.ink);
        if name != vm.name {
            ui.tooltip(Id::of(("sandbox-name", &vm.id)), at, &vm.name);
        }
        y += 34.;
        let facts = self.words.facts(vm);
        let width = facts
            .iter()
            .fold(0_f32, |width, (key, _)| width.max(ui.text(key, mono).width));
        let value_x = x + width.ceil() + 22.;
        let room = r.right() - 32. - value_x;
        // Every line stands where the terminal font does.
        let base = ui.text("0", mono).baseline;
        for (i, (key, text)) in facts.iter().enumerate() {
            look::line(ui, (x, y + base), width + 1., key, mono, key_color);
            let is_address = i + 1 == facts.len() && vm.ipv4.as_ref() == Some(text);
            if is_address {
                // To be copied into another program.
                let width = ui.text(text, mono).width.ceil() + 2.;
                let at = Rect::new(value_x, y, room.min(width), 20.);
                selectable_line(ui, Id::of("address"), at, text, mono, t.ink);
            } else {
                look::line(ui, (value_x, y + base), room, text, mono, t.ink);
            }
            y += 23.;
        }
    }

    fn paint_prompt(&mut self, ui: &mut Ui, r: Rect, vm: &Vm) {
        let t = ui.theme;
        ui.p.fill(r.with_h(1.), t.line);
        let line = r.inset(32., 1., 12., 0.);
        let working = self.session.is_busy(&vm.id);
        let right = self.sandbox_actions(ui, line, vm, true);
        let mut room = line.with_w(right - 8. - line.x);
        if !working && self.session.boot_log(&vm.id).is_some() {
            let label = self.words.t("power.boot_log");
            let width = look::button_width(ui, label);
            let button = room.cut_right(width).center_v(28.);
            if look::button(ui, Id::of("boot-log"), button, label, Kind::Soft, true) {
                self.open_boot_log(ui, &vm.id);
            }
        }
        if vm.state == VmState::Running && !working {
            let mono = ui.style().mono();
            let end = ui.text(":~$", mono).width;
            let prompt = cut(ui, &vm.name, room.w - 16. - end, mono) + ":~$";
            let width = ui.text(&prompt, mono).width.ceil() + 1.;
            let text = room.with_w(width);
            ui.label(text, &prompt, mono, t.ink);
            let cursor = Rect::new(text.right() + 7., line.y, 8., line.h);
            ui.p.fill(cursor.center_v(16.), t.ink2);
            if !self.session.opening(&vm.id)
                && sidebar::hit(
                    ui,
                    Id::of("shell-prompt"),
                    room,
                    self.words.of(label::TERMINAL),
                )
            {
                ui.focus(None);
                self.show_terminal(&vm.id, true);
            }
        } else {
            let failed = vm.state == VmState::Error && !working;
            let ink = if failed { t.amber } else { t.muted };
            let waiting = self.session.wait_text(vm);
            ui.label(
                room,
                waiting
                    .as_deref()
                    .unwrap_or_else(|| self.session.state_text(vm)),
                ui.style(),
                ink,
            );
        }
    }

    fn sandbox_actions(&mut self, ui: &mut Ui, line: Rect, vm: &Vm, overview: bool) -> f32 {
        let mut tools = Tools {
            right: line.right(),
            middle: line.y + line.h / 2.,
        };
        let working = self.session.is_busy(&vm.id);
        let opening = self.session.opening(&vm.id);
        let free = !working && !opening && !vm.state.moving();
        let off = vm.state.can_start();
        let can = free && (off || vm.state == VmState::Running);
        let label = if (off && opening)
            || vm.state == VmState::Starting
            || matches!(self.session.doing(&vm.id), Some(Action::Start(_)))
        {
            self.words.t("power.turning_on")
        } else {
            self.words.of(if off {
                label::ON_AND_TERMINAL
            } else {
                label::TERMINAL
            })
        };
        let reserved = if overview {
            look::button_width(ui, self.power_label(vm)) + 56.
        } else {
            0.
        };
        let width = look::button_width(ui, label).min((line.w - reserved).max(80.));
        let at = tools.take(width);
        if look::button(ui, Id::of("terminal"), at, label, Kind::Strong, can) {
            ui.focus(None);
            self.show_terminal(&vm.id, true);
        }
        if !can {
            let id = Id::of("terminal-reason");
            ui.p.hitbox(at, id, CursorIcon::Default);
            ui.tooltip(id, at, self.session.state_text(vm));
        }
        if overview {
            let at = tools.take(look::button_width(ui, self.power_label(vm)));
            self.power_button(ui, vm, Id::of(if off { "start" } else { "stop" }), at);
        }
        tools.right
    }

    fn power_label(&self, vm: &Vm) -> &'static str {
        self.words.of(if vm.state.can_start() {
            label::TURN_ON
        } else {
            label::TURN_OFF
        })
    }

    fn power_button(&mut self, ui: &mut Ui, vm: &Vm, id: Id, at: Rect) {
        let off = vm.state.can_start();
        let free = !self.session.opening(&vm.id) && !self.session.is_busy(&vm.id);
        let enabled = free && (off || self.can_stop(&vm.id));
        if !look::button(ui, id, at, self.power_label(vm), Kind::Soft, enabled) {
            return;
        }
        if off {
            self.act(Action::Start(vm.id.clone()));
        } else if self.session.stop_question(&vm.id).is_some() {
            self.ask_to_stop(vm.id.clone());
        } else {
            self.act(Action::Stop(vm.id.clone()));
        }
    }

    fn paint_folders(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) -> f32 {
        let t = ui.theme;
        let style = ui.style();
        let Some(snapshot) = self.session.snapshot() else {
            return 0.;
        };
        let can = snapshot.abilities.folder;
        let error = snapshot.folder_error.clone();
        let rows: Vec<Folder> = snapshot
            .folders
            .iter()
            .filter(|row| row.vm_id == vm.id)
            .cloned()
            .collect();
        let mut y = area.y;
        let startup = self.words.startup_issue(vm);
        for (i, text) in self.session.notices(vm).iter().enumerate() {
            y += if i == 0 { 14. } else { 6. };
            y += selectable_text(
                ui,
                Id::of(("notice", vm.id.as_str(), i)),
                Point::new(area.x, y),
                area.w,
                text,
                style,
                t.amber,
            );
            if let Some(issue) = &startup
                && issue.details.is_some()
                && issue.text == *text
            {
                let at = Rect::new(area.x, y + 4., area.w, 28.);
                if let Some(action) = messages::controls_with_id(
                    ui,
                    at,
                    self.words,
                    issue,
                    Id::of(("startup-details", &vm.id)),
                ) {
                    self.respond(ui, action);
                }
                y += 34.;
            }
        }
        if !can {
            return y - area.y;
        }
        y += 12.;
        ui.label(
            Rect::new(area.x, y, area.w, 36.),
            self.words.of(label::FOLDERS),
            style.with_size(12.),
            t.muted,
        );
        y += 36.;
        if let Some(error) = &error {
            ui.p.fill(Rect::new(area.x, y, area.w, 1.), t.line);
            y += 11.;
            let issue = crate::cli::explain(error, self.words, None);
            y += look::paragraph(ui, (area.x, y), area.w, &issue.text, style, t.amber) + 11.;
            if issue.details.is_some() || issue.repair.is_some() {
                let at = Rect::new(area.x, y, area.w, 28.);
                if let Some(action) = messages::controls(ui, at, self.words, &issue) {
                    self.respond(ui, action);
                }
                y += 34.;
            }
        }
        for row in &rows {
            y += self.paint_folder(ui, Rect::new(area.x, y, area.w, ROW), vm, row);
        }

        // The folder that is being connected, until the command lists it.
        let connecting = match self.session.doing(&format!("connect {}", vm.id)) {
            Some(Action::Connect { folder, .. }) => Some(folder.clone()),
            _ => None,
        };
        let line = Rect::new(area.x, y, area.w, ROW);
        if let Some(folder) = &connecting
            && !rows.iter().any(|row| row.folder == *folder)
        {
            let text = self.words.of(label::COPYING);
            y += folder_line(ui, line, folder, text, false, true);
        }
        let line = Rect::new(area.x, y, area.w, ROW);
        self.paint_connect(ui, line, vm, connecting.is_none());
        y += ROW;
        if rows.is_empty() && connecting.is_none() && error.is_none() {
            let text = self.words.of(label::ABOUT_FOLDERS);
            y += look::paragraph(ui, (area.x + 26., y), area.w - 26., text, style, t.muted);
        }
        y - area.y
    }

    fn paint_folder(&mut self, ui: &mut Ui, r: Rect, vm: &Vm, row: &Folder) -> f32 {
        let mut tools = Tools {
            right: r.right(),
            middle: r.y + r.h / 2.,
        };
        let disconnect = Action::Disconnect {
            vm: vm.id.clone(),
            folder: row.folder.clone(),
        };
        let free = !self.session.is_busy(&key_of(&disconnect));
        // By the folder and not by its place: the list may change under an open menu.
        let id = |what: &str| Id::of((what, &row.folder));
        let entries = [
            Entry::new(
                id("folder-terminal"),
                self.words.of(if vm.state.can_start() {
                    label::ON_AND_TERMINAL_HERE
                } else {
                    label::TERMINAL_HERE
                }),
                free && !self.session.is_busy(&vm.id)
                    && !self.session.opening(&vm.id)
                    && (vm.state.can_start() || vm.state == VmState::Running),
            ),
            Entry::new(id("disconnect"), self.words.of(label::DISCONNECT), free),
        ];
        let at = tools.take(28.);
        let tip = self.words.of(label::MORE);
        let chosen = look::menu(
            ui,
            id("folder-menu"),
            at,
            (Icon::More, tip),
            &entries,
            self.appearance,
            &mut self.menu,
        );
        if chosen == Some(id("folder-terminal")) {
            ui.focus(None);
            self.show_folder_terminal(&vm.id, row.folder.clone());
        } else if chosen == Some(id("disconnect")) {
            self.act(disconnect);
        }
        if !row.conflicts.is_empty() {
            let label = self.words.of(label::RESOLVE);
            if tools.button(ui, id("resolve"), label, Kind::Soft, free) {
                self.dialog = Some(Dialog::Conflicts {
                    vm: vm.id.clone(),
                    folder: row.folder.clone(),
                    keep: 0,
                });
            }
        }
        let (text, attention) = self.words.folder(row);
        let line = r.with_w(tools.right - 2. - r.x);
        let short = !attention || !row.conflicts.is_empty();
        ui.p.fill(r.with_h(1.), ui.theme.line);
        folder_line(ui, line, &row.folder, &text, attention, short)
    }

    fn paint_connect(&mut self, ui: &mut Ui, r: Rect, vm: &Vm, enabled: bool) {
        let t = ui.theme;
        let id = Id::of("connect");
        ui.p.fill(r.with_h(1.), t.line);
        let mut ink = t.ink2;
        if enabled {
            ui.p.hitbox(r, id, CursorIcon::Pointer);
            ui.focusable(id, FocusKind::Activate, r.inset(0., 7., 0., 6.), 5.);
            if ui.hovered(id) {
                ink = t.ink;
            }
        } else {
            ink = ink.with_alpha(0.45);
        }
        let mut line = r;
        let mark = line.cut_left(16.).center_v(16.);
        line.cut_left(10.);
        ui.p.icon(Icon::Plus.id(), mark, ink);
        let label = self.words.of(label::CONNECT_FOLDER);
        ui.label(line, label, ui.style(), ink);
        if enabled && ui.clicked(id) {
            ui.focus(None);
            let title = self.words.of(label::CHOOSE_FOLDER);
            let news = self.session.pick_folder(vm.id.clone(), title);
            self.hear(news);
        }
    }

    /// A message in the middle of `area`.
    fn notice(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        title: &str,
        text: &str,
        action: Option<(&'static str, &'static str, bool)>,
    ) -> bool {
        let t = ui.theme;
        let w = (area.w - 48.).clamp(120., 380.);
        let x = area.x + (area.w - w) / 2.;
        let mut y = area.y + (area.h * 0.26).max(20.);
        if let Some(logo) = self.logo {
            ui.p.image(logo, Rect::new(x, y, 56., 56.));
            y += 72.;
        }
        let style = ui.style();
        let big = style.with_size(17.).weight(600).line_height(24.);
        y += look::paragraph(ui, (x, y), w, title, big, t.ink) + 6.;
        y += look::paragraph(ui, (x, y), w, text, style.line_height(20.), t.ink2) + 18.;
        if let Some(Err(Trouble::Other(raw))) = self.session.state() {
            let issue = crate::cli::explain(raw, self.words, None);
            if issue.details.is_some() || issue.repair.is_some() {
                let at = Rect::new(x, y, w, 28.);
                if let Some(response) = messages::controls(ui, at, self.words, &issue) {
                    self.respond(ui, response);
                    return false;
                }
                y += 36.;
            }
        }
        let Some((key, label, enabled)) = action else {
            return false;
        };
        let width = look::button_width(ui, label);
        let at = Rect::new(x, y, width, 30.);
        look::button(ui, Id::of(key), at, label, Kind::Strong, enabled)
    }

    fn paint_main(&mut self, ui: &mut Ui, mut area: Rect) {
        if let Some(view) = self.session.setup() {
            self.setup_page(ui, area, view);
            return;
        }
        self.setup = first::Setup::default();
        let trouble = match self.session.state() {
            Some(Ok(_)) => None,
            Some(Err(trouble)) => Some(Some(trouble.clone())),
            None => Some(None),
        };
        if let Some(trouble) = trouble {
            let (title, text) = self.words.notice(trouble.as_ref());
            let action = match &trouble {
                Some(Trouble::ServiceOff) if self.session.is_busy(SERVICE) => {
                    Some(("service", self.words.of(label::STARTING_SERVICE), false))
                }
                Some(Trouble::ServiceOff) => {
                    Some(("service", self.words.of(label::START_SERVICE), true))
                }
                Some(Trouble::Other(_)) => Some(("retry", self.words.of(label::TRY_AGAIN), true)),
                Some(Trouble::NoCommand | Trouble::Setup(_)) | None => None,
            };
            if self.notice(ui, area, title, &text, action) {
                if trouble == Some(Trouble::ServiceOff) {
                    self.act(Action::StartService);
                } else {
                    let news = self.session.refresh();
                    self.hear(news);
                }
            }
            return;
        }
        let Some(vm) = self.session.chosen().cloned() else {
            let creating = self.session.is_busy(CREATE);
            let (title, text) = self.words.first();
            let progress = self.session.making().map(|name| {
                let status = self.session.making_text(name);
                match self.session.making_hint() {
                    Some(hint) => format!("{status}. {hint}"),
                    None => status,
                }
            });
            let text = progress.as_deref().unwrap_or(text);
            let label = self.words.of(if creating {
                label::CREATING
            } else {
                label::NEW
            });
            if self.notice(ui, area, title, text, Some(("first", label, !creating))) {
                self.open_new(Size::default());
            }
            return;
        };
        area.cut_top(18.);
        let screen = area.cut_top(FACTS + PROMPT);
        self.paint_screen(ui, column(screen), &vm);
        let mut scroll = std::mem::take(&mut self.main);
        scroll_view(ui, Id::of("main"), area, &mut scroll, |ui, area| {
            let mut row = column(area);
            self.ssh_overview(ui, &mut row, &vm.id);
            let height = row.y - area.y + self.paint_folders(ui, row, &vm);
            // Avoid scrolling just for the padding below the last row.
            if height > area.h {
                height + 14.
            } else {
                height
            }
        });
        self.main = scroll;
    }

    fn paint_dialog(&mut self, ui: &mut Ui) {
        if self.dialog.is_none()
            && let Some((number, heading, text)) = self.session.stop_prompt()
        {
            ui.open_popup(None);
            let id = Id::of("working-dialog").with(number);
            if !self.hidden {
                self.last_stop_prompt = Some(number);
            }
            let (yes, cancel) = self.guarded_stop(ui, id, &heading, &text);
            if yes || cancel {
                let news = self.session.answer_stop(number, yes);
                self.hear(news);
                ui.repaint();
            }
            return;
        }
        while self.dialog.is_none()
            && let Some(id) = self.tray_stops.pop_front()
        {
            if self.can_stop(&id) {
                ui.open_popup(None);
                self.ask_to_stop(id);
            }
        }
        let Some(current) = self.dialog.take() else {
            return;
        };
        let keep = match current {
            Dialog::DeleteSshKey(vm) => self.delete_ssh_key(ui, vm),
            Dialog::RemoveScreen(vm, problem) => self.remove_screen(ui, vm, problem),
            Dialog::StopChats => self.stop_chats(ui),
            Dialog::Details(raw, scroll) => self.details_dialog(ui, raw, scroll),
            Dialog::InstallAgent {
                vm,
                provider,
                update,
                details,
            } => self.install_dialog(ui, vm, provider, update, details),
            Dialog::Add(add) => self.add_dialog(ui, add),
            Dialog::Review(review) => self.review_dialog(ui, review),
            Dialog::Language => self.language_dialog(ui),
            Dialog::New(form) => self.new_dialog(ui, form),
            Dialog::Run(question) => self.run_dialog(ui, question),
            Dialog::Stop(id) => self.stop_dialog(ui, id),
            Dialog::Delete(request) => self.delete_dialog(ui, request),
            Dialog::Connect { vm, name, folder } => self.connect_dialog(ui, vm, name, folder),
            Dialog::Conflicts { vm, folder, keep } => self.conflict_dialog(ui, vm, folder, keep),
        };
        // An inline job may have opened the next dialog already.
        if self.dialog.is_none() {
            self.dialog = keep;
        }
        if self.dialog.is_none() && !self.tray_stops.is_empty() {
            ui.repaint();
        }
    }

    /// The two buttons of a dialog: (confirmed, cancelled).
    fn confirm(
        &self,
        ui: &mut Ui,
        r: Rect,
        y: f32,
        label: &str,
        kind: Kind,
        enabled: bool,
    ) -> (bool, bool) {
        self.confirm_buttons(
            ui,
            r,
            y,
            (label, kind),
            enabled,
            [Id::of("confirm"), Id::of("cancel")],
        )
    }

    fn confirm_buttons(
        &self,
        ui: &mut Ui,
        r: Rect,
        y: f32,
        (label, kind): (&str, Kind),
        enabled: bool,
        ids: [Id; 2],
    ) -> (bool, bool) {
        let cancel = self.words.of(label::CANCEL);
        let widths = [label, cancel].map(|label| look::button_width(ui, label));
        let rects = buttons_row(r.x, y, r.w, &widths);
        let yes = look::button(ui, ids[0], rects[0], label, kind, enabled);
        let no = look::button(ui, ids[1], rects[1], cancel, Kind::Soft, true);
        (yes, no)
    }

    fn can_stop(&self, id: &str) -> bool {
        !self.session.is_busy(id)
            && self
                .session
                .vm(id)
                .is_some_and(|vm| matches!(vm.state, VmState::Running | VmState::Paused))
    }

    fn ask_to_stop(&mut self, id: String) {
        self.stop_number += 1;
        self.dialog = Some(Dialog::Stop(id));
    }

    pub fn advance_stop(&mut self, now: std::time::Instant) -> bool {
        self.stop_ready.take_if(|ready| *ready <= now).is_some()
    }

    fn guarded_stop(&mut self, ui: &mut Ui, id: Id, heading: &str, text: &str) -> (bool, bool) {
        if self.stop_painted != Some(id) {
            self.stop_painted = Some(id);
            self.stop_ready = Some(ui.now() + std::time::Duration::from_millis(700));
            ui.focus(Some(id.with("cancel")));
        }
        if let Some(ready) = self.stop_ready {
            ui.repaint_at(ready);
        }
        Self::question(ui, id, heading, text, |ui, r, y| {
            self.confirm_buttons(
                ui,
                r,
                y,
                (self.words.of(label::TURN_OFF), Kind::Strong),
                self.stop_ready.is_none(),
                [id.with("confirm"), id.with("cancel")],
            )
        })
    }

    fn stop_dialog(&mut self, ui: &mut Ui, id: String) -> Option<Dialog> {
        let (heading, text) = self.session.stop_question(&id)?;
        if !self.can_stop(&id) {
            return None;
        }
        let key = Id::of("stop-dialog").with(self.stop_number);
        let (yes, cancel) = self.guarded_stop(ui, key, &heading, &text);
        if yes {
            let news = self.session.confirmed_stop(&id);
            self.hear(news);
            return None;
        }
        (!cancel).then_some(Dialog::Stop(id))
    }

    fn delete_dialog(&mut self, ui: &mut Ui, request: crate::session::Deletion) -> Option<Dialog> {
        if self.session.deletion(&request.id).as_ref() != Some(&request) {
            return None;
        }
        let (heading, text) = self.session.delete_question(&request.id, &request.name);
        let (yes, cancel) = self.sandbox_question(
            ui,
            "delete-dialog",
            &heading,
            &text,
            if request.stop {
                label::STOP_DELETE
            } else {
                label::DELETE
            },
            Kind::Danger,
        );
        if yes {
            let news = self.session.confirm_delete(&request);
            self.hear(news);
            return None;
        }
        (!cancel).then_some(Dialog::Delete(request))
    }

    fn sandbox_question(
        &self,
        ui: &mut Ui,
        key: &str,
        heading: &str,
        text: &str,
        label: Text,
        kind: Kind,
    ) -> (bool, bool) {
        Self::question(ui, Id::of(key), heading, text, |ui, r, y| {
            self.confirm(ui, r, y, self.words.of(label), kind, true)
        })
    }

    fn question(
        ui: &mut Ui,
        id: Id,
        heading: &str,
        text: &str,
        buttons: impl FnOnce(&mut Ui, Rect, f32) -> (bool, bool),
    ) -> (bool, bool) {
        let t = ui.theme;
        let mut answer = (false, false);
        let width = 420_f32.min(ui.bounds().w - 32.);
        let escape = dialog(ui, id, width, |ui, r| {
            let mut y = r.y + title(ui, r, heading);
            let style = ui.style();
            y += look::paragraph(ui, (r.x, y), r.w, text, style, t.ink2) + 20.;
            answer = buttons(ui, r, y);
            y + 32. - r.y
        });
        (answer.0, escape || answer.1)
    }

    fn connect_dialog(
        &mut self,
        ui: &mut Ui,
        vm: String,
        name: String,
        folder: PathBuf,
    ) -> Option<Dialog> {
        let t = ui.theme;
        let mut answer = (false, false);
        let width = 460_f32.min(ui.bounds().w - 32.);
        let escape = dialog(ui, Id::of("connect-dialog"), width, |ui, r| {
            let mut y = r.y;
            let (heading, texts) = self.words.connect(&name);
            y += title(ui, r, &heading);
            let style = ui.style();
            let mono = style.mono().with_size(13.);
            y += look::paragraph(ui, (r.x, y), r.w, &short_path(&folder), mono, t.ink) + 12.;
            for text in texts {
                y += look::paragraph(ui, (r.x, y), r.w, text, style, t.ink2) + 8.;
            }
            y += 12.;
            answer = self.confirm(ui, r, y, self.words.of(label::CONNECT), Kind::Strong, true);
            y + 32. - r.y
        });
        if answer.0 {
            self.act(Action::Connect { vm, folder });
            return None;
        }
        (!escape && !answer.1).then_some(Dialog::Connect { vm, name, folder })
    }

    fn conflict_dialog(
        &mut self,
        ui: &mut Ui,
        vm: String,
        folder: PathBuf,
        mut keep: usize,
    ) -> Option<Dialog> {
        let t = ui.theme;
        let row = self
            .session
            .snapshot()?
            .folders
            .iter()
            .find(|row| row.vm_id == vm && row.folder == folder)?;
        let path = row.conflicts.first()?.path.clone();
        let count = row.conflicts.len() as u64 + row.more_conflicts;
        let free = !self.session.is_busy(&format!("resolve {vm}"));
        let mut answer = (false, false);
        let width = 460_f32.min(ui.bounds().w - 32.);
        let escape = dialog(ui, Id::of("conflict-dialog"), width, |ui, r| {
            let style = ui.style();
            let mut y = r.y;
            let (heading, text) = self.words.conflict(count);
            y += title(ui, r, heading);
            let mono = style.mono().with_size(13.);
            y += look::paragraph(ui, (r.x, y), r.w, &path, mono, t.ink) + 6.;
            y += look::paragraph(ui, (r.x, y), r.w, &text, style, t.ink2) + 12.;
            let sides = [Keep::Computer, Keep::Sandbox].map(|keep| self.words.keep(keep));
            let options = sides.each_ref().map(|(name, _)| *name);
            let at = Rect::new(r.x, y, r.w, 60.);
            if let Some(i) = radio_group(ui, Id::of("keep"), at, 30., &options, keep) {
                keep = i;
            }
            y += 68.;
            let text = &sides[keep].1;
            y += look::paragraph(ui, (r.x, y), r.w, text, style, t.ink2) + 20.;
            let label = self
                .words
                .of(if free { label::KEEP } else { label::KEEPING });
            answer = self.confirm(ui, r, y, label, Kind::Strong, free);
            y + 32. - r.y
        });
        if answer.0 {
            let action = Action::Resolve {
                vm: vm.clone(),
                file: folder.join(&path),
                keep: if keep == 0 {
                    Keep::Computer
                } else {
                    Keep::Sandbox
                },
            };
            // Stays for the next file; `close_empty_dialog` closes it after the last.
            self.dialog = Some(Dialog::Conflicts { vm, folder, keep });
            self.act(action);
            return None;
        }
        (!escape && !answer.1).then_some(Dialog::Conflicts { vm, folder, keep })
    }
}

fn title(ui: &mut Ui, r: Rect, text: &str) -> f32 {
    let style = ui.style().with_size(15.).weight(600).line_height(22.);
    let ink = ui.theme.ink;
    look::paragraph(ui, (r.x, r.y), r.w, text, style, ink) + 12.
}

impl UiApp for Desktop {
    type Message = Msg;

    fn ui(&mut self, ui: &mut Ui) {
        while let Some(reply) = self.session.inline_reply() {
            self.apply(reply);
        }
        self.fonts.apply(ui, self.words.lang);
        self.update_frame(ui);
        #[cfg(target_os = "linux")]
        {
            let inside = ui.pointer().is_some();
            if inside && !self.pointer_inside {
                self.motion.refresh();
            }
            self.pointer_inside = inside;
        }
        if self.session.ai.is_some() {
            ui.wake_at(ui.now() + std::time::Duration::from_millis(100));
        }
        let mut r = ui.bounds();
        ui.p.fill(r, ui.theme.page);
        let dark = self.dark(ui);
        // A program in the sandbox gets Ctrl with its letters, and every key without Cmd.
        let terminal = self.terminal_keys(ui);
        let guest_keyboard =
            (self.chats.screen.focused(ui) || terminal) && !cfg!(target_os = "macos");
        if !guest_keyboard && !self.quitting && ui.shortcut('q', false) {
            if self.session.unfinished().is_some() {
                self.quitting = true;
                ui.open_popup(None);
                ui.focus(None);
            } else if self.close_windows() {
                ui.p.quit();
            }
        }
        if self.dialog.is_none() && !self.quitting && !(terminal && guest_keyboard) {
            if self.nav.page() == &Page::Sandbox && ui.shortcut('j', false) {
                self.toggle_chat(ui);
            } else if ui.shortcut('k', false) {
                self.open_commands(ui);
            } else if !terminal && self.nav.page() != &Page::Sandbox && ui.shortcut('w', false) {
                self.close_commands();
                ui.open_popup(None);
                ui.focus(None);
            } else if !self.chats.screen.focused(ui)
                && !terminal
                && (self.nav.page() != &Page::Sandbox || self.hints.guide().is_none())
            {
                self.switch_tab(ui);
            }
        }
        if self.hints.guide().is_some()
            && self.nav.page() == &Page::Sandbox
            && self.session.snapshot().is_some()
        {
            self.paint_tabs(ui, r.cut_top(TABS));
            self.paint_guide(ui, r);
        } else {
            self.paint_sidebar(ui, &mut r);
            self.with_chat(ui, r);
        }
        if let Some(desk) = self.session.ai.as_mut() {
            self.chats.screen.finish(desk);
        }
        self.inside_news(ui);
        let raised = look::raised(dark);
        let window = std::mem::replace(&mut ui.theme, raised);
        if self.quitting {
            self.quit_dialog(ui);
        } else {
            self.paint_dialog(ui);
            self.picker.paint(ui, self.words, self.hints.store_mut());
        }
        ui.theme = window;
        // A held Enter can follow the user back from a terminal.
        let menu_open = ui.p.focused().is_some_and(|id| ui.popup_open(id));
        let modal = self.quitting || self.dialog.is_some() || self.session.current_stop().is_some();
        if !modal
            && self.nav.page() == &Page::Sandbox
            && self
                .session
                .chosen()
                .is_none_or(|vm| self.nav.section(&vm.id) == Section::Overview)
            && !self.chat_open()
            && !self.work_open()
            && !menu_open
            && !self.messages.keeps_focus(ui)
            && !ui.focus_visible()
            && !ui.has_focus(Id::of("address"))
            && !ui.p.focused().is_some_and(|id| ui.selection(id).is_some())
        {
            ui.focus(None);
        }
        let shown = std::mem::take(&mut self.guest.shown);
        if let Some(action) = self.messages.paint(ui, self.words, modal, &shown, |id| {
            self.session.vm(id).map(|vm| {
                (
                    self.hints
                        .icons()
                        .get(&crate::identity::Target::sandbox(vm)),
                    lit(vm),
                )
            })
        }) {
            self.respond(ui, action);
        }
        #[cfg(target_os = "linux")]
        if matches!(
            ui.p.window_frame(),
            WindowFrame::Client { maximized: false }
        ) {
            let mut bounds = ui.bounds();
            ui.on_layer(layer::WINDOW_CONTROLS, |ui| {
                ui.p.overlay(bounds.cut_top(1.), raised.line);
                ui.p.overlay(bounds.cut_bottom(1.), raised.line);
                ui.p.overlay(bounds.cut_left(1.), raised.line);
                ui.p.overlay(bounds.cut_right(1.), raised.line);
            });
        }
    }

    fn message(&mut self, message: Msg, cx: &mut Cx) {
        match message {
            Msg::Window(WindowEvent::ProgramIcon(key, image)) => {
                self.guest.icons.insert(key, image);
            }
            Msg::ReducedMotion(reduced) => {
                self.updater.reduced = Some(reduced);
                for card in [
                    &mut self.commands.film,
                    &mut self.ssh.film,
                    &mut self.guest.containers,
                    &mut self.guest.apps,
                    &mut self.chats.pages.all,
                    &mut self.chats.pages.new,
                    &mut self.chats.pages.scope,
                    &mut self.chats.pages.accounts,
                ]
                .into_iter()
                .flatten()
                {
                    if card.reduced != reduced {
                        card.reduced = reduced;
                        card.pause();
                    }
                }
                if let Some(player) = &mut self.commands.player {
                    player.motion(reduced);
                }
            }
            Msg::Window(WindowEvent::Show) => self.reopen(cx),
            Msg::Window(WindowEvent::WindowsClosed(yes)) => {
                if self.waiting_for_windows && self.answer_quit(yes) {
                    cx.quit();
                }
            }
            Msg::Menu(MenuChoice::Update) => {
                self.open_group("update");
                self.show_again(cx);
            }
            Msg::Menu(MenuChoice::Open) => self.show_again(cx),
            Msg::Menu(MenuChoice::Quit) => self.ask_to_quit(cx),
            Msg::Menu(MenuChoice::Terminal(vm)) => {
                cx.focus(None);
                self.ignore_guide_enter = self.hints.guide().is_some();
                self.show_terminal(&vm, true);
                self.show_again(cx);
            }
            Msg::Window(WindowEvent::Failed(error)) => self.messages.push(error, true),
            Msg::Window(WindowEvent::Appearance(dark)) => self.appearance = dark,
            other => {
                let tray = match &other {
                    Msg::Menu(MenuChoice::Stop(id)) => Some(id.clone()),
                    _ => None,
                };
                self.apply(other);
                if self.session.updates.close && self.close_windows() {
                    cx.quit();
                    return;
                }
                let waiting = tray.is_some_and(|id| self.session.mark_tray_stop(&id));
                if self.wake_for_stop() || waiting {
                    self.show_again(cx);
                }
                if let Some(id) = self.session.take_stop_question() {
                    self.show_again(cx);
                    if !self.tray_stops.contains(&id)
                        && !matches!(&self.dialog, Some(Dialog::Stop(current)) if *current == id)
                    {
                        self.tray_stops.push_back(id);
                    }
                }
            }
        }
        cx.notify();
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        let now = std::time::Instant::now();
        if self.session.ai.is_some() {
            cx.wake_at(now + std::time::Duration::from_millis(100));
        }
        let screen = self
            .session
            .ai
            .as_mut()
            .is_some_and(|desk| self.chats.screen.tick(cx, desk));
        screen | self.advance_chats(now) | self.advance_stop(now) | self.messages.expire(now)
    }

    fn theme(&self, system_dark: bool) -> Theme {
        look::window(self.appearance.unwrap_or(system_dark))
    }

    fn reopen(&mut self, cx: &mut Cx) {
        if self.hidden {
            self.motion.refresh();
        }
        self.hidden = false;
        cx.show_window();
    }

    fn close_requested(&mut self, cx: &mut Cx) {
        if let Some(desk) = self.session.ai.as_mut() {
            self.chats.screen.disconnect(desk);
        }
        // The tray brings the window back; without one, closing ends the app.
        if self.has_tray() {
            self.hidden = true;
            if let Some(player) = &mut self.commands.player {
                player.pause();
            }
            self.session.inside.pause(std::time::Instant::now());
            cx.hide_window();
        } else {
            self.ask_to_quit(cx);
        }
    }
}

#[cfg(test)]
#[test]
fn a_second_click_cannot_confirm_the_next_package_question() {
    use podbag_ui::testing::Harness;
    use podbag_ui::ui::UiView;

    let host = Arc::new(crate::mock::Mock::sample());
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    app.session.foreign_write("1", None);
    app.session.foreign_write("3", None);
    let (first, ..) = app.session.stop_prompt().unwrap();
    let mut h = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
    let id = Id::of("working-dialog").with(first);
    assert_eq!(h.focused(), Some(id.with("cancel")));
    assert!(h.hitbox(id.with("confirm")).is_none());
    let ready = h.view().app.stop_ready.unwrap();
    assert!(h.view_mut().app.advance_stop(ready));
    h.repaint();
    let button = h.hitbox(id.with("confirm")).unwrap();
    let at = Point::new(button.x + button.w / 2., button.y + button.h / 2.);
    h.click(at);
    let (second, ..) = h.view().app.session.stop_prompt().unwrap();
    let next = Id::of("working-dialog").with(second);
    assert_ne!(first, second);
    assert_eq!(h.focused(), Some(next.with("cancel")));
    assert!(h.hitbox(id.with("cancel")).is_none());
    assert!(h.hitbox(next.with("confirm")).is_none());
    h.click(at);
    assert_eq!(h.view().app.session.stop_prompt().unwrap().0, second);
    h.click_id(next.with("cancel"));
    assert!(h.view().app.session.stop_prompt().is_none());
    assert_eq!(host.asked(), [Action::Stop("1".into())]);
}

#[cfg(test)]
fn consecutive_stop_questions(first_from_tray: bool) {
    use crate::guest::apps::Act;
    use podbag_ui::testing::Harness;
    use podbag_ui::ui::UiView;

    let host = Arc::new(crate::mock::Mock::sample());
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    let pages = &mut app.session.inside;
    let first = first_from_tray.then(|| pages.plan("1", Act::Update(None)).unwrap());
    let second = pages.plan("3", Act::Update(None)).unwrap();
    let _replies = pages.hold_replies();
    assert!(pages.go(&second));
    if let Some(key) = first {
        assert!(pages.go(&key));
    } else {
        app.session.foreign_write("1", None);
    }
    let mut h = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
    if first_from_tray {
        h.message(Msg::Menu(MenuChoice::Stop("1".into())));
    }
    h.message(Msg::Menu(MenuChoice::Stop("3".into())));
    let first = Id::of(if first_from_tray {
        "stop-dialog"
    } else {
        "working-dialog"
    })
    .with(1_u64);
    assert_eq!(h.focused(), Some(first.with("cancel")));
    assert!(h.hitbox(first.with("confirm")).is_none());
    let ready = h.view().app.stop_ready.unwrap();
    assert!(
        !h.view_mut()
            .app
            .advance_stop(ready - std::time::Duration::from_millis(1))
    );
    assert!(h.view_mut().app.advance_stop(ready));
    h.repaint();
    let button = h.hitbox(first.with("confirm")).unwrap();
    let at = Point::new(button.x + button.w / 2., button.y + button.h / 2.);
    h.click(at);
    assert_eq!(host.asked(), [Action::Stop("1".into())]);
    assert!(h.shows("Packages are being changed in web-test."));
    let next = Id::of("stop-dialog").with(if first_from_tray { 2_u64 } else { 1_u64 });
    assert_eq!(h.focused(), Some(next.with("cancel")));
    assert!(h.hitbox(first.with("confirm")).is_none());
    h.click(at);
    assert_eq!(host.asked(), [Action::Stop("1".into())]);
    assert!(h.hitbox(next.with("confirm")).is_none());
    h.click_id(next.with("cancel"));
    assert!(!h.shows("Packages are being changed in web-test."));
}

#[cfg(test)]
#[test]
fn a_double_click_on_a_package_question_cannot_answer_the_tray_question() {
    consecutive_stop_questions(false);
}

#[cfg(test)]
#[test]
fn a_double_click_on_a_tray_question_cannot_answer_the_next_tray_question() {
    consecutive_stop_questions(true);
}

#[cfg(test)]
#[test]
fn a_tray_probe_behind_another_question_raises_the_window_once() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.session.foreign_write("1", None);
    let first = app.session.stop_prompt().unwrap().0;
    app.last_stop_prompt = Some(first);
    let number = app.session.pending_probe("3", None).unwrap();
    assert!(!app.session.mark_tray_stop("3"));
    assert!(!app.wake_for_stop());
    app.apply(Msg::CheckedStop {
        number,
        active: vec!["3".into()],
    });
    assert!(app.wake_for_stop());
    assert!(!app.wake_for_stop());
    assert_eq!(app.session.stop_prompt().unwrap().0, first);
    let _ = app.session.answer_stop(first, false);
    assert_eq!(app.session.stop_prompt().unwrap().0, number);
    assert!(!app.wake_for_stop());
}

#[cfg(test)]
#[test]
fn a_tray_action_brings_back_a_waiting_question_even_behind_another_window() {
    use podbag_ui::testing::Harness;
    use podbag_ui::ui::UiView;
    let host = Arc::new(crate::mock::Mock::sample());
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    let (sender, events) = std::sync::mpsc::channel();
    app.remap_on_open(Arc::new(move |message| sender.send(message).unwrap()));
    app.session.foreign_write("1", None);
    let mut h = Harness::new(UiView::new(app), SIZE.0, SIZE.1);
    for choice in [
        MenuChoice::Stop("1".into()),
        MenuChoice::Terminal("1".into()),
    ] {
        h.message(Msg::Menu(choice));
        assert!(matches!(
            events.try_recv(),
            Ok(Msg::Window(WindowEvent::Show))
        ));
        h.message(Msg::Window(WindowEvent::Show));
        assert!(events.try_recv().is_err());
    }
    assert!(host.asked().is_empty());
}

#[cfg(test)]
#[test]
fn only_a_tray_question_raises_an_open_window_before_its_first_paint() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    app.session.foreign_write("1", None);
    assert!(!app.wake_for_stop());
    assert!(app.last_stop_prompt.is_none());
    assert!(app.session.mark_tray_stop("1"));
    assert!(app.wake_for_stop());
    assert!(!app.wake_for_stop());
}

#[cfg(test)]
#[test]
fn a_hidden_window_comes_back_once_for_each_stop_question() {
    let mut app = Desktop::new(
        Arc::new(crate::mock::Mock::sample()),
        Jobs::Inline,
        Words::EN,
    );
    let _ = app.session.refresh();
    app.hidden = true;
    app.session.foreign_write("1", None);
    assert!(app.wake_for_stop());
    assert!(!app.wake_for_stop());
    let (number, ..) = app.session.stop_prompt().unwrap();
    let _ = app.session.answer_stop(number, false);
    app.session.foreign_write("1", None);
    assert!(app.wake_for_stop());
    assert!(!app.wake_for_stop());
}

#[cfg(test)]
#[test]
fn only_a_confirmed_deletion_forgets_the_sandbox_section() {
    use crate::nav::Section;
    let host = Arc::new(crate::mock::Mock::sample());
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    app.nav.show("2", Section::Images);
    for (error, expected) in [
        (Some("busy".into()), Section::Images),
        (None, Section::Overview),
    ] {
        *host.failure.lock().unwrap() = error;
        let request = app.session.deletion("2").unwrap();
        let news = app.session.confirm_delete(&request);
        app.hear(news);
        assert_eq!(app.nav.section("2"), expected);
    }
}

#[cfg(test)]
#[test]
fn power_races_while_an_agent_needs_the_sandbox_leave_the_start_alone() {
    let host = Arc::new(crate::mock::Mock::sample());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Starting;
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    app.chat_news(crate::ai::News::AiNeedsOn { vm: "1".into() });
    assert!(host.asked().is_empty());
}

#[cfg(test)]
#[test]
fn power_races_keep_one_requested_install_until_the_sandbox_is_on() {
    let host = Arc::new(crate::mock::Mock::sample());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Starting;
    let mut app = Desktop::new(host.clone(), Jobs::Inline, Words::EN);
    let p = crate::ai::Provider::Claude;
    for _ in 0..2 {
        app.account_action("1", p, crate::session::AccountAction::Install);
    }
    assert!(host.asked().is_empty());
    host.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Running;
    app.apply(Msg::Snapshot(host.snapshot()));
    let desk = app.session.ai.as_mut().unwrap();
    assert!(desk.preparing("1", p));
    desk.cancel_setup("1", p);
    app.apply(Msg::Snapshot(host.snapshot()));
    assert!(!app.session.ai.as_ref().unwrap().preparing("1", p));
}
