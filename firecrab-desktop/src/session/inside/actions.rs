use std::collections::HashMap;
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::Duration;

use crate::guest::access::Forward;
use crate::guest::apps::install::{Progress, Tracker};
use crate::guest::apps::{self, Act as App, Problem};
use crate::guest::podbag::{self, Act as Pod};
use crate::guest::shell::Stop;
use crate::guest::{Lack, Step};
use crate::words::{Text, Words};

use super::service::{Connection, seconds};
use super::{Activity, Applications, Failure, Message, POLL, Pages, send, try_job};

mod run;
use run::Output;

/// The serial distinguishes a second question about the same row.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub vm: String,
    pub name: String,
    serial: u64,
    queue: Queue,
}

impl Key {
    pub(crate) fn reads_processes(&self) -> bool {
        self.queue == Queue::Processes
    }

    pub(crate) fn target(&self) -> &str {
        match self.queue {
            Queue::Apps => self.name.strip_prefix("app:"),
            Queue::Processes => self.name.strip_prefix("processes:"),
            Queue::Other => self.name.strip_prefix("terminal:").or_else(|| {
                self.name
                    .strip_prefix("address:")?
                    .rsplit_once(':')
                    .map(|(name, _)| name)
            }),
            _ => None,
        }
        .unwrap_or(&self.name)
    }
}

pub enum Act {
    Podbag(Pod),
    Apps(App),
    Registered(String),
    Create(super::draft::Creation),
    Address {
        name: String,
        port: u16,
        browser: bool,
    },
    Terminal(String),
    Processes(String),
    Find(String),
}

impl From<Pod> for Act {
    fn from(act: Pod) -> Self {
        Self::Podbag(act)
    }
}

impl From<App> for Act {
    fn from(act: App) -> Self {
        Self::Apps(act)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Queue {
    Short,
    Long,
    Apps,
    Processes,
    Find,
    Other,
}

impl Queue {
    fn same_family(self, other: Self) -> bool {
        self == other
            || matches!(
                (self, other),
                (Self::Short, Self::Long) | (Self::Long, Self::Short)
            )
    }
}

impl Act {
    pub fn secret(&self) -> Option<(&str, &Secret)> {
        let Self::Create(c) = self else {
            return None;
        };
        c.secret
            .as_ref()
            .map(|(name, value)| (name.as_str(), value))
    }

    fn queue(&self) -> Queue {
        match self {
            _ if self.long() => Queue::Long,
            Self::Podbag(_) => Queue::Short,
            Self::Apps(_) | Self::Registered(_) => Queue::Apps,
            Self::Processes(_) => Queue::Processes,
            Self::Find(_) => Queue::Find,
            _ => Queue::Other,
        }
    }

    fn name(&self) -> &str {
        match self {
            Self::Podbag(pod) => match pod {
                Pod::Prepare | Pod::Update | Pod::Check | Pod::StartWithSandbox(_) => "@engine",
                Pod::Create(new) => &new.name,
                Pod::Start(n)
                | Pod::Stop(n)
                | Pod::Restart(n)
                | Pod::Rename { name: n, .. }
                | Pod::Remove { name: n, .. }
                | Pod::Pull(n)
                | Pod::RemoveImage(n)
                | Pod::CreateVolume(n)
                | Pod::RemoveVolume(n)
                | Pod::RemoveNetwork(n)
                | Pod::StopProject(n)
                | Pod::RemoveProjectData(n) => n,
                Pod::Up(c) | Pod::Down(c) => &c.name,
                Pod::Clean(_) => "@clean",
            },
            Self::Apps(app) => match app {
                App::PrepareWindows | App::Repair | App::Update(None) => "@packages",
                App::Install(n)
                | App::Shelf { key: n, .. }
                | App::Remove(n)
                | App::Update(Some(n))
                | App::Launch(n)
                | App::Close(n)
                | App::Launcher { id: n, .. } => n,
            },
            Self::Create(c) => &c.new.name,
            Self::Address { name, .. }
            | Self::Terminal(name)
            | Self::Processes(name)
            | Self::Registered(name) => name,
            Self::Find(_) => "@find",
        }
    }

    fn key_name(&self) -> String {
        match self {
            Self::Apps(_) | Self::Registered(_) => format!("app:{}", self.name()),
            Self::Processes(name) => format!("processes:{name}"),
            Self::Address { name, port, .. } => format!("address:{name}:{port}"),
            Self::Terminal(name) => format!("terminal:{name}"),
            _ => self.name().into(),
        }
    }

    fn writes_packages(&self) -> bool {
        matches!(
            self,
            Self::Podbag(Pod::Prepare | Pod::Update)
                | Self::Apps(
                    App::PrepareWindows
                        | App::Repair
                        | App::Update(_)
                        | App::Install(_)
                        | App::Remove(_)
                        | App::Shelf { .. }
                )
        )
    }

    fn long(&self) -> bool {
        matches!(
            self,
            Self::Create(_)
                | Self::Podbag(
                    Pod::Prepare | Pod::Update | Pod::Pull(_) | Pod::Create(_) | Pod::Up(_)
                )
        )
    }

    fn question(&self) -> Option<(Text, Text, Option<bool>)> {
        use podbag::What::Volumes;
        let mut data = None;
        let mut text = "guest.review";
        let confirm = match self {
            Self::Podbag(act) => match act {
                Pod::Prepare => "guest.prepare",
                Pod::Update => "command.update.name",
                Pod::Remove { data: checked, .. } => {
                    data = Some(*checked);
                    "guest.delete"
                }
                Pod::RemoveVolume(_) | Pod::Clean(Volumes) | Pod::RemoveProjectData(_) => {
                    text = "guest.loses_data";
                    "guest.delete"
                }
                Pod::RemoveNetwork(_) | Pod::RemoveImage(_) | Pod::Clean(_) | Pod::Down(_) => {
                    "guest.delete"
                }
                Pod::Up(_) => "guest.up",
                _ => return None,
            },
            Self::Apps(act) => match act {
                App::PrepareWindows => "guest.prepare",
                App::Install(_) | App::Shelf { .. } => "guest.install",
                App::Remove(_) => {
                    text = "apps_keeps_home";
                    "guest.delete_program_button"
                }
                App::Update(_) => "command.update.name",
                App::Repair => {
                    text = "apps_repair";
                    "guest.repair"
                }
                App::Close(_) => {
                    text = "apps_close_loss";
                    "word.close"
                }
                App::Launcher { put: false, .. } => "guest.unpin",
                _ => return None,
            },
            _ => return None,
        };
        Some((confirm, text, data))
    }
}

#[derive(Clone)]
pub enum Plan {
    Podbag(podbag::Plan),
    Apps(apps::Plan),
}

#[derive(Clone)]
pub struct Question {
    pub title: Text,
    pub text: Text,
    pub confirm: Text,
    pub data: Option<bool>,
    pub changed: bool,
    pub install: Option<apps::install::Review>,
    subject: Option<Subject>,
}

#[derive(Clone)]
enum Subject {
    Named(Text, String),
    Count(Text, usize),
    Setup(String, Box<podbag::Setup>),
}

impl Question {
    pub fn heading(&self, words: Words) -> String {
        if let Some(view) = &self.install {
            return view.title.clone();
        }
        match &self.subject {
            Some(Subject::Named(key, name)) => words.fill(key, &[("name", name)]),
            Some(Subject::Count(key, count)) => words.count(key, *count as u64),
            Some(Subject::Setup(vm, setup)) => words.fill(
                self.title,
                &[
                    ("sandbox", vm),
                    ("old", &setup.from),
                    ("version", setup.version),
                ],
            ),
            None => words.t(self.title).into(),
        }
    }

    pub fn message(&self, words: Words) -> Option<String> {
        if let Some(Subject::Setup(_, setup)) = &self.subject {
            let source = match setup.download {
                Some(n) => words.fill(
                    "guest.setup_download",
                    &[
                        ("size", &((n + 500_000) / 1_000_000).to_string()),
                        ("version", setup.version),
                    ],
                ),
                None => words.t("guest.setup_cached").into(),
            };
            return Some(format!("{source}\n{}", words.t("guest.setup_start")));
        }
        if self.install.is_some() && self.text == "guest.review" {
            return None;
        }
        if self.deleting() && matches!(self.text, "guest.review" | "guest.loses_data") {
            return None;
        }
        Some(words.t(self.text).into())
    }

    pub fn deleting(&self) -> bool {
        matches!(self.subject, Some(Subject::Named(..) | Subject::Count(..)))
    }

    pub fn button(&self, words: Words, _: &Plan) -> String {
        self.install
            .as_ref()
            .map_or_else(|| words.t(self.confirm).into(), |view| view.button.clone())
    }
}

impl podbag::What {
    pub fn singular(self, words: Words) -> &'static str {
        words.t(match self {
            Self::Containers => "scene.ctl.container",
            Self::Images => "option.--template.label",
            Self::Volumes => "option.volume:<TARGET>.label",
            Self::Networks => "field.network",
        })
    }
}

impl apps::Plan {
    pub fn removed_kind(&self, words: Words, row: &apps::Package) -> &'static str {
        if matches!(&self.act, App::Remove(name) if name == &row.name) {
            words.t("apps.program")
        } else {
            words.t("guest.package")
        }
    }
}

