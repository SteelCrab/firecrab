//! The terminals of a sandbox inside the window: a strip of chips above the one in use.
mod input;
mod paint;
mod shapes;

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::chips::{self, Chip, Picked};
use super::*;
use crate::ai::Provider;
use crate::guest::shell::Place;
use crate::look::Mark;
use crate::terminals::{Frame, Key, Kind as Program, LIMIT, Row, Size, State, Terminals};
use input::{Asked, Input};

const FRAME: Duration = Duration::from_nanos(16_666_667);
const STRIP: f32 = 34.;
const MARGIN: f32 = 12.;
const PADDING: f32 = 10.;
const FONT: f32 = 13.;
/// Until a paint gives the size.
const FIRST: Size = Size { rows: 24, cols: 80 };

fn field(vm: &str) -> Id {
    Id::of(("terminal-screen", vm))
}

/// Where the cells of a terminal are in the window.
pub(super) struct Grid {
    origin: Point,
    cell: f32,
    line: f32,
    size: Size,
    scale: f32,
}

/// The way back from a sign-in, while the person stays on its terminal.
struct Back {
    vm: String,
    key: Key,
    provider: Provider,
    page: Page,
    section: Option<(String, Section)>,
    /// It ended while it was shown: the person did not move away.
    ended_here: bool,
}

enum Outside {
    Folder(PathBuf),
    Program(Box<menu::Open>),
}

#[derive(Default)]
pub(super) struct Terms {
    outside: Option<(String, Outside)>,
    /// The terminal in use in each sandbox.
    chosen: HashMap<String, Key>,
    /// Sandboxes turning on for a terminal.
    waiting: HashMap<String, Program>,
    /// The sandbox whose terminal takes the focus at its next paint.
    focus: Option<String>,
    /// Sandboxes whose terminal opened by itself once they turned on: it takes the keys
    /// unless a dialog or a field where the person types has them.
    alone: HashSet<String>,
    frames: HashMap<Key, Frame>,
    built: Option<Instant>,
    sizes: HashMap<String, Size>,
    strips: HashMap<String, chips::Strip>,
    back: Option<Back>,
    input: Input,
}

impl Desktop {
    /// Terminals for tests and pictures, which bring their own sandbox.
    pub fn set_terminals(&mut self, terminals: Terminals) {
        self.session.terminals = terminals;
    }

    /// Whether a sandbox terminal can be shown in this app.
    pub(super) fn terminals_here(&self) -> bool {
        self.session.terminals.ready()
    }

    /// A terminal of the chosen sandbox has the keys.
    pub(super) fn terminal_keys(&self, ui: &Ui) -> bool {
        ui.has_focus(Id::of("command-terminal"))
            || self
                .session
                .chosen()
                .is_some_and(|vm| ui.has_focus(field(&vm.id)))
    }

    /// The terminal used last, or a new one. With `start` a sandbox that is off turns on first.
    pub(super) fn show_terminal(&mut self, vm: &str, start: bool) {
        self.show_shell(vm, start, None);
    }

    pub(super) fn show_folder_terminal(&mut self, vm: &str, folder: PathBuf) {
        self.show_shell(vm, true, Some(folder));
    }

    fn show_shell(&mut self, vm: &str, start: bool, folder: Option<PathBuf>) {
        let Some(state) = self.session.vm(vm).map(|v| v.state) else {
            return;
        };
        self.go_to_terminals(vm);
        if !self.terminals_here() {
            self.terms.outside = folder.map(|path| (vm.into(), Outside::Folder(path)));
            return;
        }
        let kind = folder.map_or(Program::Shell, Program::Folder);
        if state.can_start() && start && !self.session.is_busy(vm) {
            self.terms.waiting.insert(vm.into(), kind);
            self.act(Action::Start(vm.into()));
            return;
        }
        if state != VmState::Running {
            return;
        }
        if kind != Program::Shell || self.session.terminals.rows(vm).is_empty() {
            self.open_terminal(vm, kind);
        }
        self.terms.focus = Some(vm.into());
    }

