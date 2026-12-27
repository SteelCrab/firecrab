//! A sandbox has one live screen, shared by its conversations.
mod agent;
mod install;
mod picture;
mod sample;
pub mod setup;
mod stream;
mod windows;

pub use windows::{WindowRow, Windows, address, opening_host};

pub use agent::{ScreenAct, ScreenAction, claude, codex, tool};
pub use install::PROGRAM;
pub use picture::{Picture, Rect};
pub use setup::Sizes;

use super::{Holder, Host};
use crate::words::{Text, Words};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::io;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::{Duration, Instant, SystemTime};
use stream::Control;

pub type Point = (u16, u16);
pub const TRUST: Text = "ai.screen.trust";
pub const KEPT: Text = "ai.screen.kept";
pub const SIGNOUT: Text = "ai.screen.signout";

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Pointer {
    pub x: u16,
    pub y: u16,
    pub who: Holder,
    pub pressed: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Need {
    NotInThisBuild,
    Architecture,
    Ready,
    Program,
    Packages(Sizes),
    Tight(Sizes),
    Space { disk: u64, free: u64 },
    Memory,
    Unsupported,
    Changed(&'static str),
    Init,
    Repair,
    Busy,
}

impl Need {
    pub fn message(self, words: Words) -> Option<String> {
        let amount = |n: u64| n.div_ceil(1_000_000).to_string();
        let key = match self {
            Self::Ready => return None,
            Self::Program => "screen.program",
            Self::NotInThisBuild => "screen.absent",
            Self::Architecture => "screen.arch",
            Self::Busy => "screen.package_busy",
            Self::Unsupported => "screen.unsupported",
            Self::Changed(file) => {
                return Some(words.fill("screen.file_changed", &[("file", file)]));
            }
            Self::Init => "screen.init",
            Self::Repair => "apps_repair",
            Self::Packages(Sizes {
                disk: 0,
                download: 0,
            }) => "screen.packages_needed",
            Self::Memory => "screen.memory",
            Self::Space { disk, free } => {
                return Some(words.fill(
                    "screen.no_space",
                    &[
                        ("disk", &amount(disk.saturating_add(500_000_000))),
                        ("free", &(free / 1_000_000).to_string()),
                    ],
                ));
            }
            Self::Tight(Sizes { disk: 0, .. }) => "screen.tight",
            Self::Packages(s) | Self::Tight(s) => {
                let mut text = words.fill(
                    "screen.packages",
                    &[("load", &amount(s.download)), ("disk", &amount(s.disk))],
                );
                if matches!(self, Self::Tight(_)) {
                    text.push(' ');
                    text.push_str(words.t("screen.tight"));
                }
                return Some(text);
            }
        };
        Some(words.t(key).into())
    }
}

pub enum Removal {
    Running,
    Waiting,
    Refused(Text),
    Failed(String),
}

impl Removal {
    pub(crate) fn busy(&self) -> bool {
        matches!(self, Self::Running | Self::Waiting)
    }

    pub(crate) fn message(&self, words: Words) -> Option<&str> {
        match self {
            Self::Running => None,
            Self::Waiting => Some(words.t("screen.package_busy")),
            Self::Refused(key) => Some(words.t(key)),
            Self::Failed(message) => Some(message),
        }
    }
}

#[derive(Default)]
pub enum View {
    Missing(Need),
    Preparing(Text),
    #[default]
    Off,
    On {
        picture: Picture,
        pointer: Option<Pointer>,
        holder: Holder,
        title: String,
    },
    Lost,
    Failed(Text),
}

impl View {
    pub fn message(&self, words: Words) -> Option<String> {
        Some(
            words
                .t(match self {
                    Self::Missing(need) => return need.message(words),
                    Self::Preparing(key) | Self::Failed(key) => key,
                    Self::Lost => "screen.lost",
                    _ => return None,
                })
                .into(),
        )
    }
}

#[derive(Default)]
struct State {
    changing_packages: bool,
    view: View,
    last_picture: Option<Picture>,
    last_title: Option<(String, SystemTime)>,
    reported: Option<bool>,
    wanted: bool,
    mine: bool,
    asked: Option<(bool, Instant)>,
    connected: bool,
    closed: bool,
    attempted: Option<Instant>,
    failures: u8,
    installed: bool,
    receipts: bool,
    upgrade: bool,
    deferred: Option<Text>,
    removal: bool,
    releasing: Option<Instant>,
    running: bool,
    windows: Windows,
    awaiting_state: bool,
    opening_since: Option<Instant>,
    opening_app: bool,
    found: bool,
    review: Option<setup::Review>,
    mozilla: bool,
    kept: u64,
    problem: Option<Text>,
    diagnostic: Option<String>,
    need: Option<Need>,
    approved: Option<String>,
    stop: bool,
    changed: bool,
}

impl State {
    fn retry(&self, now: Instant) -> bool {
        let seconds = match self.view {
            View::Missing(Need::Busy) => 5,
            View::Failed(_) | View::Lost if self.need.is_none() && !self.removal => {
                match self.failures {
                    0 | 1 => 5,
                    2 => 10,
                    3 => 20,
                    _ => 60,
                }
            }
            _ => return false,
        };
        self.attempted
            .is_none_or(|at| now.saturating_duration_since(at) >= Duration::from_secs(seconds))
    }
}

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<State>>);

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn check(&self) -> io::Result<()> {
        let s = self.lock();
        if s.closed {
            return Err(io::ErrorKind::ConnectionAborted.into());
        }
        if s.attempted
            .is_some_and(|t| t.elapsed() >= Duration::from_secs(45 * 60))
        {
            return Err(io::ErrorKind::TimedOut.into());
        }
        Ok(())
    }
    fn set(&self, view: View) {
        let mut s = self.lock();
        let view = match view {
            View::Preparing(_) if s.removal => View::Preparing("screen.removing"),
            other => other,
        };
        if !matches!(view, View::Preparing(_)) {
            s.connected = false;
        }
        match view {
            View::Failed(_) | View::Lost if s.need.is_none() => {
                s.failures = s.failures.saturating_add(1);
                s.attempted = Some(Instant::now());
            }
            View::Missing(Need::Busy) => s.attempted = Some(Instant::now()),
            _ => s.failures = 0,
        }
        let old = std::mem::replace(&mut s.view, view);
        if let View::On {
            mut picture, title, ..
        } = old
        {
            if matches!(s.view, View::Lost) {
                picture.all();
                s.last_picture = Some(picture);
            }
            s.last_title = Some((title, SystemTime::now()));
        }
        s.changed = true;
    }
}

