//! The terminals inside the app, for every face: a face paints frames and passes keys on.
//! Sandboxes use SSH over pipes. Commands on this computer have a local terminal device.

mod grid;
mod keys;
mod osc;
mod session;
#[cfg(all(test, unix))]
mod tests;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

pub use grid::{Cells, Color, Cursor, Frame, HISTORY, Link, Modes, PALETTE, Select, Span, Style};
pub use keys::{Button, Name, Press};
pub use session::end_all;

use crate::ai::Provider;
use crate::guest::shell::{Lack, Place, Shell};
use crate::words::Text;
use keys::{Report, Typed};
use session::{Shared, Start};

/// At most this many in one sandbox.
pub const LIMIT: usize = 8;

pub type Key = u64;
/// The shell of the sandboxes, asked again for each terminal.
pub type Source = Arc<dyn Fn() -> Result<Arc<dyn Shell>, Lack> + Send + Sync>;
/// Called from the terminals' threads when a face should look again.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Shell,
    Command(String),
    Folder(std::path::PathBuf),
    Container(String),
    SignIn(Provider),
}

/// Every face shows each state. For the pages of the browser: `Waiting` reads `guest.starting`
/// like the other pages, and a `Lost` row with a `lack` shows `Lack::message` in place of
/// `term.lost`, with the same way to open it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// The sandbox does not answer yet, as after it turned on: asked again for some minutes.
    Waiting,
    Starting,
    /// Making the account of `firecrab shell`, which can take minutes.
    Account,
    Running,
    /// A row only shows a quick failure: a program that ran for a while is gone at its end.
    Ended(Option<i32>),
    /// The connection ended without the program, or never began: see `Row::lack`.
    Lost,
}