    fn go_to_terminals(&mut self, vm: &str) {
        self.chats.rooms.entry(vm.to_owned()).or_default().work = false;
        if self.session.chosen().is_none_or(|v| v.id != vm) {
            self.choose(vm.to_owned());
        }
        self.nav.show(vm, Section::Terminal);
    }

    fn open_terminal(&mut self, vm: &str, kind: Program) -> Option<Key> {
        let place: Place = self.session.vm(vm)?.into();
        let size = self.terms.sizes.get(vm).copied().unwrap_or(FIRST);
        match self
            .session
            .terminals
            .open_for(&place, kind, size, self.words)
        {
            Ok(key) => {
                self.terms.chosen.insert(vm.into(), key);
                self.terms.focus = Some(vm.into());
                Some(key)
            }
            Err(text) => {
                self.messages.push(self.words.t(text).into(), true);
                None
            }
        }
    }

    fn close_terminal(&mut self, vm: &str, key: Key) {
        let rows = self.session.terminals.rows(vm);
        let i = rows.iter().position(|r| r.id == key);
        self.session.terminals.close(key);
        self.terms.frames.remove(&key);
        if self.terms.back.as_ref().is_some_and(|b| b.key == key) {
            self.terms.back = None;
            if let Some(desk) = &mut self.session.ai {
                desk.refresh_agents(vm);
            }
        }
        if self.terms.chosen.get(vm) != Some(&key) {
            return;
        }
        let next = i.and_then(|i| rows.get(i + 1).or_else(|| rows.get(i.checked_sub(1)?)));
        match next {
            Some(row) => {
                self.terms.chosen.insert(vm.into(), row.id);
                self.terms.focus = Some(vm.into());
            }
            None => {
                self.terms.chosen.remove(vm);
            }
        }
    }

    /// A container's shell, on its own chip.
    pub(super) fn container_terminal(
        &mut self,
        vm: &str,
        container: String,
        command: std::process::Command,
    ) {
        self.go_to_terminals(vm);
        if self.terminals_here() {
            self.open_terminal(vm, Program::Container(container));
        } else {
            let job = menu::Open::Shell(command, container, self.words);
            self.terms.outside = Some((vm.into(), Outside::Program(Box::new(job))));
        }
    }

    /// A sign-in opens the tab even when the service cannot provide a terminal here.
    pub fn sign_in(&mut self, vm: &str, provider: Provider) -> bool {
        let Some(sandbox) = self.session.vm(vm) else {
            return false;
        };
        if !self.terminals_here() {
            self.terms.outside = crate::ai::setup::login_line(provider).map(|line| {
                let job = menu::Open::Login(sandbox.into(), line, self.words);
                (vm.into(), Outside::Program(Box::new(job)))
            });
            self.go_to_terminals(vm);
            return true;
        }
        let page = self.nav.page().clone();
        let section = self
            .session
            .chosen()
            .map(|v| (v.id.clone(), self.nav.section(&v.id)));
        if let Some(old) = self.terms.back.take() {
            self.close_terminal(&old.vm.clone(), old.key);
        }
        self.go_to_terminals(vm);
        if let Some(key) = self.open_terminal(vm, Program::SignIn(provider)) {
            self.terms.back = Some(Back {
                vm: vm.into(),
                key,
                provider,
                page,
                section,
                ended_here: false,
            });
        }
        true
    }