struct Sandbox {
    shared: Shared,
    send: Option<mpsc::SyncSender<Control>>,
    watching: bool,
    frame: u8,
    last: Option<Instant>,
    size: Option<Point>,
    paste: VecDeque<String>,
    pressed: BTreeSet<u32>,
    buttons: BTreeSet<String>,
}

pub struct Screens {
    host: Option<Arc<dyn Host>>,
    sandboxes: HashMap<String, Sandbox>,
    before_start: HashSet<String>,
    setups: HashMap<String, std::sync::Weak<()>>,
    words: Words,
    titles: HashMap<String, (String, SystemTime)>,
}

fn bad() -> io::Error {
    io::ErrorKind::InvalidData.into()
}

impl Screens {
    pub fn new(host: Arc<dyn Host>) -> Self {
        Self {
            host: Some(host),
            ..Self::sample()
        }
    }

    pub fn sample() -> Self {
        Self {
            host: None,
            sandboxes: HashMap::new(),
            before_start: HashSet::new(),
            setups: HashMap::new(),
            words: Words::EN,
            titles: HashMap::new(),
        }
    }

    pub fn language(&mut self, words: Words) {
        self.words = words;
    }

    pub fn windows(&self, vm: &str) -> Windows {
        self.sandboxes
            .get(vm)
            .map(|s| s.shared.lock().windows.clone())
            .unwrap_or_default()
    }