impl Pages {
    fn subject(&self, vm: &str, act: &Act, changes: &Plan) -> Option<Subject> {
        use podbag::What::*;
        let kind = match act {
            Act::Podbag(Pod::Down(project)) => {
                return Some(Subject::Named("guest.delete_project", project.name.clone()));
            }
            Act::Apps(App::Remove(package)) => {
                let name = self
                    .apps(vm)
                    .known()
                    .unwrap_or_default()
                    .iter()
                    .find(|app| app.package.as_ref() == Some(package) && !app.name.is_empty())
                    .map_or(package, |app| &app.name);
                return Some(Subject::Named("guest.delete_program", name.clone()));
            }
            Act::Podbag(Pod::Clean(kind)) => *kind,
            Act::Podbag(Pod::Remove { .. }) => Containers,
            Act::Podbag(Pod::RemoveImage(_)) => Images,
            Act::Podbag(Pod::RemoveVolume(_) | Pod::RemoveProjectData(_)) => Volumes,
            Act::Podbag(Pod::RemoveNetwork(_)) => Networks,
            _ => return None,
        };
        let Plan::Podbag(plan) = changes else {
            return None;
        };
        let (single, multiple) = match kind {
            Containers => ("guest.delete_container", "guest.remove_containers"),
            Images => ("guest.delete_image", "guest.remove_images"),
            Volumes => ("guest.delete_volume", "guest.remove_volumes"),
            Networks => ("guest.delete_network", "guest.remove_networks"),
        };
        // Volumes listed below a container are not additional containers.
        let mut rows = plan.goes.iter().filter(|row| row.kind == kind);
        let Some(row) = rows.next() else {
            return Some(Subject::Count(multiple, 0));
        };
        let count = 1 + rows.count();
        if count == 1 {
            let name = if row.name.is_empty() {
                &row.id
            } else {
                &row.name
            };
            if !name.is_empty() {
                return Some(Subject::Named(single, name.clone()));
            }
        }
        Some(Subject::Count(multiple, count))
    }
}

pub struct Secret(pub(super) String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        let mut bytes = std::mem::take(&mut self.0).into_bytes();
        bytes.fill(0);
        std::hint::black_box(bytes);
    }
}

impl Secret {
    pub fn expose(&self) -> &str {
        &self.0
    }
}