    /// The agent is signed in: its terminal closes, and the page from before comes back if
    /// the person still looks at that terminal.
    pub fn signed_in(&mut self, vm: &str, provider: Provider) {
        let Some(back) = self
            .terms
            .back
            .take_if(|b| b.vm == vm && b.provider == provider)
        else {
            return;
        };
        let here = self.nav.page() == &Page::Sandbox
            && self.session.chosen().is_some_and(|v| v.id == vm)
            && self.nav.section(vm) == Section::Terminal
            && (self.terms.chosen.get(vm) == Some(&back.key) || back.ended_here);
        self.close_terminal(vm, back.key);
        if !here {
            return;
        }
        match back.page {
            Page::Usage => self.nav.usage(),
            Page::Sandbox => {
                if let Some((id, section)) = back.section {
                    if self.session.vm(&id).is_some() {
                        self.choose(id.clone());
                    }
                    self.nav.show(&id, section);
                }
            }
            Page::Manage(group) => self.nav.manage(group),
            Page::Containers(tab) => self.nav.containers(tab),
            Page::Apps(shelf) => self.nav.apps(shelf),
            Page::Search => self.nav.search(),
            Page::Command { path } => self.nav.command(path),
        }
    }

    /// A new list of sandboxes: what waited for its sandbox opens, the rest is forgotten.
    pub(super) fn terminals_read(&mut self) {
        let waiting: Vec<String> = self.terms.waiting.keys().cloned().collect();
        for vm in waiting {
            match self.session.vm(&vm).map(|v| v.state) {
                Some(VmState::Running) => {
                    if let Some(kind) = self.terms.waiting.remove(&vm)
                        && (kind != Program::Shell || self.session.terminals.rows(&vm).is_empty())
                    {
                        self.open_terminal(&vm, kind);
                        self.terms.focus = None;
                        self.terms.alone.insert(vm.clone());
                    }
                }
                Some(_) => (),
                None => {
                    self.terms.waiting.remove(&vm);
                }
            }
        }
        let keys = self.session.terminals.keys();
        self.terms.frames.retain(|key, _| keys.contains(key));
    }

    /// The sandbox did not turn on: nothing waits for it.
    pub(super) fn terminal_not_started(&mut self, vm: &str) {
        self.terms.waiting.remove(vm);
    }

    /// How many terminals the tab counts.
    pub(super) fn terminal_count(&self, vm: &str) -> Option<usize> {
        let count = self.session.terminals.rows(vm).len();
        (count > 0).then_some(count)
    }

    pub(super) fn terminal_page(&mut self, ui: &mut Ui, mut area: Rect, vm: &Vm) {
        if !self.terminals_here() {
            self.unavailable_terminal(ui, area.pad(MARGIN, 0.), vm);
            return;
        }
        let rows = self.session.terminals.rows(&vm.id);
        let old = self.terms.chosen.get(&vm.id).copied();
        if let Some(back) = self.terms.back.as_mut()
            && old == Some(back.key)
            && !rows.iter().any(|r| r.id == back.key)
        {
            back.ended_here = true;
        }
        let chosen = old
            .filter(|key| rows.iter().any(|r| r.id == *key))
            .or_else(|| rows.last().map(|r| r.id));
        match chosen {
            Some(key) => self.terms.chosen.insert(vm.id.clone(), key),
            None => self.terms.chosen.remove(&vm.id),
        };
        // Off, a sandbox has no terminals and can open none: only the way to turn it on.
        if vm.state == VmState::Running || !rows.is_empty() {
            let strip = area.cut_top(STRIP).pad(MARGIN, 0.);
            self.terminal_strip(ui, strip, vm, &rows, chosen);
        }
        area.cut_bottom(MARGIN);
        let mut body = area.pad(MARGIN, 0.);
        let Some(row) = chosen.and_then(|key| rows.into_iter().find(|r| r.id == key)) else {
            self.no_terminal(ui, body, vm);
            return;
        };
        if matches!(row.kind, Program::SignIn(_)) {
            let help = body.cut_top(40.);
            self.sign_in_row(ui, help, vm, &row);
        }
        let ended = match row.state {
            State::Ended(code) => {
                let code = code.map_or_else(|| "?".into(), |c| c.to_string());
                Some(self.words.fill("term.ended", &[("code", &code)]))
            }
            State::Lost => Some(match &row.lack {
                Some(lack) => lack.message(self.words),
                None => self.words.t("term.lost").into(),
            }),
            _ => None,
        };
        if let Some(text) = ended {
            let mut foot = body.cut_bottom(44.);
            foot.cut_top(8.);
            let again = self.words.t("term.again");
            let style = ui.style();
            let width = (ui.text(&text, style).width.ceil() + 1.).min(foot.w - 120.);
            ui.label(foot.cut_left(width), &text, style, ui.theme.muted);
            foot.cut_left(12.);
            let at = foot.cut_left(look::button_width(ui, again)).center_v(28.);
            let on = vm.state == VmState::Running;
            if look::button(
                ui,
                Id::of(("terminal-again", row.id)),
                at,
                again,
                Kind::Soft,
                on,
            ) {
                self.close_terminal(&vm.id, row.id);
                if let Program::SignIn(provider) = row.kind {
                    self.sign_in(&vm.id, provider);
                } else {
                    self.open_terminal(&vm.id, row.kind.clone());
                }
                return;
            }
        }
        self.terminal_screen(ui, body, Some(vm), &row, None);
    }