    pub fn view(&mut self, vm: &str) -> View {
        if self.sandboxes.get(vm).is_some_and(|s| {
            let state = s.shared.lock();
            state.running && matches!(state.view, View::Off)
        }) {
            if self
                .setups
                .get(vm)
                .is_some_and(|job| job.strong_count() != 0)
            {
                return View::Preparing("screen.check");
            }
            self.start(vm, setup::Task::Start);
        }
        self.retry(vm, Instant::now());
        if self.host.is_none() && !self.sandboxes.contains_key(vm) {
            self.prepare(vm);
        }
        let Some(vm) = self.sandboxes.get(vm) else {
            return if cfg!(fc_screen) {
                View::Off
            } else {
                View::Missing(Need::NotInThisBuild)
            };
        };
        let mut state = vm.shared.lock();
        if state.awaiting_state && matches!(state.view, View::On { .. }) {
            return View::Preparing("screen.start");
        }
        match &mut state.view {
            View::On {
                picture,
                pointer,
                holder,
                title,
            } => View::On {
                picture: picture.view(),
                pointer: *pointer,
                holder: *holder,
                title: title.clone(),
            },
            View::Missing(n) => View::Missing(*n),
            View::Preparing(line) => View::Preparing(line),
            View::Failed(line) => View::Failed(line),
            View::Lost => View::Lost,
            View::Off => View::Off,
        }
    }

    pub fn last_picture(&self, vm: &str) -> Option<Picture> {
        let mut s = self.sandboxes.get(vm)?.shared.lock();
        let picture = s.last_picture.as_mut()?;
        picture.all();
        Some(picture.view())
    }

    pub fn last_title(&self, vm: &str) -> Option<(String, SystemTime)> {
        self.sandboxes
            .get(vm)
            .and_then(|s| s.shared.lock().last_title.clone())
            .or_else(|| self.titles.get(vm).cloned())
    }

    pub fn message(&self, vm: &str, view: &View, words: Words) -> Option<String> {
        let mut text = view.message(words)?;
        if matches!(view, View::Missing(Need::Packages(_) | Need::Tight(_)))
            && self
                .sandboxes
                .get(vm)
                .is_some_and(|screen| screen.shared.lock().mozilla)
        {
            text.push(' ');
            text.push_str(words.t("screen.mozilla"));
        }
        Some(text)
    }

    pub fn kept(&self, vm: &str, words: Words) -> Option<String> {
        let count = self.sandboxes.get(vm)?.shared.lock().kept;
        (count > 0).then(|| words.count("screen.kept", count))
    }

    pub fn problem(&self, vm: &str) -> Option<Text> {
        self.sandboxes.get(vm)?.shared.lock().problem.take()
    }

    pub fn need(&mut self, vm: &str) -> Option<Need> {
        if self.host.is_none() {
            return Some(Need::Ready);
        }
        if !cfg!(fc_screen) {
            return Some(Need::NotInThisBuild);
        }
        self.power_on(vm);
        self.retry(vm, Instant::now());
        let state = self.sandboxes.get(vm)?.shared.lock();
        match state.view {
            View::Missing(n) => Some(n),
            _ => state.need,
        }
    }

    pub(super) fn power_on(&mut self, vm: &str) {
        if self.host.is_some() && cfg!(fc_screen) && !self.sandboxes.contains_key(vm) {
            self.start(vm, setup::Task::Check);
        }
    }

    pub(super) fn retry(&mut self, vm: &str, now: Instant) {
        if self.host.is_some()
            && cfg!(fc_screen)
            && !self
                .setups
                .get(vm)
                .is_some_and(|job| job.strong_count() != 0)
            && let Some(screen) = self.sandboxes.get(vm)
        {
            let state = screen.shared.lock();
            let task = if state.upgrade {
                setup::Task::Start
            } else if !state.retry(now) {
                return;
            } else if state.removal {
                setup::Task::Remove
            } else {
                setup::Task::Check
            };
            drop(state);
            self.start(vm, task);
        }
    }