impl State {
    pub fn open(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::Starting | Self::Account | Self::Running
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: Key,
    /// The program's title, or who is where. For a sign-in the name of the agent.
    pub title: String,
    pub kind: Kind,
    pub state: State,
    /// The sign-in address, once it arrived.
    pub link: Option<String>,
    /// Why the sandbox could not start it.
    pub lack: Option<Lack>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Size {
    pub rows: u16,
    pub cols: u16,
}

/// A cell of the screen, and whether the pointer is on its right half.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct At {
    pub row: u16,
    pub col: u16,
    pub right: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub button: Button,
    pub down: bool,
    pub motion: bool,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

struct Terminal {
    id: Key,
    vm: Option<String>,
    sandbox: String,
    login_sandbox: String,
    kind: Kind,
    shared: Arc<Shared>,
}

impl Terminal {
    fn row(&self) -> Option<Row> {
        // Before the read: a change after it rings again.
        self.shared.row_seen();
        let inner = self.shared.lock();
        if inner.done {
            return None;
        }
        let title = match &self.kind {
            Kind::Command(path) => path.clone(),
            Kind::Shell => match (&inner.title, &inner.account) {
                // A fallback must remain visible even when the root shell sets a title.
                (_, Some(user)) if user == "root" => format!("root@{}", self.sandbox),
                // Bash keeps reporting the name it was given at login. Replace
                // only its own user@host prefix, preserving custom OSC titles.
                (Some(title), Some(user)) if self.sandbox != self.login_sandbox => {
                    let prefix = format!("{user}@{}: ", self.login_sandbox);
                    match title.strip_prefix(&prefix) {
                        Some(dir) => format!("{user}@{}: {dir}", self.sandbox)
                            .chars()
                            .take(40)
                            .collect(),
                        None => title.clone(),
                    }
                }
                (Some(title), _) => title.clone(),
                (None, Some(user)) => format!("{user}@{}", self.sandbox),
                (None, None) => self.sandbox.clone(),
            },
            Kind::Folder(path) => crate::guest::shell::clean(
                &path
                    .file_name()
                    .unwrap_or(path.as_os_str())
                    .to_string_lossy(),
            ),
            Kind::Container(name) => name.clone(),
            Kind::SignIn(p) => crate::ai::view::provider(*p).into(),
        };
        Some(Row {
            id: self.id,
            title,
            kind: self.kind.clone(),
            state: inner.state,
            link: inner.link.clone(),
            lack: inner.lack.clone(),
        })
    }
}

/// The terminals of the app, shared by its faces: the window and the pages of the browser.
pub struct Terminals {
    book: Arc<Book>,
    /// This face's own wake-up.
    me: u64,
}

struct Book {
    source: Source,
    list: Mutex<Vec<Terminal>>,
    next: AtomicU64,
    wakes: Arc<Wakes>,
}

/// Every face that shows terminals hears of a change.
#[derive(Default)]
struct Wakes {
    list: Mutex<Vec<(u64, Wake)>>,
    next: AtomicU64,
}

impl Wakes {
    fn add(&self, wake: Wake) -> u64 {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        self.list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((id, wake));
        id
    }

    fn ring(&self) {
        self.ring_but(None);
    }

    /// Every face but `me`. Never with a lock of a terminal held: a face reads it when it hears.
    fn ring_but(&self, me: Option<u64>) {
        let all: Vec<Wake> = self
            .list
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(id, _)| Some(*id) != me)
            .map(|(_, wake)| wake.clone())
            .collect();
        for wake in all {
            wake();
        }
    }
}

/// Where the faces of one app find the terminals that are open already.
#[derive(Default)]
pub struct Hub(Mutex<Weak<Book>>);

/// Only `https` at Anthropic's sign-in hosts.
pub fn sign_in_address(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    !url.chars()
        .any(|c| grid::hidden(c) || c.is_whitespace() || c == '\\')
        && host.split('.').all(|part| {
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && ["claude.ai", "claude.com", "anthropic.com"]
            .iter()
            .any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// What a paste may carry: line ends as Enter, no control characters but Tab, and no end of
/// a bracketed paste.
fn pasted(text: &str, bracketed: bool) -> Vec<u8> {
    let text = text
        .replace("\x1b[201~", "")
        .replace("\r\n", "\r")
        .replace('\n', "\r");
    let clean: String = text
        .chars()
        .filter(|&c| !c.is_control() || c == '\t' || c == '\r')
        .collect();
    if !bracketed {
        return clean.into_bytes();
    }
    [b"\x1b[200~", clean.as_bytes(), b"\x1b[201~"].concat()
}

impl Terminals {
    pub fn new(source: Source, wake: Wake) -> Self {
        let wakes = Arc::new(Wakes::default());
        let me = wakes.add(wake);
        let book = Book {
            source,
            list: Mutex::default(),
            next: AtomicU64::new(1),
            wakes,
        };
        Self {
            book: Arc::new(book),
            me,
        }
    }

    /// The same terminals for another face, which `wake` tells of changes.
    pub fn share(&self, wake: Wake) -> Self {
        Self {
            book: self.book.clone(),
            me: self.book.wakes.add(wake),
        }
    }

    /// The terminals of `hub` if a face has them open, or new ones there.
    pub fn join(hub: &Hub, source: Source, wake: Wake) -> Self {
        let mut slot = hub.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(book) = slot.upgrade() {
            return Self {
                me: book.wakes.add(wake),
                book,
            };
        }
        let terminals = Self::new(source, wake);
        *slot = Arc::downgrade(&terminals.book);
        terminals
    }

    fn list(&self) -> MutexGuard<'_, Vec<Terminal>> {
        self.book.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The app can reach its sandboxes itself. Without that only a terminal window can.
    pub fn ready(&self) -> bool {
        (self.book.source)().is_ok()
    }

    /// Ended with nothing to read: gone from the list.
    fn prune(list: &mut Vec<Terminal>) {
        list.retain(|t| !t.shared.lock().done);
    }

    fn find(&self, key: Key) -> Option<Arc<Shared>> {
        self.list()
            .iter()
            .find(|t| t.id == key)
            .map(|t| t.shared.clone())
    }

    pub fn count(&self, vm: &str) -> usize {
        count(&self.list(), vm)
    }

    pub fn open(&mut self, vm: &Place, kind: Kind, size: Size) -> Result<Key, Text> {
        self.open_for(vm, kind, size, crate::words::Words::EN)
    }

    pub(crate) fn open_for(
        &mut self,
        vm: &Place,
        kind: Kind,
        size: Size,
        words: crate::words::Words,
    ) -> Result<Key, Text> {
        let mut list = self.list();
        Self::prune(&mut list);
        if !vm.on {
            return Err("guest.off");
        }
        match &kind {
            Kind::Command(_) => return Err("guest.invalid"),
            Kind::Container(name) if !crate::guest::podbag::valid_name(name) => {
                return Err("guest.invalid");
            }
            Kind::SignIn(p) if crate::ai::setup::login_line(*p).is_none() => {
                return Err("ai.offline");
            }
            _ => (),
        }
        if count(&list, &vm.id) >= LIMIT {
            return Err("term.limit");
        }
        let remote = crate::guest::shell::nonce().map_err(|_| "guest.invalid")?;
        let id = self.book.next.fetch_add(1, Ordering::Relaxed);
        let wakes = self.book.wakes.clone();
        let shared = Shared::new(size, Arc::new(move || wakes.ring()));
        let start = Start {
            id: remote.trim_start_matches("fc").to_owned(),
            vm: vm.clone(),
            kind: kind.clone(),
            source: self.book.source.clone(),
            words,
        };
        let worker = shared.clone();
        std::thread::spawn(move || session::run(worker, start));
        list.push(Terminal {
            id,
            vm: Some(vm.id.clone()),
            sandbox: vm.name.clone(),
            login_sandbox: vm.name.clone(),
            kind,
            shared,
        });
        drop(list);
        self.book.wakes.ring_but(Some(self.me));
        Ok(id)
    }

    pub(crate) fn rename(&self, vms: &[crate::host::Vm]) {
        let mut changed = false;
        for terminal in self.list().iter_mut() {
            if let Some(vm) = vms.iter().find(|vm| terminal.vm.as_ref() == Some(&vm.id))
                && terminal.sandbox != vm.name
            {
                terminal.sandbox.clone_from(&vm.name);
                changed = true;
            }
        }
        if changed {
            self.book.wakes.ring_but(Some(self.me));
        }
    }

    pub fn rows(&self, vm: &str) -> Vec<Row> {
        self.list()
            .iter()
            .filter(|t| t.vm.as_deref() == Some(vm))
            .filter_map(Terminal::row)
            .collect()
    }

    pub(crate) fn row(&self, id: Key) -> Option<Row> {
        self.list().iter().find(|t| t.id == id)?.row()
    }

    /// Reserve the command page before starting its worker, also across faces.
    pub(crate) fn command(&self, path: &str, size: Size) -> Result<(Key, session::Local), Text> {
        let mut list = self.list();
        let kind = Kind::Command(path.into());
        if list
            .iter()
            .any(|t| t.kind == kind && t.shared.lock().state.open())
        {
            return Err("command.busy");
        }
        list.retain(|t| t.kind != kind);
        if list.iter().filter(|t| t.vm.is_none()).count() >= LIMIT {
            let old = list
                .iter()
                .position(|t| t.vm.is_none() && !t.shared.lock().state.open())
                .ok_or("command.busy")?;
            list.remove(old);
        }
        let id = self.book.next.fetch_add(1, Ordering::Relaxed);
        let wakes = self.book.wakes.clone();
        let shared = Shared::new(size, Arc::new(move || wakes.ring()));
        list.push(Terminal {
            id,
            vm: None,
            sandbox: String::new(),
            login_sandbox: String::new(),
            kind,
            shared: shared.clone(),
        });
        Ok((id, session::Local(shared)))
    }

    /// The screen, unless it is still the one of generation `since`.
    pub fn frame(&self, key: Key, since: u64) -> Option<Frame> {
        let shared = self.find(key)?;
        let inner = shared.lock();
        shared.seen();
        (inner.generation != since).then(|| inner.screen.frame(inner.generation))
    }

    /// A change the face made itself: only the other faces hear of it.
    fn with<T>(&self, key: Key, change: impl FnOnce(&mut grid::Screen) -> T) -> Option<T> {
        let shared = self.find(key)?;
        let mut inner = shared.lock();
        let out = change(&mut inner.screen);
        inner.generation += 1;
        drop(inner);
        self.book.wakes.ring_but(Some(self.me));
        Some(out)
    }

    fn send(&self, key: Key, bytes: Vec<u8>) {
        if let Some(shared) = self.find(key) {
            shared.send(bytes);
        }
    }

    pub fn press(&mut self, key: Key, press: &Press) {
        let Some(modes) = self.with(key, |s| s.modes()) else {
            return;
        };
        match keys::typed(press, modes.app_cursor) {
            Typed::Bytes(bytes) => {
                self.with(key, grid::Screen::go_to_end);
                self.send(key, bytes);
            }
            Typed::Scroll(pages) => {
                self.with(key, |s| s.scroll_pages(pages));
            }
            Typed::Nothing => (),
        }
    }

    /// Back to the end of the history, where the cursor is.
    pub fn show_end(&mut self, key: Key) {
        self.with(key, grid::Screen::go_to_end);
    }

    pub fn text(&mut self, key: Key, text: &str) {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return;
        }
        self.with(key, grid::Screen::go_to_end);
        self.send(key, text.into_bytes());
    }

    pub fn paste(&mut self, key: Key, text: &str) {
        let Some(modes) = self.with(key, |s| {
            s.go_to_end();
            s.modes()
        }) else {
            return;
        };
        self.send(key, pasted(text, modes.bracketed_paste));
    }

    /// Lines of the wheel, up when negative.
    pub fn wheel(&mut self, key: Key, lines: i32, at: At, mouse: Mouse) {
        if lines == 0 {
            return;
        }
        let report = (!mouse.shift).then_some(Report {
            button: Button::WheelUp,
            down: true,
            motion: false,
            row: at.row,
            col: at.col,
            shift: false,
            alt: mouse.alt,
            ctrl: mouse.ctrl,
        });
        if let Some(bytes) = self.with(key, |s| s.wheel(lines, at, report)) {
            self.send(key, bytes);
        }
    }

    /// A press, a release or a move for a program that reads the mouse. False when it does not,
    /// or Shift is held: then the face selects.
    pub fn pointer(&mut self, key: Key, at: At, mouse: Mouse) -> bool {
        if mouse.shift {
            return false;
        }
        let report = Report {
            button: mouse.button,
            down: mouse.down,
            motion: mouse.motion,
            row: at.row,
            col: at.col,
            shift: false,
            alt: mouse.alt,
            ctrl: mouse.ctrl,
        };
        let Some(shared) = self.find(key) else {
            return false;
        };
        let inner = shared.lock();
        if !inner.screen.modes().mouse {
            return false;
        }
        let bytes = inner.screen.report(&report);
        drop(inner);
        if let Some(bytes) = bytes {
            shared.send(bytes);
        }
        true
    }

    /// Begins a selection with `how`, or moves its end with `None`.
    pub fn select(&mut self, key: Key, at: At, how: Option<Select>) {
        self.with(key, |s| s.select(at, how));
    }

    pub fn unselect(&mut self, key: Key) {
        self.with(key, grid::Screen::unselect);
    }

    pub fn copy(&self, key: Key) -> Option<String> {
        self.find(key)?.lock().screen.selected()
    }

    pub fn resize(&mut self, key: Key, size: Size) {
        let Some(shared) = self.find(key) else {
            return;
        };
        let mut inner = shared.lock();
        if inner.screen.size() == size {
            return;
        }
        inner.screen.resize(size);
        inner.generation += 1;
        drop(inner);
        self.book.wakes.ring_but(Some(self.me));
        shared.resize(size);
    }

    pub fn close(&mut self, key: Key) {
        self.end(|t| t.id == key);
    }

    /// Ends the terminals `which` picks, out of the lock of the list, and tells the other faces.
    fn end(&mut self, which: impl Fn(&Terminal) -> bool) {
        let gone: Vec<Terminal> = {
            let mut list = self.list();
            let (gone, kept) = std::mem::take(&mut *list).into_iter().partition(&which);
            *list = kept;
            gone
        };
        if gone.is_empty() {
            return;
        }
        for terminal in gone {
            terminal.shared.close();
        }
        self.book.wakes.ring_but(Some(self.me));
    }

    /// The app quits: every terminal of every face ends, on every system.
    pub fn close_all(&mut self) {
        self.end(|_| true);
    }

    pub(crate) fn keys(&self) -> std::collections::HashSet<Key> {
        self.list()
            .iter()
            .filter(|t| !t.shared.lock().done)
            .map(|t| t.id)
            .collect()
    }

    /// The sandboxes with a terminal.
    pub fn sandboxes(&self) -> Vec<String> {
        let mut ids: Vec<String> = self.list().iter().filter_map(|t| t.vm.clone()).collect();
        ids.sort();
        ids.dedup();
        ids
    }

    /// The sandbox stopped: its terminals end with it.
    pub fn sandbox_off(&mut self, vm: &str) {
        self.end(|t| t.vm.as_deref() == Some(vm));
    }

    pub(crate) fn signing_in(&self, vm: &str, provider: Provider) -> bool {
        self.list().iter().any(|t| {
            t.vm.as_deref() == Some(vm)
                && t.kind == Kind::SignIn(provider)
                && t.shared.lock().state.open()
        })
    }

    /// Terminals whose program still runs, for the question before quitting.
    pub fn open_count(&self) -> usize {
        self.list()
            .iter()
            .filter(|t| t.shared.lock().state.open())
            .count()
    }
}

fn count(list: &[Terminal], vm: &str) -> usize {
    list.iter()
        .filter(|t| t.vm.as_deref() == Some(vm) && !t.shared.lock().done)
        .count()
}

impl Drop for Terminals {
    fn drop(&mut self) {
        let mut wakes = self
            .book
            .wakes
            .list
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        wakes.retain(|(id, _)| *id != self.me);
    }
}

/// The last face is gone: so are its terminals.
impl Drop for Book {
    fn drop(&mut self) {
        for terminal in self
            .list
            .get_mut()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
        {
            terminal.shared.close();
        }
    }
}