    fn terminal_strip(
        &mut self,
        ui: &mut Ui,
        mut strip: Rect,
        vm: &Vm,
        rows: &[Row],
        chosen: Option<Key>,
    ) {
        let free = !self.session.is_busy(&vm.id) && !vm.state.moving();
        let can = free && (vm.state.can_start() || vm.state == VmState::Running);
        let window = strip.cut_right(28.).center_v(28.);
        let tip = self.words.t("term.window");
        let id = Id::of(("terminal-window", &vm.id));
        if look::icon_button(ui, id, window, Icon::Ext, tip, false, can) {
            self.act(Action::Terminal {
                vm: vm.id.clone(),
                folder: None,
            });
        }
        strip.cut_right(12.);
        let room = strip.with_w((strip.w - 32.).max(0.));
        let close = self.words.t("word.close");
        let names: Vec<String> = rows
            .iter()
            .map(|row| match row.kind {
                Program::SignIn(_) => self.words.fill("term.sign_in", &[("provider", &row.title)]),
                _ => row.title.clone(),
            })
            .collect();
        let list: Vec<Chip> = rows
            .iter()
            .zip(&names)
            .map(|(row, name)| Chip {
                key: row.id,
                name,
                mark: Mark::Icon(Icon::Prompt),
                chosen: Some(row.id) == chosen,
                close: close.into(),
                opening: false,
                agent: None,
            })
            .collect();
        let state = self.terms.strips.entry(vm.id.clone()).or_default();
        let id = Id::of(("terminals", &vm.id));
        let (picked, used) = chips::chips(ui, (id, room.center_v(28.)), &list, state, true, false);
        match picked {
            Some(Picked::Show(key)) => {
                self.terms.chosen.insert(vm.id.clone(), key);
                self.terms.focus = Some(vm.id.clone());
            }
            Some(Picked::Close(key)) => {
                // Its × had the keys and is gone: they go back to the terminal shown.
                self.close_terminal(&vm.id, key);
                self.terms.focus = Some(vm.id.clone());
            }
            None => (),
        }
        let full = self.session.terminals.count(&vm.id) >= LIMIT;
        let on = vm.state == VmState::Running && free;
        let id = Id::of(("terminal-new", &vm.id));
        let tip = self.words.t("term.new");
        let (clicked, plus) = chips::plus(ui, id, strip, used, tip, on && !full, false);
        if clicked {
            self.open_terminal(&vm.id, Program::Shell);
        }
        if full {
            let reason = id.with("reason");
            ui.p.hitbox(plus, reason, CursorIcon::Default);
            ui.tooltip(reason, plus, self.words.t("term.limit"));
        }
    }