    pub(crate) fn writing_packages(&self, vm: &str) -> bool {
        self.setups
            .get(vm)
            .is_some_and(|job| job.strong_count() > 0)
            && self.sandboxes.get(vm).is_some_and(|sandbox| {
                let state = sandbox.shared.lock();
                state.changing_packages || matches!(state.view, View::Preparing("screen.copy"))
            })
    }

    pub(super) fn checking(&self, vm: &str) -> bool {
        self.sandboxes.get(vm).is_some_and(|s| {
            let state = s.shared.lock();
            state.upgrade || state.need.is_none() && matches!(state.view, View::Preparing(_))
        })
    }

    pub fn check(&mut self, vm: &str) -> bool {
        self.start(vm, setup::Task::Check)
    }

    /// The person opened the install question. Package lists can now be refreshed.
    pub fn preview(&mut self, vm: &str) -> bool {
        self.start(vm, setup::Task::Preview)
    }

    pub(crate) fn has_preview(&self, vm: &str) -> bool {
        self.sandboxes
            .get(vm)
            .is_some_and(|s| s.shared.lock().approved.is_some())
    }

    pub fn stop_setup(&mut self, vm: &str) {
        if let Some(screen) = self.sandboxes.get(vm) {
            screen.shared.lock().stop = true;
        }
    }

    pub fn diagnostic(&self, vm: &str) -> Option<String> {
        self.sandboxes.get(vm)?.shared.lock().diagnostic.clone()
    }

    pub fn installed(&self, vm: &str) -> bool {
        self.sandboxes.get(vm).is_some_and(|s| {
            let state = s.shared.lock();
            !matches!(state.view, View::Preparing("screen.check"))
                && (state.found
                    || state.installed
                    || state.receipts
                    || matches!(state.view, View::On { .. }))
        })
    }

    pub fn review(&self, vm: &str, name: &str) -> Option<crate::guest::apps::install::Review> {
        let state = self.sandboxes.get(vm)?.shared.lock();
        let mut review = state.review.as_ref()?.question(name, self.words);
        if state.mozilla {
            review.summary.push('\n');
            review.summary.push_str(self.words.t("screen.mozilla"));
        }
        Some(review)
    }

    pub fn removal(&self, vm: &str, words: Words) -> Option<Removal> {
        let s = self.sandboxes.get(vm)?.shared.lock();
        if !s.removal {
            return None;
        }
        match &s.view {
            _ if s.releasing.is_some() => Some(Removal::Running),
            View::On {
                holder: Holder::Agent,
                ..
            } => Some(Removal::Refused("screen.agent_busy")),
            View::On { .. } => Some(Removal::Refused("screen.busy")),
            View::Preparing(_) => Some(Removal::Running),
            View::Missing(Need::Busy) => Some(Removal::Waiting),
            View::Failed(key @ ("screen.agent_busy" | "screen.busy")) => {
                Some(Removal::Refused(key))
            }
            view => view.message(words).map(Removal::Failed),
        }
    }

    pub fn remove(&mut self, vm: &str) -> bool {
        if let Some(screen) = self.sandboxes.get(vm) {
            let mut state = screen.shared.lock();
            if state.mine
                && state.wanted
                && matches!(
                    state.view,
                    View::On {
                        holder: Holder::Person,
                        ..
                    }
                )
            {
                // Wait for the release acknowledgement before closing the stream.
                state.removal = true;
                state.releasing = Some(Instant::now());
                state.changed = true;
                drop(state);
                self.release(vm);
                self.give(vm);
                return true;
            }
        }
        self.start(vm, setup::Task::Remove)
    }

    pub fn prepare(&mut self, vm: &str) -> bool {
        self.start(vm, setup::Task::Install)
    }