pub enum News {
    Plan {
        key: Key,
        plan: Plan,
    },
    Secret {
        vm: String,
        container: String,
        name: String,
        value: Secret,
    },
    Address {
        key: Key,
        address: String,
        browser: bool,
    },
    Shell {
        vm: String,
        container: String,
        command: Command,
    },
    Processes {
        key: Key,
        lines: Vec<String>,
    },
    Found {
        key: Key,
        rows: Vec<apps::Found>,
    },
    Done {
        key: Key,
        result: podbag::Done,
        notice: Option<(Text, String)>,
    },
    Failed {
        key: Key,
        text: String,
        details: Vec<String>,
        lack: Option<Lack>,
    },
}

/// A failed task as a person sees it: one sentence, and the program's lines on request.
pub struct Fault {
    pub text: String,
    pub details: Vec<String>,
}

impl News {
    pub(super) fn vm(&self) -> &str {
        match self {
            Self::Secret { vm, .. } | Self::Shell { vm, .. } => vm,
            Self::Plan { key, .. }
            | Self::Address { key, .. }
            | Self::Processes { key, .. }
            | Self::Found { key, .. }
            | Self::Done { key, .. }
            | Self::Failed { key, .. } => &key.vm,
        }
    }
}

pub struct Pending {
    pub key: Key,
    pub image: String,
    pub ports: Vec<podbag::Port>,
    pub error: Option<String>,
    created: bool,
}

struct Request {
    tracker: Option<Arc<Tracker>>,
    act: Act,
    approved: Option<Plan>,
    preview: bool,
}

enum Phase {
    Queued(Box<Request>),
    Running,
    Question(Box<Request>),
}

struct Work {
    checking_packages: bool,
    writes_packages: bool,
    shelf: Vec<apps::Found>,
    key: Key,
    step: Step,
    rate: crate::download::Rate,
    reading: crate::download::Reading,
    began: std::time::Instant,
    stop: Stop,
    follows: bool,
    phase: Phase,
    activity: Option<(std::time::Instant, Activity)>,
    question: Option<Question>,
    tracker: Option<Arc<Tracker>>,
    added: Option<String>,
}

impl Drop for Work {
    fn drop(&mut self) {
        self.stop.ask();
    }
}

enum Tunnel {
    Local(Forward),
    Sample(u16),
}

impl Tunnel {
    fn port(&self) -> Option<u16> {
        match self {
            Self::Local(link) => link.alive().then_some(link.port),
            Self::Sample(port) => Some(*port),
        }
    }
}

#[derive(PartialEq)]
enum PackagePage {
    Apps(crate::nav::Shelf, Option<String>),
    Sandbox(String, crate::nav::Section),
}

impl crate::session::Session {
    // A window and a terminal each have one current page. Browser tabs track their own requests.
    pub(crate) fn package_page(&mut self, nav: &crate::nav::Nav) {
        use crate::nav::Page;
        let page = match nav.page() {
            Page::Apps(shelf) => Some(PackagePage::Apps(*shelf, nav.filter().map(str::to_owned))),
            Page::Sandbox => self
                .chosen()
                .map(|vm| PackagePage::Sandbox(vm.id.clone(), nav.section(&vm.id))),
            _ => None,
        };
        if self.inside.actions.package_page != page {
            self.inside.cancel_package_check();
            self.inside.actions.package_page = page;
        }
    }
}

struct ProcessList {
    name: String,
    read: Option<super::Read<Vec<String>>>,
}

#[derive(Default)]
pub(super) struct Actions {
    package_page: Option<PackagePage>,
    work: Vec<Work>,
    pending: Vec<Pending>,
    errors: HashMap<Key, Fault>,
    added: HashMap<String, Vec<String>>,
    processes: HashMap<String, ProcessList>,
    forwards: HashMap<(String, u16, bool), Arc<Tunnel>>,
    windows: HashMap<Key, Viewer>,
}

struct Viewer {
    _close: mpsc::Sender<()>,
    count: Arc<AtomicUsize>,
}