    fn unavailable_terminal(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) {
        let update = self.session.terminal_needs_update();
        let line = self.words.t(if update {
            "term.update"
        } else {
            "term.unavailable"
        });
        let opening = self.session.opening(&vm.id);
        let label = self.words.t(if update {
            "command.update.name"
        } else if opening {
            "power.turning_on"
        } else {
            "term.window"
        });
        let layout = ui.p.layout_wrapped(
            &look::isolate(line),
            ui.style().line_height(21.),
            area.w.min(560.),
        );
        let at = area.center(layout.width, layout.height + 46.);
        ui.p.draw_text(&layout, at.x, at.y, ui.theme.muted);
        let width = look::button_width(ui, label).min(area.w);
        let button = Rect::new(
            area.x + (area.w - width) / 2.,
            at.bottom() - 30.,
            width,
            30.,
        );
        let can = !opening
            && !self.session.is_busy(&vm.id)
            && (vm.state.can_start() || vm.state == VmState::Running);
        let outside = Id::of(("terminal-window", &vm.id));
        if update {
            let menu = button.with_w(28.).translate(width - 8., 1.).with_h(28.);
            if look::button(
                ui,
                Id::of(("terminal-update", &vm.id)),
                button.translate(-16., 0.),
                label,
                Kind::Strong,
                true,
            ) {
                self.open_group("update");
                return;
            }
            if look::menu(
                ui,
                Id::of(("terminal-more", &vm.id)),
                menu,
                (Icon::More, self.words.of(label::MORE)),
                &[look::Entry::new(outside, self.words.t("term.window"), can)],
                self.appearance,
                &mut self.menu,
            ) != Some(outside)
            {
                return;
            }
        } else if !look::button(ui, outside, button, label, Kind::Strong, can) {
            return;
        }
        ui.focus(None);
        let target = self.terms.outside.take_if(|(id, _)| id == &vm.id);
        let folder = match target {
            Some((_, Outside::Program(job))) => {
                if let menu::Opener::Background(open) = &self.open {
                    let _ = open.send(*job);
                }
                return;
            }
            Some((_, Outside::Folder(path))) => Some(path),
            None => None,
        };
        self.act(Action::Terminal {
            vm: vm.id.clone(),
            folder,
        });
    }

    /// Nothing open: the sandbox is off, or the person closed the last one.
    pub(super) fn no_terminal(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) {
        let t = ui.theme;
        let running = vm.state == VmState::Running;
        let turning =
            self.terms.waiting.contains_key(&vm.id) || self.session.progress(vm).is_some();
        let line = if running {
            None
        } else if vm.state.can_start() && !turning {
            Some(self.words.fill("ai.sandbox_off", &[("vm", &vm.name)]))
        } else {
            Some(
                self.session
                    .wait_text(vm)
                    .unwrap_or_else(|| self.session.state_text(vm).into()),
            )
        };
        let label = if running {
            self.words.of(label::TERMINAL)
        } else {
            self.words.of(label::ON_AND_TERMINAL)
        };
        let free = !self.session.is_busy(&vm.id) && !vm.state.moving();
        let can = free && (running || vm.state.can_start());
        let width = look::button_width(ui, label);
        let mut y = area.y + (area.h / 2. - 40.).max(20.);
        if let Some(line) = line {
            let style = ui.style();
            let w = (ui.text(&line, style).width.ceil() + 1.).min(area.w);
            let at = Rect::new(area.x + (area.w - w) / 2., y, w, 22.);
            ui.label(at, &line, style, t.muted);
            y += 32.;
        }
        // Turning on, the line says it all.
        if turning {
            return;
        }
        let at = Rect::new(area.x + (area.w - width) / 2., y, width, 30.);
        if look::button(
            ui,
            Id::of(("terminal-first", &vm.id)),
            at,
            label,
            Kind::Strong,
            can,
        ) {
            self.show_terminal(&vm.id, true);
        }
    }