    fn start(&mut self, vm: &str, task: setup::Task) -> bool {
        self.setups.retain(|_, job| job.strong_count() != 0);
        let checking = self.setups.contains_key(vm);
        let mut approved = None;
        let shared = Shared::default();
        shared.lock().changing_packages =
            matches!(task, setup::Task::Install | setup::Task::Remove);
        shared.lock().removal = task == setup::Task::Remove;
        if let Some(existing) = self.sandboxes.get(vm) {
            let mut state = existing.shared.lock();
            if task == setup::Task::Start && !matches!(state.view, View::Off | View::Lost) {
                return false;
            }
            let reason = match state.view {
                View::Preparing(_) => Some("screen.check_busy"),
                _ if checking => Some("screen.check_busy"),
                View::On {
                    holder: Holder::Agent,
                    ..
                } => Some("screen.agent_busy"),
                View::On { holder, .. }
                    if holder != Holder::Nobody || task != setup::Task::Remove =>
                {
                    Some("screen.busy")
                }
                _ => None,
            };
            if let Some(key) = reason {
                if task != setup::Task::Start {
                    state.problem = Some(key);
                    state.changed = true;
                }
                return false;
            }
            approved = state.approved.take();
            let mut next = shared.lock();
            if task == setup::Task::Check {
                match state.view {
                    View::Failed(key) => {
                        next.view = View::Failed(key);
                        next.diagnostic = state.diagnostic.take();
                        next.failures = state.failures;
                    }
                    View::Missing(Need::Busy) => next.view = View::Missing(Need::Busy),
                    _ => {}
                }
            }
            next.last_title = state.last_title.take();
            next.need = state.need;
            next.installed = state.installed;
            next.found = state.found;
            next.receipts = state.receipts;
            next.wanted = state.wanted;
            next.reported = state.reported.take();
            state.closed = true;
        } else {
            if checking {
                return false;
            }
            shared.lock().wanted = self.before_start.remove(vm);
        }
        let words = self.words;
        let mut sandbox = Sandbox {
            shared: shared.clone(),
            send: None,
            watching: false,
            frame: 0,
            last: None,
            size: None,
            paste: VecDeque::new(),
            pressed: BTreeSet::new(),
            buttons: BTreeSet::new(),
        };
        if let Some(host) = self.host.clone() {
            if !cfg!(fc_screen) {
                shared.set(View::Missing(Need::NotInThisBuild));
            } else {
                let (send, receive) = mpsc::sync_channel(128);
                sandbox.send = Some(send);
                let name = vm.to_owned();
                shared.lock().attempted = Some(Instant::now());
                if matches!(shared.lock().view, View::Off) {
                    shared.set(View::Preparing("screen.check"));
                }
                let job = Arc::new(());
                self.setups.insert(vm.into(), Arc::downgrade(&job));
                std::thread::spawn(move || {
                    let result = setup::run(host.as_ref(), &name, &shared, words, task, approved);
                    drop(job);
                    match result {
                        Ok(false) => {}
                        Err(_) => shared.set(View::Failed("screen.failed")),
                        Ok(true) if shared.check().is_ok() => {
                            shared.set(View::Preparing("screen.start"));
                            let result = stream::run(host.as_ref(), &name, &shared, receive);
                            if result.is_err()
                                || matches!(
                                    shared.lock().view,
                                    View::Preparing(_) | View::On { .. }
                                )
                            {
                                let deferred = shared.lock().deferred;
                                shared.set(deferred.map_or(View::Lost, View::Failed));
                            }
                        }
                        Ok(true) if !shared.lock().closed => {
                            shared.set(View::Failed("screen.failed"))
                        }
                        Ok(true) => {}
                    }
                });
            }
        } else {
            sandbox.watching = true;
            shared.set(sample::draw(0, self.words));
        }
        let held_sample = self.host.is_none() && sandbox.shared.lock().wanted;
        self.sandboxes.insert(vm.into(), sandbox);
        if held_sample {
            self.hold(vm, true);
        }
        if task == setup::Task::Install && self.host.is_some() {
            self.send(vm, stream::LOOK, json!({"on":true}));
        }
        true
    }

    pub(crate) fn ready(&self, vm: &str) -> bool {
        self.sandboxes.get(vm).is_some_and(|s| {
            let state = s.shared.lock();
            matches!(state.view, View::On { .. })
                || matches!(state.need, Some(Need::Ready))
                || state.installed && matches!(state.need, Some(Need::Tight(Sizes { disk: 0, .. })))
        })
    }