impl Actions {
    pub(super) fn page(&mut self, looks: &[super::Look<'_>]) {
        self.added.retain(|vm, _| {
            looks.contains(&super::Look {
                vm,
                what: super::What::Apps(crate::nav::Shelf::Add),
            })
        });
    }

    pub(super) fn visible(&mut self, looks: &[super::Look<'_>]) {
        for work in &self.work {
            if let Some(t) = &work.tracker {
                t.show(looks.iter().any(|look| {
                    look.vm == work.key.vm && matches!(look.what, super::What::Apps(_))
                }));
            }
        }
    }

    pub(super) fn writing_apps(&self, vm: &str) -> bool {
        self.work.iter().any(|work| {
            work.key.vm == vm
                && work.key.queue == Queue::Apps
                && (matches!(work.phase, Phase::Running) || work.activity.is_some())
        })
    }

    pub(super) fn forget(&mut self, vm: &str) {
        self.work.retain(|w| w.key.vm != vm);
        self.pending.retain(|p| p.key.vm != vm);
        self.errors.retain(|k, _| k.vm != vm);
        self.added.remove(vm);
        self.processes.remove(vm);
        self.disconnect(vm);
        self.windows.retain(|key, _| key.vm != vm);
    }

    pub(super) fn disconnect(&mut self, vm: &str) {
        self.forwards.retain(|(id, _, _), _| id != vm);
    }

    pub(super) fn seen(&mut self, vm: &str, rows: &podbag::Snapshot) {
        self.pending.retain(|p| {
            p.key.vm != vm || !p.created || !rows.containers.iter().any(|c| c.name == p.key.name)
        });
    }

    pub(super) fn progress(&mut self, key: &Key, step: Step) {
        if let Some(work) = self.work.iter_mut().find(|w| w.key == *key) {
            if let Step::Downloading { part, of } = step {
                work.reading = work.rate.sample(work.began.elapsed(), part, of);
            }
            work.step = step;
        }
    }
}

pub(super) struct ResultOfAct {
    key: Key,
    output: Result<Output, Failure>,
}

impl Pages {
    pub fn installing(&self, vm: &str, name: Option<&str>) -> Option<Progress> {
        self.actions
            .work
            .iter()
            .filter(|work| {
                work.key.vm == vm
                    && name.is_none_or(|name| work.key.name == name)
                    && matches!(work.phase, Phase::Running)
            })
            .find_map(|work| {
                let w = self.words;
                match work.step {
                    Step::Downloading { part, of } if part > 0 || of.is_some() => Some(Progress {
                        text: crate::session::imports::transfer(w, part, of, work.reading),
                        fraction: of.filter(|n| *n > 0).map(|n| part.min(n) as f32 / n as f32),
                    }),
                    Step::Layer { done, of, .. } if of > 0 => Some(Progress {
                        text: w.fill(
                            "simages.layers",
                            &[("done", &done.to_string()), ("of", &of.to_string())],
                        ),
                        fraction: Some(done.min(of) as f32 / of as f32),
                    }),
                    _ => work.tracker.as_ref().map(|t| t.line(w)),
                }
            })
    }

    pub fn added(&self, vm: &str) -> &[String] {
        self.actions.added.get(vm).map_or(&[], Vec::as_slice)
    }

    pub(crate) fn notice(&self, key: &Key, (label, detail): (Text, String)) -> String {
        let text = self.words.t(label);
        if label.starts_with("account.reason.") {
            let mut message = self.words.fill("account.app", &[("reason", text)]);
            if !detail.is_empty() {
                message.push(' ');
                message.push_str(&detail);
            }
            return message;
        }
        if label != "install.done" {
            return text.into();
        }
        let name = key.target();
        let program = self
            .shelf(&key.vm)
            .known()
            .unwrap_or_default()
            .iter()
            .find(|c| c.key == name || c.packages.values().any(|p| p == name))
            .map_or(name, |c| c.title(self.words));
        let vm = self
            .row(&key.vm)
            .map_or(key.vm.as_str(), |r| r.vm.name.as_str());
        format!("{text} · {program} · {vm}")
    }

    pub fn busy(&self, vm: &str, name: &str) -> Option<(&Key, &Step)> {
        self.actions
            .work
            .iter()
            .find(|w| {
                w.key.vm == vm
                    && w.key.name == name
                    && !(w.key.queue == Queue::Find && w.stop.asked())
            })
            .map(|w| (&w.key, &w.step))
    }

    pub fn waiting(&self, key: &Key) -> bool {
        self.actions
            .work
            .iter()
            .any(|w| w.key == *key && matches!(w.phase, Phase::Queued(_)))
    }

    pub(crate) fn work_counts(&self) -> (usize, usize) {
        let jobs = self
            .actions
            .work
            .iter()
            .filter(|w| {
                !matches!(w.key.queue, Queue::Find | Queue::Processes)
                    && !matches!(w.phase, Phase::Question(_))
                    && !w.stop.asked()
            })
            .count();
        let connections = self
            .actions
            .forwards
            .values()
            .filter(|f| f.port().is_some())
            .count();
        let windows = self
            .actions
            .windows
            .values()
            .map(|v| v.count.load(Ordering::Relaxed))
            .sum::<usize>();
        (jobs, connections + windows)
    }

    pub(crate) fn writing_packages(&self, vm: &str) -> bool {
        self.activity(vm).is_some()
            || self.actions.work.iter().any(|work| {
                work.key.vm == vm && work.writes_packages && matches!(work.phase, Phase::Running)
            })
    }

    pub fn activity(&self, vm: &str) -> Option<Text> {
        self.actions
            .work
            .iter()
            .filter(|w| w.key.vm == vm)
            .find_map(|w| w.activity.as_ref().map(|(_, a)| a.label))
            .or_else(|| {
                self.row(vm)?
                    .watches
                    .values()
                    .find_map(|w| w.activity.as_ref().map(|a| a.label))
            })
    }

    pub fn pending(&self, vm: &str) -> impl Iterator<Item = &Pending> {
        self.actions.pending.iter().filter(move |p| p.key.vm == vm)
    }

    pub fn error(&self, vm: &str, name: &str) -> Option<(&Key, &Fault)> {
        self.actions
            .errors
            .iter()
            .filter(|(k, _)| k.vm == vm && k.name == name)
            .max_by_key(|(k, _)| k.serial)
    }

    pub fn dismiss(&mut self, key: &Key) {
        self.actions.errors.remove(key);
        self.actions
            .pending
            .retain(|p| p.key != *key || p.error.is_none());
    }

    pub(crate) fn checking_packages(&self, key: &Key) -> bool {
        self.actions
            .work
            .iter()
            .any(|w| w.key == *key && w.checking_packages)
    }

    pub(crate) fn cancel_package_check(&mut self) -> bool {
        let Some(work) = self.actions.work.iter().find(|w| w.checking_packages) else {
            return false;
        };
        self.stop(&work.key.clone());
        true
    }

    pub fn stop(&mut self, key: &Key) {
        self.actions.work.retain(|w| {
            if w.key != *key {
                return true;
            }
            w.stop.ask();
            // A preview has no side effects to collect. Its serial rejects any late reply.
            !w.checking_packages && matches!(w.phase, Phase::Running)
        });
        self.news
            .retain(|n| !matches!(n,News::Plan { key:k,.. } if k == key));
        if !self.actions.work.iter().any(|w| w.key == *key) {
            self.actions.pending.retain(|p| p.key != *key || p.created);
        }
    }

    pub fn question(&self, key: &Key) -> Option<&Question> {
        self.actions
            .work
            .iter()
            .find(|w| w.key == *key)?
            .question
            .as_ref()
    }

    pub fn find(&mut self, vm: &str, query: &str) -> Option<Key> {
        self.act(vm, Act::Find(query.into()))
    }

    pub fn shelf_hits(&self, vm: &str, text: &str) -> Vec<apps::Found> {
        let Some(data) = self.programs(vm, crate::nav::Shelf::Add).known() else {
            return vec![];
        };
        let mut hits = apps::search::shelf(
            data.shelf.as_deref().unwrap_or_default(),
            data.family,
            self.words,
            text,
        );
        self.hide_installed(vm, &mut hits);
        hits
    }

    fn hide_installed(&self, vm: &str, hits: &mut Vec<apps::Found>) {
        let Some(rows) = self.apps(vm).known() else {
            return;
        };
        let added = self.added(vm);
        hits.retain(|hit| {
            let name = &hit.package.name;
            added.contains(name) || !rows.iter().any(|row| row.package.as_ref() == Some(name))
        });
    }

    pub fn read_processes(&mut self, vm: &str, name: &str) -> Option<Key> {
        // Returning to a container can reuse a read that is already in flight.
        self.actions.processes.insert(
            vm.into(),
            ProcessList {
                name: name.into(),
                read: None,
            },
        );
        self.act(vm, Act::Processes(name.into()))
    }

    pub fn processes(&self, vm: &str, name: &str) -> super::View<'_, Vec<String>> {
        if let Some(lack) = self.row(vm).and_then(|row| row.blocked.as_ref()) {
            return super::View::Lack(lack);
        }
        let read = self
            .actions
            .processes
            .get(vm)
            .filter(|list| list.name == name)
            .and_then(|list| list.read.as_ref());
        super::view(read, false, self.words)
    }

    pub(crate) fn process_lines(&self, vm: &str, name: &str) -> Vec<String> {
        use super::View;
        match self.processes(vm, name) {
            View::Known { what, .. } if what.is_empty() => {
                vec![self.words.t("containers.empty_processes").into()]
            }
            View::Known { what, .. } => what.clone(),
            View::Failed(text, details) => [text.into()]
                .into_iter()
                .chain(details.iter().cloned())
                .collect(),
            View::Lack(lack) => vec![lack.message(self.words)],
            View::Reading => vec![self.words.of(crate::words::label::LOADING).into()],
        }
    }

    pub fn address(&mut self, vm: &str, name: &str, port: u16, browser: bool) -> Option<Key> {
        self.act(
            vm,
            Act::Address {
                name: name.into(),
                port,
                browser,
            },
        )
    }

    pub fn terminal(&mut self, vm: &str, name: &str) -> Option<Key> {
        self.act(vm, Act::Terminal(name.into()))
    }

    pub fn plan(&mut self, vm: &str, act: impl Into<Act>) -> Option<Key> {
        let act = act.into();
        act.question()?;
        self.act(vm, act)
    }

    // Only an interactive request supersedes the previous unapproved question.
    pub(crate) fn package_plan(&mut self, vm: &str, act: App) -> Option<Key> {
        self.cancel_package_check();
        self.plan(vm, act)
    }

    pub fn act(&mut self, vm: &str, act: impl Into<Act>) -> Option<Key> {
        let act = act.into();
        let name = act.key_name();
        let mut shelf = Vec::new();
        if let Act::Find(query) = &act {
            shelf = self.shelf_hits(vm, query);
            self.news
                .retain(|n| !matches!(n, News::Found { key, .. } if key.vm == vm));
            for work in self
                .actions
                .work
                .iter_mut()
                .filter(|w| w.key.vm == vm && w.key.queue == Queue::Find)
            {
                if let Phase::Queued(request) = &mut work.phase {
                    request.act = Act::Find(query.clone());
                    work.shelf = shelf;
                    return Some(work.key.clone());
                }
                work.stop.ask();
            }
        }
        if self.busy(vm, &name).is_some() {
            return None;
        }
        let key = Key {
            vm: vm.into(),
            name,
            queue: act.queue(),
            serial: self.number(),
        };
        let row = self.row(vm)?;
        if let Some(lack) = row.blocked.clone() {
            self.failed(key, lack.into());
            return None;
        }
        self.actions
            .errors
            .retain(|k, _| k.vm != vm || k.name != key.name || !k.queue.same_family(key.queue));
        let new = match &act {
            Act::Create(c) => Some(&c.new),
            Act::Podbag(Pod::Create(new)) => Some(new),
            _ => None,
        };
        if let Some(new) = new {
            self.actions
                .pending
                .retain(|p| p.key.vm != vm || p.key.name != key.name || p.error.is_none());
            self.actions.pending.push(Pending {
                key: key.clone(),
                image: new.image.clone(),
                ports: new.ports.clone(),
                error: None,
                created: false,
            });
        }
        let preview = act.question().is_some();
        let checking_packages = preview && matches!(act, Act::Apps(_)) && act.writes_packages();
        let follows = matches!(
            act,
            Act::Create(_) | Act::Podbag(Pod::Start(_) | Pod::Restart(_) | Pod::Create(_))
        );
        let phase = Phase::Queued(Box::new(Request {
            tracker: None,
            act,
            preview,
            approved: None,
        }));
        self.actions.work.push(Work {
            checking_packages,
            writes_packages: false,
            shelf,
            key: key.clone(),
            step: Step::Checking,
            rate: Default::default(),
            reading: Default::default(),
            began: std::time::Instant::now(),
            stop: Stop::default(),
            follows,
            phase,
            activity: None,
            question: None,
            tracker: None,
            added: None,
        });
        self.start();
        Some(key)
    }

    /// Changing the checkbox requests a new, exact list of the data that will go.
    pub fn data(&mut self, key: &Key, data: bool) -> Option<Key> {
        let work = self.actions.work.iter().find(|w| w.key == *key)?;
        let Phase::Question(request) = &work.phase else {
            return None;
        };
        let Act::Podbag(Pod::Remove { name, .. }) = &request.act else {
            return None;
        };
        let act = Pod::Remove {
            name: name.clone(),
            data,
        };
        self.stop(key);
        self.plan(&key.vm, act)
    }

    pub fn go(&mut self, key: &Key) -> bool {
        let Some(work) = self.actions.work.iter_mut().find(|w| w.key == *key) else {
            return false;
        };
        if !matches!(work.phase, Phase::Question(_)) {
            return false;
        }
        if work
            .question
            .as_ref()
            .and_then(|q| q.install.as_ref())
            .is_some_and(|i| i.short.is_some())
        {
            return false;
        }
        work.question = None;
        work.checking_packages = false;
        if let Phase::Question(mut request) = std::mem::replace(&mut work.phase, Phase::Running) {
            if let Some(Plan::Apps(plan)) = &request.approved {
                let tx = self.send.clone();
                let key = key.clone();
                let tracker = Tracker::for_plan(plan, move || {
                    if let Some(tx) = &tx {
                        send(tx, Message::Step(key.clone(), Step::Installing));
                    }
                });
                work.tracker = tracker.clone();
                request.tracker = tracker;
            }
            work.phase = Phase::Queued(request);
        }
        self.news
            .retain(|n| !matches!(n,News::Plan { key:k,.. } if k == key));
        self.start();
        true
    }

    pub(super) fn start(&mut self) {
        loop {
            let Some(i) = self.actions.work.iter().position(|w| {
                matches!(w.phase, Phase::Queued(_))
                    && w.activity.as_ref().is_none_or(|(at, _)| *at <= self.now)
                    && (w.key.queue != Queue::Find || !self.actions.writing_apps(&w.key.vm))
                    && (w.key.queue == Queue::Other
                        || !self.actions.work.iter().any(|other| {
                            other.key.vm == w.key.vm
                                && other.key.queue == w.key.queue
                                && matches!(other.phase, Phase::Running)
                        }))
            }) else {
                return;
            };
            let work = &mut self.actions.work[i];
            let key = work.key.clone();
            let stop = work.stop.clone();
            let activity = work.activity.as_ref().map(|(_, wait)| wait.clone());
            let Phase::Queued(request) = std::mem::replace(&mut work.phase, Phase::Running) else {
                continue;
            };
            work.writes_packages = !request.preview && request.act.writes_packages();
            let Some(link) = self.row(&key.vm).map(|r| r.link.clone()) else {
                self.actions.work.remove(i);
                continue;
            };
            let tx = self.send.clone();
            let words = self.words;
            let existing = if let Act::Address { port, ref name, .. } = request.act {
                self.actions
                    .forwards
                    .get(&(key.vm.clone(), port, name == "::1"))
                    .cloned()
            } else {
                None
            };
            let run = move || {
                let target = key.clone();
                let tell = move |step| {
                    if let Some(tx) = &tx {
                        send(tx, Message::Step(target.clone(), step));
                    }
                };
                let output = try_job(|| {
                    let _claim = link.guests.claim(&key.vm, &key.name)?;
                    request.run(link, words, &stop, existing, activity, tell)
                })
                .map_err(|_| Failure::said(words.t("guest.failed")))
                .and_then(|a| a);
                ResultOfAct { key, output }
            };
            if let Some(tx) = self.send.clone() {
                std::thread::spawn(move || send(&tx, Message::Action(Box::new(run()))));
            } else {
                self.finish(run());
            }
        }
    }

    pub(super) fn finished(&mut self, result: ResultOfAct) {
        self.finish(result);
        self.start();
    }

    fn failed(&mut self, key: Key, error: Failure) {
        if matches!(error, Failure::Lack(Lack::Kernel(_)))
            && let Some(row) = self.rows.iter_mut().find(|r| r.id() == key.vm)
        {
            row.needs_update = true;
        }
        let text = error.message(self.words);
        let details = error.details().to_vec();
        if let Some(p) = self.actions.pending.iter_mut().find(|p| p.key == key) {
            p.error = Some(text.clone());
        }
        if key.reads_processes() {
            self.remember_processes(&key, Err(error.clone()));
        } else {
            let fault = Fault {
                text: text.clone(),
                details: details.clone(),
            };
            self.actions.errors.insert(key.clone(), fault);
        }
        let lack = match error {
            Failure::Lack(lack) => Some(lack),
            _ => None,
        };
        self.news.push(News::Failed {
            key,
            text,
            details,
            lack,
        });
    }

    fn watch_window(&mut self, key: Key, mut window: apps::Window, registered: bool) {
        let Some(link) = self.row(&key.vm).map(|row| row.link.clone()) else {
            return;
        };
        let (close, closed) = mpsc::channel();
        self.actions.windows.insert(
            key.clone(),
            Viewer {
                _close: close,
                count: window.count.clone(),
            },
        );
        let tx = self.send.clone();
        let words = self.words;
        std::thread::spawn(move || {
            let cancelled = || !matches!(closed.try_recv(), Err(mpsc::TryRecvError::Empty));
            let wait = || -> Result<(), Problem> {
                if window.first_picture(cancelled)? {
                    drop(window);
                    if cancelled() {
                        return Ok(());
                    }
                    let id = key.target().to_owned();
                    let connection = link.clone();
                    window = link
                        .programs(words, false, move |apps| {
                            apps.launch(&connection, &id, words, registered, &mut || {})
                        })?
                        .ok_or(Problem::Invalid)?;
                    if window.first_picture(cancelled)? {
                        return Err(Problem::Invalid);
                    }
                }
                if let Some(tx) = &tx {
                    send(
                        tx,
                        Message::WindowStarted(key.clone(), window.notice(), window.count.clone()),
                    );
                }
                while let Err(mpsc::RecvTimeoutError::Timeout) =
                    closed.recv_timeout(Duration::from_secs(1))
                {
                    if window.ended()?.is_some() {
                        break;
                    }
                }
                Ok(())
            };
            let result = wait();
            if let Some(tx) = tx {
                send(&tx, Message::WindowEnded(key, result.err()));
            }
        });
    }

    pub(super) fn window_started(
        &mut self,
        key: Key,
        notice: Option<(Text, String)>,
        count: Arc<AtomicUsize>,
    ) {
        if let Some(viewer) = self.actions.windows.get_mut(&key) {
            // A fallback launch may have replaced the first viewer.
            viewer.count = count;
            self.changed(&key.vm, key.queue);
            self.news.push(News::Done {
                key,
                result: podbag::Done::default(),
                notice,
            });
        }
    }

    pub(super) fn window_ended(&mut self, key: Key, problem: Option<apps::Problem>) {
        if self.actions.windows.remove(&key).is_some() {
            self.changed(&key.vm, Queue::Apps);
            if let Some(problem) = problem {
                self.failed(key, Failure::apps(problem, self.words));
            }
        }
    }

    fn changed(&mut self, vm: &str, queue: Queue) {
        if let Some(row) = self.rows.iter_mut().find(|row| row.id() == vm) {
            for (&what, watch) in &mut row.watches {
                if matches!(
                    (what, queue),
                    (super::What::Podbag(_), Queue::Short | Queue::Long)
                        | (super::What::Apps(_), Queue::Apps)
                ) {
                    watch.next = Some(self.now);
                }
            }
        }
        self.tick(self.now);
    }

    fn ask(&mut self, index: usize, act: Act, changes: Plan, changed: bool) {
        let mut key = self.actions.work[index].key.clone();
        if changed {
            let serial = self.number();
            if let Some(pending) = self.actions.pending.iter_mut().find(|p| p.key == key) {
                pending.key.serial = serial;
            }
            key.serial = serial;
        }
        let (confirm, mut text, data) = act.question().unwrap_or_else(|| {
            let button = if matches!(act, Act::Create(_)) {
                "containers.run"
            } else {
                "command.run"
            };
            (button, "guest.podbag_changed", None)
        });
        if matches!(act, Act::Apps(App::Repair)) {
            text = match self
                .programs(&key.vm, crate::nav::Shelf::Installed)
                .known()
                .map(|p| p.family)
            {
                Some(apps::Family::Apt) => text,
                Some(apps::Family::Pacman) => "apps.repair_pacman",
                _ => "apps.repair_needed",
            };
        }
        let install = if let Plan::Apps(plan) = &changes {
            let name = self
                .apps(&key.vm)
                .known()
                .unwrap_or_default()
                .iter()
                .find(|a| a.package.as_deref() == Some(key.target()))
                .map(|a| a.name.as_str());
            let vm = self
                .row(&key.vm)
                .map_or(key.vm.as_str(), |row| row.vm.name.as_str());
            plan.question(vm, name, self.words)
        } else {
            None
        };
        let mut title = "guest.review_title";
        let subject = if let Plan::Podbag(plan) = &changes
            && let Some(setup) = &plan.setup
        {
            title = if matches!(act, Act::Podbag(Pod::Update)) {
                "guest.update_title"
            } else {
                "guest.setup_title"
            };
            let name = self.row(&key.vm).map_or(&key.vm, |row| &row.vm.name);
            Some(Subject::Setup(name.clone(), setup.clone()))
        } else {
            self.subject(&key.vm, &act, &changes)
        };
        let added = match &act {
            Act::Apps(App::Install(package)) => Some(package.clone()),
            Act::Apps(App::Shelf { key: choice, .. }) => self
                .programs(&key.vm, crate::nav::Shelf::Add)
                .known()
                .and_then(|data| {
                    data.shelf
                        .as_ref()?
                        .iter()
                        .find(|c| c.key == *choice)?
                        .packages
                        .get(&data.family)
                        .cloned()
                }),
            _ => None,
        };
        let work = &mut self.actions.work[index];
        work.added = added;
        work.key = key.clone();
        work.tracker = None;
        work.question = Some(Question {
            install,
            subject,
            title,
            text,
            confirm,
            data,
            changed,
        });
        work.phase = Phase::Question(Box::new(Request {
            tracker: None,
            act,
            approved: Some(changes.clone()),
            preview: false,
        }));
        self.news.push(News::Plan { key, plan: changes });
    }

    fn remember_processes(&mut self, key: &Key, answer: Result<Vec<String>, Failure>) {
        if let Some(list) = self.actions.processes.get_mut(&key.vm)
            && list.name == key.target()
        {
            list.read = Some(super::Read {
                at: std::time::SystemTime::now(),
                answer,
            });
        }
    }

    fn finish(&mut self, ResultOfAct { key, mut output }: ResultOfAct) {
        let secret = match &mut output {
            Ok(Output::Done(_, secret) | Output::Unconfirmed(_, secret)) => secret.take(),
            _ => None,
        };
        let Some(i) = self.actions.work.iter().position(|w| w.key == key) else {
            return;
        };
        if let Some((name, value)) = secret {
            let container = match &output {
                Ok(Output::Done(done, _)) => done.name.clone().unwrap_or_else(|| key.name.clone()),
                _ => key.name.clone(),
            };
            self.news.push(News::Secret {
                vm: key.vm.clone(),
                container,
                name,
                value,
            });
        }
        let stopped = self.actions.work[i].stop.asked();
        let created = self.actions.pending.iter().any(|p| p.key == key)
            && matches!(output, Ok(Output::Done(..)));
        if stopped && !created && !matches!(output, Ok(Output::Unconfirmed(..))) {
            let queue = self.actions.work.remove(i).key.queue;
            self.actions.pending.retain(|p| p.key != key);
            self.changed(&key.vm, queue);
            return;
        }
        self.actions.work[i].activity = None;
        if let Ok(Output::Found(rows)) = &mut output {
            let mut shelf = std::mem::take(&mut self.actions.work[i].shelf);
            rows.retain(|hit| !shelf.iter().any(|s| s.package.name == hit.package.name));
            shelf.append(rows);
            self.hide_installed(&key.vm, &mut shelf);
            *rows = shelf;
        }
        let follows = self.actions.work[i].follows;
        let queue = key.queue;
        let added = if matches!(output, Ok(Output::Done(..))) {
            self.actions.work[i].added.take()
        } else {
            None
        };
        if matches!(
            output,
            Ok(Output::Done(..)
                | Output::Window(..)
                | Output::Found(..)
                | Output::Address { .. }
                | Output::Terminal(..)
                | Output::Processes(..))
        ) {
            self.actions
                .errors
                .retain(|k, _| k.vm != key.vm || k.serial > key.serial);
        }
        if !matches!(&output, Ok(Output::Waiting(..) | Output::Question { .. })) {
            self.actions.work.remove(i);
        }
        match output {
            Ok(Output::Waiting(request, wait)) => {
                let work = &mut self.actions.work[i];
                work.phase = Phase::Queued(request);
                work.activity = Some((self.now + POLL, wait));
            }
            Ok(Output::Question {
                act,
                changes,
                changed,
            }) => self.ask(i, act, *changes, changed),
            Ok(Output::Unconfirmed(error, _)) => {
                self.failed(key, Failure::podbag(error, self.words))
            }
            Err(error) => {
                self.failed(key, error);
            }
            Ok(Output::Address {
                port,
                ipv6,
                local,
                forward,
                browser,
            }) => {
                if let Some(forward) = forward {
                    self.actions
                        .forwards
                        .insert((key.vm.clone(), port, ipv6), forward);
                }
                let address = if browser {
                    format!("http://127.0.0.1:{local}")
                } else {
                    format!("127.0.0.1:{local}")
                };
                self.news.push(News::Address {
                    key,
                    address,
                    browser,
                });
            }
            Ok(Output::Terminal(command)) => self.news.push(News::Shell {
                container: key.target().into(),
                vm: key.vm,
                command,
            }),
            Ok(Output::Processes(lines)) => {
                self.remember_processes(&key, Ok(lines.clone()));
                self.news.push(News::Processes { key, lines })
            }
            Ok(Output::Found(rows)) => self.news.push(News::Found { key, rows }),
            Ok(Output::Window(window, registered)) => self.watch_window(key, window, registered),
            Ok(Output::Done(result, _)) => {
                let container = result.name.as_ref().unwrap_or(&key.name);
                if follows {
                    self.resume_log(&key.vm, container);
                }
                if let Some(p) = self.actions.pending.iter_mut().find(|p| p.key == key) {
                    p.key.name.clone_from(container);
                    p.created = true;
                }
                self.changed(&key.vm, queue);
                let notice = if let Some(package) = added {
                    self.actions
                        .added
                        .entry(key.vm.clone())
                        .or_default()
                        .push(package);
                    Some("install.done")
                } else {
                    stopped.then_some("inside.created_after_stop")
                };
                self.news.push(News::Done {
                    key,
                    result,
                    notice: notice.map(|label| (label, String::new())),
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_package_check_retires_the_first_and_ignores_its_late_answer() {
        let mut pages = super::super::tests::sample();
        let old = pages.plan("1", App::Install("foot".into())).unwrap();
        let next = pages
            .package_plan("1", App::Install("foot".into()))
            .unwrap();
        assert_ne!(old, next);
        pages.finish(ResultOfAct {
            key: old.clone(),
            output: Err(Lack::Timeout.into()),
        });
        assert!(pages.question(&old).is_none());
        assert!(pages.question(&next).is_some());
        assert!(matches!(&pages.news()[..], [News::Plan { key, .. }] if key == &next));
        assert!(pages.go(&next));
        assert!(!pages.cancel_package_check());
    }

    #[test]
    fn finding_a_job_in_progress_waits_then_reopens_the_question() {
        let mut pages = super::super::tests::sample();
        let act = App::Update(None);
        let key = pages.plan("1", act.clone()).unwrap();
        let news = pages.news();
        let [News::Plan { plan, .. }] = news.as_slice() else {
            panic!()
        };
        let wait =
            Activity::from_problem(Problem::Working(super::super::tests::package_job())).unwrap();
        let request = Box::new(Request {
            tracker: None,
            act: act.into(),
            preview: true,
            approved: Some(plan.clone()),
        });
        pages.finish(ResultOfAct {
            key: key.clone(),
            output: Ok(Output::Waiting(request, wait)),
        });
        let now = pages.now;
        pages.frame(now + Duration::from_secs(1), &[]);
        assert_eq!(pages.activity("1"), Some("apps_working"));
        assert!(pages.news().is_empty());
        assert!(!pages.go(&key));
        pages.frame(now + POLL, &[]);
        assert!(pages.activity("1").is_none());
        let news = pages.news();
        let [
            News::Plan {
                key: next,
                plan: Plan::Apps(_),
            },
        ] = news.as_slice()
        else {
            panic!()
        };
        assert_ne!(next, &key);
        assert!(pages.question(next).unwrap().changed);
        assert!(!pages.go(&key));
    }

    #[test]
    fn a_second_reader_reuses_the_forward_and_quitting_releases_it() {
        let mut pages = super::super::tests::sample();
        let slot = ("1".into(), 5432, false);
        pages.address("1", "db", 5432, false);
        let weak = std::sync::Arc::downgrade(&pages.actions.forwards[&slot]);
        pages.address("1", "db", 5432, false);
        assert!(weak.upgrade().is_some());
        drop(pages);
        assert!(weak.upgrade().is_none());
    }
}

#[cfg(test)]
mod regressions;