    fn sign_in_row(&mut self, ui: &mut Ui, mut r: Rect, vm: &Vm, row: &Row) {
        let open = row.state.open();
        let paste = self.words.t("term.paste_code");
        let at = r.cut_right(look::button_width(ui, paste)).center_v(28.);
        if look::button(
            ui,
            Id::of(("terminal-code", row.id)),
            at,
            paste,
            Kind::Soft,
            open,
        ) {
            if let Some(code) = ui.p.clipboard().read() {
                self.session.terminals.paste(row.id, code.trim());
            }
            self.terms.focus = Some(vm.id.clone());
        }
        r.cut_right(8.);
        let login = self.words.t("ai.login_browser");
        let link = row
            .link
            .clone()
            .filter(|url| crate::terminals::sign_in_address(url));
        let at = r.cut_right(look::button_width(ui, login)).center_v(28.);
        let id = Id::of(("terminal-login", row.id));
        if look::button(ui, id, at, login, Kind::Strong, open && link.is_some())
            && let Some(url) = link
        {
            self.open_link(url);
        }
        r.cut_right(12.);
        let help = self.words.t("term.sign_in_help");
        ui.label(r, help, ui.style(), ui.theme.muted);
    }

    pub(super) fn open_link(&self, url: String) {
        if let menu::Opener::Background(open) = &self.open {
            let _ = open.send(menu::Open::Page(url, self.words));
        }
    }