    pub fn close(&mut self, vm: &str) {
        if let Some(screen) = self.sandboxes.remove(vm) {
            let mut s = screen.shared.lock();
            if s.wanted {
                self.before_start.insert(vm.into());
            }
            s.closed = true;
            s.stop = true;
            if let View::On { title, .. } = &s.view {
                self.titles
                    .insert(vm.into(), (title.clone(), SystemTime::now()));
            }
        }
    }

    pub fn frame(&mut self, now: Instant) -> bool {
        let mut changed = false;
        let mut pending = vec![];
        let mut removals = vec![];
        for (name, vm) in &mut self.sandboxes {
            let mut s = vm.shared.lock();
            if let Some(start) = s.releasing {
                if matches!(
                    s.view,
                    View::On {
                        holder: Holder::Nobody,
                        ..
                    }
                ) && s.asked.is_none()
                {
                    s.releasing = None;
                    removals.push(name.clone());
                } else if s.asked.is_none()
                    || now.saturating_duration_since(start) >= Duration::from_secs(3)
                {
                    s.releasing = None;
                    s.changed = true;
                }
            } else if s.removal && s.retry(now) {
                removals.push(name.clone());
            }
            s.expire_open(now);
            if s.mine && matches!(s.view, View::On { .. }) {
                if let Some(chunk) = vm.paste.pop_front() {
                    pending.push((name.clone(), chunk));
                }
            } else {
                vm.paste.clear();
                vm.pressed.clear();
                vm.buttons.clear();
            }
            if self.host.is_none()
                && !s.removal
                && matches!(s.view, View::On { .. })
                && vm.watching
                && !matches!(
                    s.view,
                    View::On {
                        holder: Holder::Person,
                        ..
                    }
                )
                && vm.last.is_none_or(|last| {
                    now.saturating_duration_since(last) >= Duration::from_millis(180)
                })
            {
                if vm.last.is_some() {
                    vm.frame = (vm.frame + 1) % 40;
                }
                vm.last = Some(now);
                s.view = sample::sized(vm.frame, self.words, vm.size);
                s.changed = true;
            }
            changed |= std::mem::take(&mut s.changed);
        }
        for vm in removals {
            self.start(&vm, setup::Task::Remove);
        }
        for (vm, chunk) in pending {
            self.text(&vm, &chunk);
        }
        changed
    }

    fn send(&mut self, vm: &str, kind: u8, value: Value) {
        let Some(screen) = self.sandboxes.get_mut(vm) else {
            return;
        };
        if matches!(
            kind,
            stream::KEY | stream::BUTTON | stream::TEXT | stream::MOVE | stream::SCROLL
        ) && !screen.shared.lock().mine
        {
            return;
        }
        if let Some(send) = &screen.send {
            if let Err(error) = send.try_send(Control(kind, value)) {
                let state = screen.shared.lock();
                if matches!(error, mpsc::TrySendError::Full(_))
                    && matches!(state.view, View::Preparing(_))
                {
                    return;
                }
                screen.send = None;
                if matches!(state.view, View::On { .. }) {
                    drop(state);
                    screen.shared.set(View::Lost);
                }
            }
        } else if self.host.is_none() {
            let mut state = screen.shared.lock();
            if let View::On {
                pointer, holder, ..
            } = &mut state.view
            {
                match kind {
                    stream::HOLD => {
                        *holder = if value["person"] == true {
                            Holder::Person
                        } else {
                            Holder::Agent
                        };
                        state.mine = value["person"] == true;
                        state.reported = Some(state.mine);
                    }
                    stream::MOVE if *holder == Holder::Person => {
                        if let (Ok(x), Ok(y)) = (
                            serde_json::from_value(value["x"].clone()),
                            serde_json::from_value(value["y"].clone()),
                        ) {
                            *pointer = Some(Pointer {
                                x,
                                y,
                                who: Holder::Person,
                                pressed: false,
                            });
                        }
                    }
                    _ => {}
                }
                state.changed = true;
            }
        }
    }

    pub fn look(&mut self, vm: &str, on: bool) {
        if on {
            self.start(vm, setup::Task::Start);
        }
        if let Some(s) = self.sandboxes.get_mut(vm) {
            s.watching = on;
        }
        self.send(vm, stream::LOOK, json!({"on":on}));
    }

    pub(super) fn holds(&mut self) -> Vec<(String, bool)> {
        self.sandboxes
            .iter()
            .filter_map(|(vm, s)| Some((vm.clone(), s.shared.lock().reported.take()?)))
            .collect()
    }
    pub(super) fn person(&self, vm: &str) -> bool {
        self.sandboxes.get(vm).is_some_and(|s| {
            matches!(
                s.shared.lock().view,
                View::On {
                    holder: Holder::Person,
                    ..
                }
            )
        })
    }
    pub fn mine(&self, vm: &str) -> bool {
        self.sandboxes.get(vm).is_some_and(|s| {
            let state = s.shared.lock();
            state.mine
                && matches!(
                    state.view,
                    View::On {
                        holder: Holder::Person,
                        ..
                    }
                )
        })
    }

    pub fn hold(&mut self, vm: &str, person: bool) {
        let Some(screen) = self.sandboxes.get(vm) else {
            if person {
                self.before_start.insert(vm.into());
            } else {
                self.before_start.remove(vm);
            }
            return;
        };
        let mut state = screen.shared.lock();
        state.wanted = person;
        state.mine &= person;
        state.reported = None;
        if state.connected || matches!(state.view, View::On { .. }) {
            state.asked = Some((person, Instant::now()));
            drop(state);
            self.send(vm, stream::HOLD, json!({"person":person}));
        } else if !person {
            state.reported = Some(false);
        }
    }
    pub fn take(&mut self, vm: &str) {
        self.look(vm, true);
        self.hold(vm, true);
    }
    pub fn give(&mut self, vm: &str) {
        self.stop_paste(vm);
        self.hold(vm, false);
    }
    pub fn point(&mut self, vm: &str, x: u16, y: u16) {
        let Some(screen) = self.sandboxes.get(vm) else {
            return;
        };
        let (x, y) = match &screen.shared.lock().view {
            View::On { picture, .. } => (x.min(picture.w - 1), y.min(picture.h - 1)),
            _ => return,
        };
        self.send(vm, stream::MOVE, json!({"x":x,"y":y}));
    }
    pub fn button(&mut self, vm: &str, button: &str, down: bool) {
        if !matches!(button, "left" | "middle" | "right") {
            return;
        }
        if let Some(s) = self.sandboxes.get_mut(vm) {
            if down {
                s.buttons.insert(button.into());
            } else {
                s.buttons.remove(button);
            }
        }
        self.send(vm, stream::BUTTON, json!({"button":button,"down":down}));
    }
    pub fn scroll(&mut self, vm: &str, dx: i32, dy: i32) {
        self.send(vm, stream::SCROLL, json!({"dx":dx,"dy":dy}));
    }
    pub fn key(&mut self, vm: &str, keysym: u32, down: bool) {
        if let Some(s) = self.sandboxes.get_mut(vm) {
            if down {
                s.pressed.insert(keysym);
            } else {
                s.pressed.remove(&keysym);
            }
        }
        self.send(vm, stream::KEY, json!({"keysym":keysym,"down":down}));
    }
    pub fn release(&mut self, vm: &str) {
        let Some(screen) = self.sandboxes.get_mut(vm) else {
            return;
        };
        let keys = std::mem::take(&mut screen.pressed);
        let buttons = std::mem::take(&mut screen.buttons);
        for key in keys {
            self.key(vm, key, false);
        }
        for button in buttons {
            self.button(vm, &button, false);
        }
    }

    pub fn text(&mut self, vm: &str, text: &str) {
        if let Some(chunks) = chunks(text) {
            for chunk in chunks {
                self.send(vm, stream::TEXT, json!({"text":chunk}));
            }
        }
    }

    pub fn paste(&mut self, vm: &str, text: &str) -> bool {
        let Some(chunks) = chunks(text) else {
            return false;
        };
        if !self.mine(vm) {
            return false;
        }
        let Some(s) = self.sandboxes.get_mut(vm) else {
            return false;
        };
        s.paste = chunks;
        true
    }