    pub(super) fn terminal_screen(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        vm: Option<&Vm>,
        row: &Row,
        command: Option<&str>,
    ) {
        let dark = self.dark(ui);
        let window = std::mem::replace(&mut ui.theme, look::screen(dark));
        ui.p.rounded(area, 10., ui.theme.page);
        let mut inner = area.pad(PADDING, PADDING);
        if let Some(command) = command {
            let mut header = inner.cut_top(28.);
            let copy = header.cut_right(28.);
            if look::icon_button(
                ui,
                Id::of("copy-line"),
                copy,
                Icon::Copy,
                self.words.of(label::COPY),
                false,
                true,
            ) {
                ui.p.clipboard().write(command.to_owned());
                self.messages.push(self.words.copied(None), false);
            }
            let prompt = format!("$ {command}");
            let style = ui.style().mono().with_size(FONT);
            let id = Id::of("terminal-command");
            ui.p.hitbox(header, id, podbag_ui::CursorIcon::Default);
            ui.tooltip(id, header, command);
            ui.label(header, &prompt, style, ui.theme.ink);
            inner.cut_top(6.);
        }
        let line = (FONT * 1.35).round();
        let style = TextStyle::new(FONT).mono().line_height(line);
        let cell = Some(ui.text("0000000000", style).width / 10.)
            .filter(|w| *w > 1.)
            .unwrap_or(FONT * 0.6);
        let size = Size {
            rows: ((inner.h / line).floor() as u16).max(2),
            cols: ((inner.w / cell).floor() as u16).max(2),
        };
        if row.state.open() {
            self.session.terminals.resize(row.id, size);
            if let Some(vm) = vm {
                self.terms.sizes.insert(vm.id.clone(), size);
            }
        }
        // At most one new picture a frame of the screen.
        let now = ui.now();
        let cached = self.terms.frames.remove(&row.id);
        let since = cached.as_ref().map(|f| f.generation);
        let frame = match self.terms.built {
            Some(at) if now < at + FRAME && cached.is_some() => {
                ui.repaint_at(at + FRAME);
                cached
            }
            _ => match self
                .session
                .terminals
                .frame(row.id, since.unwrap_or(u64::MAX))
            {
                Some(frame) => {
                    self.terms.built = Some(now);
                    Some(frame)
                }
                None => cached,
            },
        };
        let Some(frame) = frame else {
            ui.theme = window;
            return;
        };
        let scale = ui.p.scale();
        let snap = |v: f32| (v * scale).round() / scale;
        let mut grid = Grid {
            origin: Point::new(snap(inner.x), snap(inner.y)),
            cell,
            line,
            size: frame.size,
            scale,
        };
        // An ended picture that no longer fits keeps its last lines.
        let used = frame
            .rows
            .iter()
            .rposition(|r| !r.spans.iter().all(|s| s.text.trim().is_empty()))
            .map_or(0, |i| i + 1);
        let over = used as f32 * line - inner.h;
        if !row.state.open() && over > 0. {
            grid.origin.y -= (over / line).ceil() * line;
        }
        let id = vm.map_or_else(|| Id::of("command-terminal"), |vm| field(&vm.id));
        // Asked for, or nothing else has the keys: never from a field or a dialog.
        let modal = self.quitting || self.dialog.is_some() || self.session.current_stop().is_some();
        let asked = vm.is_some_and(|vm| self.terms.focus.as_deref() == Some(vm.id.as_str()));
        // The button that turned the sandbox on may still hold the focus, though it is gone.
        let alone = !modal
            && vm.is_some_and(|vm| self.terms.alone.remove(&vm.id))
            && !self.chats.typing(ui);
        if !modal && (asked || alone || ui.p.focused().is_none()) {
            if vm.is_some() {
                self.terms.focus = None;
            }
            ui.focus(Some(id));
        }
        let mut asked = Vec::new();
        if ui.has_focus(id) {
            asked = self
                .terms
                .input
                .shortcuts(ui, &mut self.session.terminals, row.id);
        }
        let events = ui.raw_input(id, area);
        ui.p.scroll_region(area, id);
        let input = &mut self.terms.input;
        asked.extend(input.read(
            ui,
            &mut self.session.terminals,
            (id, row.id, &frame),
            events,
            &grid,
        ));
        let focused = ui.has_focus(id);
        if focused && let Some(cursor) = frame.cursor {
            ui.p.set_ime_area(grid.cells(cursor.row, cursor.col, 1));
        }
        let link = ui
            .pointer()
            .filter(|p| input.link_key() && area.contains(*p))
            .and_then(|p| frame.link_at(grid.at(p)));
        if let Some(url) = link
            && let Some(l) = frame.links.iter().find(|l| l.url == url)
        {
            let at = grid.cells(l.row, l.cols.start, l.cols.end - l.cols.start);
            ui.p.hitbox(at, id, CursorIcon::Pointer);
        }
        let look = paint::Look {
            ink: ui.theme.ink,
            ground: ui.theme.page,
            selection: ui.theme.selection(),
            style,
        };
        ui.clip(inner, |ui| {
            let over = paint::Over {
                cursor: row.state == State::Running,
                focused,
                preedit: &input.preedit,
                link,
            };
            paint::picture(ui, &grid, &frame, &look, &over);
        });
        let waiting = match row.state {
            State::Waiting => Some("guest.starting"),
            State::Starting => Some("term.starting"),
            State::Account => Some("term.account"),
            _ => None,
        };
        if let Some(key) = waiting.filter(|_| used == 0) {
            let text = self.words.t(key);
            let at = Rect::new(grid.origin.x, grid.origin.y, inner.w, line);
            ui.label(at, text, style, ui.theme.muted);
        }
        self.terms.frames.insert(row.id, frame);
        ui.theme = window;
        for one in asked {
            match (one, vm) {
                (Asked::New, Some(vm))
                    if vm.state == VmState::Running
                        && self.session.terminals.count(&vm.id) < LIMIT =>
                {
                    self.open_terminal(&vm.id, Program::Shell);
                }
                (Asked::Close, Some(vm)) => self.close_terminal(&vm.id, row.id),
                (Asked::Close, None) => self.session.stop(&row.title),
                (Asked::Leave, Some(vm)) => {
                    ui.focus_visibly(Id::of(("terminals", &vm.id)).with(row.id))
                }
                (Asked::Leave, None) => ui.focus_visibly(Id::of("run")),
                (Asked::Link(url), _) => self.open_link(url),
                (Asked::New, _) => (),
            }
        }
    }
}