    pub fn stop_paste(&mut self, vm: &str) {
        if let Some(s) = self.sandboxes.get_mut(vm) {
            s.paste.clear();
        }
    }
    pub fn open(&mut self, vm: &str, what: &str) {
        let Some(url) = address(what) else { return };
        if self.opening(vm, opening_host(what), false) {
            self.send(vm, stream::OPEN, json!({"what":url.as_str()}));
        }
    }

    /// Opens an installed app by its desktop id. `name` is shown while it opens.
    pub fn open_app(&mut self, vm: &str, id: &str, name: &str) {
        let name = crate::guest::shell::clean(name).chars().take(40).collect();
        if crate::guest::apps::valid_id(id) && self.opening(vm, Some(name), true) {
            self.send(vm, stream::OPEN, json!({"what":id}));
        }
    }

    fn opening(&mut self, vm: &str, host: Option<String>, app: bool) -> bool {
        self.look(vm, true);
        let Some(screen) = self.sandboxes.get(vm) else {
            return true;
        };
        let mut state = screen.shared.lock();
        if state.windows.opening
            || (app && state.windows.list.is_none())
            || state
                .opening_since
                .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
            || (!state.mine
                && matches!(
                    state.view,
                    View::On {
                        holder: Holder::Person,
                        ..
                    }
                ))
        {
            return false;
        }
        state.windows.host = host;
        state.opening_app = app;
        state.opening_since = Some(Instant::now());
        true
    }

    pub fn show_window(&mut self, vm: &str, id: u64) {
        self.window(vm, id, false);
    }

    pub fn close_window(&mut self, vm: &str, id: u64) {
        self.window(vm, id, true);
    }

    /// Only a window in the last list, and only while no agent or other place holds the screen.
    fn window(&mut self, vm: &str, id: u64, close: bool) {
        let Some(screen) = self.sandboxes.get(vm) else {
            return;
        };
        let state = screen.shared.lock();
        let listed = state
            .windows
            .list
            .as_ref()
            .is_some_and(|list| list.iter().any(|w| w.id == id));
        let free = match state.view {
            View::On { holder, .. } => {
                holder == Holder::Nobody || holder == Holder::Person && state.mine
            }
            _ => false,
        };
        drop(state);
        if listed && free {
            self.send(vm, stream::WINDOW, json!({"id":id,"close":close}));
        }
    }
    pub fn size(&mut self, vm: &str, w: u16, h: u16) {
        if !(1..=1920).contains(&w) || !(1..=1200).contains(&h) {
            return;
        }
        if self.host.is_none()
            && let Some(screen) = self.sandboxes.get_mut(vm)
        {
            screen.size = Some((w, h));
            let mut state = screen.shared.lock();
            if let View::On { holder, .. } = &state.view {
                let mut view = sample::sized(screen.frame, self.words, screen.size);
                if let View::On { holder: owner, .. } = &mut view {
                    *owner = *holder;
                }
                state.view = view;
                state.changed = true;
            }
            return;
        }
        self.send(vm, stream::SIZE, json!({"w":w,"h":h}));
    }
}

fn chunks(text: &str) -> Option<VecDeque<String>> {
    if text.len() > 100 * 1024 || text.contains('\0') {
        return None;
    }
    let normalized = text.replace("\r\n", "\n");
    let mut rest = normalized.as_str();
    let mut chunks = VecDeque::new();
    while !rest.is_empty() {
        let end = rest.char_indices().nth(2000).map_or(rest.len(), |(i, _)| i);
        chunks.push_back(rest[..end].into());
        rest = &rest[end..];
    }
    Some(chunks)
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "window"))]
impl Screens {
    pub(crate) fn record_input(&mut self, vm: &str) -> impl Fn() -> Vec<Value> + use<> {
        let (send, receive) = mpsc::sync_channel(128);
        self.sandboxes.get_mut(vm).unwrap().send = Some(send);
        move || receive.try_iter().map(|control| control.1).collect()
    }
}
