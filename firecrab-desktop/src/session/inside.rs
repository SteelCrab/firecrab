//! The visible guest pages. Work ends in a message, including for a failed read.

mod actions;
mod boot;
mod draft;
mod logs;
mod programs;
mod service;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use crate::guest::{Lack, Place, apps, podbag};
use crate::host::{Vm, VmState};
use crate::nav::{Shelf, Tab};
use crate::words::Words;

use super::{Jobs, Msg, try_job};
pub use actions::{Act, Fault, Key, News, Pending, Plan, Question, Secret};
pub use draft::{Draft, Fields};
pub use logs::Log;
use programs::Activity;
use service::Connection;
pub use service::Guests;

const READERS: usize = 4;
const POLL: Duration = Duration::from_secs(2);
type SendMsg = Arc<dyn Fn(Msg) + Send + Sync>;

pub enum View<'a, T: ?Sized> {
    Reading,
    Known {
        what: &'a T,
        at: SystemTime,
        again: bool,
    },
    Lack(&'a Lack),
    /// A sentence, and the program's lines behind it.
    Failed(&'a str, &'a [String]),
}

impl<'a, T: ?Sized> View<'a, T> {
    pub fn known(&self) -> Option<&'a T> {
        match self {
            Self::Known { what, .. } => Some(what),
            _ => None,
        }
    }

    fn map<U: ?Sized>(self, get: impl FnOnce(&'a T) -> &'a U) -> View<'a, U> {
        match self {
            Self::Known { what, at, again } => View::Known {
                what: get(what),
                at,
                again,
            },
            Self::Lack(lack) => View::Lack(lack),
            Self::Failed(text, details) => View::Failed(text, details),
            Self::Reading => View::Reading,
        }
    }
}

// A sample transaction finishes at once. A real one has a job to follow.
trait Applications {
    fn family(&self) -> apps::Family;
    fn installed(&self, lang: &str) -> Result<Vec<apps::App>, apps::Problem>;
    fn icon(&self, hash: &str) -> Option<Arc<apps::Icon>>;
    fn shelf(&self) -> Result<Vec<apps::Choice>, apps::Problem>;
    fn find(&self, text: &str) -> Result<Vec<apps::Found>, apps::Problem>;
    fn updates(&self, now: u64, force: bool) -> Result<Vec<apps::Package>, apps::Problem>;
    fn plan(&self, act: &apps::Act, start: Instant) -> Result<apps::Plan, apps::Problem>;
    fn apply(&mut self, plan: &apps::Plan, now: u64) -> Result<Option<apps::Job>, apps::Problem>;
    fn status(&self, job: &apps::Job) -> Result<apps::Status, apps::Problem>;
    fn follow(
        &self,
        job: &apps::Job,
        stop: &crate::guest::shell::Stop,
        tracker: &apps::install::Tracker,
    ) -> Result<(), apps::Problem>;
    fn launch(
        &mut self,
        link: &Connection,
        id: &str,
        words: Words,
        registered: bool,
        making: &mut dyn FnMut(),
    ) -> Result<Option<apps::Window>, apps::Problem>;
    fn direct(
        &mut self,
        link: &Connection,
        act: &apps::Act,
        words: Words,
    ) -> Result<Option<apps::Window>, apps::Problem>;
}

pub struct Programs {
    pub family: apps::Family,
    pub rows: Vec<apps::App>,
    pub icons: HashMap<String, Arc<apps::Icon>>,
    pub updates: Option<Vec<apps::Package>>,
    pub shelf: Option<Vec<apps::Choice>>,
}

#[derive(Clone)]
enum Failure {
    Lack(Lack),
    /// A sentence, or `None` for `guest.failed_details`, and the program's lines behind it.
    Failed(Option<String>, Vec<String>),
}

fn lines(text: &str) -> Vec<String> {
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect()
}

impl From<Lack> for Failure {
    fn from(lack: Lack) -> Self {
        match lack {
            Lack::NoAnswer(text) if !text.trim().is_empty() => Self::program(lines(&text)),
            other => Self::Lack(other),
        }
    }
}

impl Failure {
    fn said(text: impl Into<String>) -> Self {
        Self::Failed(Some(text.into()), vec![])
    }

    /// A program's own words: one short line is the sentence, more stay behind one.
    fn program(lines: Vec<String>) -> Self {
        match lines.as_slice() {
            [line] if line.chars().count() <= 200 => Self::said(line.clone()),
            _ => Self::Failed(None, lines),
        }
    }

    fn apps(error: apps::Problem, words: Words) -> Self {
        use apps::Problem;
        match error {
            Problem::Access(lack) => Self::Lack(lack),
            Problem::Protected(name) => Self::said(format!("{} {name}", words.t("apps_protected"))),
            Problem::RepairNeeded => Self::said(words.t("apps.repair_needed")),
            Problem::Off => Lack::Off.into(),
            Problem::Ended(_) | Problem::Root(_) => Self::Failed(
                error.key().map(|key| words.t(key).to_owned()),
                error.details().to_vec(),
            ),
            Problem::Program(lines) if !lines.is_empty() => Self::program(lines),
            other => Self::said(words.t(other.key().unwrap_or("guest.failed"))),
        }
    }

    fn podbag(error: podbag::Error, words: Words) -> Self {
        match error {
            podbag::Error::Lack(lack) => lack.into(),
            error => {
                let text = error.message(|key, fields| words.fill(key, fields));
                match lines(&text) {
                    many if many.len() > 1 => Self::Failed(None, many),
                    _ => Self::said(text),
                }
            }
        }
    }

    fn text(&self, words: Words) -> Option<&str> {
        match self {
            Self::Lack(_) => None,
            Self::Failed(text, _) => {
                Some(text.as_deref().unwrap_or(words.t("guest.failed_details")))
            }
        }
    }

    fn message(&self, words: Words) -> String {
        match self {
            Self::Lack(lack) => lack.message(words),
            failed => failed.text(words).unwrap_or_default().to_owned(),
        }
    }

    fn details(&self) -> &[String] {
        match self {
            Self::Lack(_) => &[],
            Self::Failed(_, lines) => lines,
        }
    }
}

pub(crate) fn progress(w: Words, step: &crate::guest::Step) -> String {
    use crate::guest::Step;
    match step {
        Step::Downloading { part, of: Some(of) } => {
            let mb = |n: u64| n.saturating_add(500_000) / 1_000_000;
            let of = mb(*of).to_string();
            let part = format!("{:>width$}", mb(*part), width = of.len());
            w.fill("guest.downloading_mb", &[("part", &part), ("of", &of)])
        }
        Step::Layer { done, of, .. } => w.fill(
            "guest.downloading_layers",
            &[("done", &done.to_string()), ("of", &of.to_string())],
        ),
        Step::Downloading { .. } => w.t("guest.downloading").into(),
        Step::Account => w.t("term.account").into(),
        Step::Installing => w.t("guest.installing").into(),
        Step::Checking => w.t("guest.checking").into(),
        Step::Removing => w.t("guest.removing").into(),
        Step::Starting => w.t("state.starting").into(),
    }
}

impl Lack {
    pub(crate) fn prepare_label(&self) -> crate::words::Text {
        match self {
            Lack::Podbag { found: Some(_) } => "ai.update",
            Lack::Podbag { found: None } => "guest.install_engine",
            _ => "guest.prepare",
        }
    }
    pub fn message(&self, words: Words) -> String {
        podbag::Error::Lack(self.clone()).message(|key, fields| words.fill(key, fields))
    }
}

struct Read<T> {
    at: SystemTime,
    answer: Result<T, Failure>,
}

fn view<T>(read: Option<&Read<T>>, again: bool, words: Words) -> View<'_, T> {
    match read {
        Some(Read {
            at,
            answer: Ok(what),
        }) => View::Known {
            what,
            at: *at,
            again,
        },
        Some(Read {
            answer: Err(Failure::Lack(lack)),
            ..
        }) => View::Lack(lack),
        Some(Read {
            answer: Err(failed),
            ..
        }) => View::Failed(failed.text(words).unwrap_or_default(), failed.details()),
        None => View::Reading,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Podbag(Tab),
    Apps(Shelf),
}

impl What {
    fn every(self) -> Option<Duration> {
        let seconds = match self {
            Self::Podbag(Tab::Containers) => 3,
            Self::Podbag(Tab::Images) => 10,
            Self::Apps(_) => 30,
            _ => return None,
        };
        Some(Duration::from_secs(seconds))
    }
}

impl From<Tab> for podbag::Page {
    fn from(tab: Tab) -> Self {
        match tab {
            Tab::Containers => Self::Containers,
            Tab::Images => Self::Images,
            Tab::Volumes => Self::Volumes,
            Tab::Networks => Self::Networks,
            Tab::Projects => Self::Projects,
            Tab::Engine => Self::Engine,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look<'a> {
    pub vm: &'a str,
    pub what: What,
}

struct Watch {
    activity: Option<Activity>,
    next: Option<Instant>,
    force: bool,
    wake: bool,
    background: bool,
}

struct Row {
    vm: Vm,
    link: Arc<Connection>,
    installation: Option<boot::Installation>,
    needs_update: bool,
    blocked: Option<Lack>,
    podbag: Option<Read<podbag::Snapshot>>,
    programs: Option<Read<Programs>>,
    reading: Option<(u64, What)>,
    watches: HashMap<What, Watch>,
}

impl Row {
    fn id(&self) -> &str {
        &self.link.vm.id
    }

    fn podbag(&self, tab: Tab, words: Words) -> View<'_, podbag::Snapshot> {
        if let Some(lack) = &self.blocked {
            return View::Lack(lack);
        }
        let again = matches!(self.reading, Some((_, What::Podbag(_))));
        let state = view(self.podbag.as_ref(), again, words);
        if state
            .known()
            .is_some_and(|s| s.missing.contains(&tab.into()))
        {
            return View::Failed(words.t("guest.podbag_incomplete"), &[]);
        }
        state
    }

    fn programs(&self, shelf: Shelf, words: Words) -> View<'_, Programs> {
        if let Some(lack) = &self.blocked {
            return View::Lack(lack);
        }
        let again = matches!(self.reading, Some((_, What::Apps(_))));
        let state = view(self.programs.as_ref(), again, words);
        if state.known().is_some_and(|p| {
            (shelf == Shelf::Updates && p.updates.is_none())
                || (shelf == Shelf::Add && p.shelf.is_none())
        }) {
            return View::Reading;
        }
        state
    }
}

enum Answer {
    Podbag(podbag::Snapshot),
    Programs(Programs),
    Waiting(Activity),
}

struct Report {
    id: u64,
    target: What,
    answer: Result<Answer, Failure>,
}

enum Message {
    Read(Box<Report>),
    Action(Box<actions::ResultOfAct>),
    Step(Key, crate::guest::Step),
    Log(u64, crate::guest::shell::End),
    Lines(u64),
    WindowStarted(
        Key,
        Option<(&'static str, String)>,
        Arc<std::sync::atomic::AtomicUsize>,
    ),
    WindowEnded(Key, Option<apps::Problem>),
    Ssh(u64, bool),
}

pub struct Reply(Message);

fn send(tx: &SendMsg, message: Message) {
    tx(Msg::Inside(Box::new(Reply(message))));
}

pub struct Pages {
    guests: Arc<Guests>,
    words: Words,
    send: Option<SendMsg>,
    rows: Vec<Row>,
    waiting: VecDeque<(String, What)>,
    now: Instant,
    active: HashSet<u64>,
    serial: u64,
    actions: actions::Actions,
    logs: VecDeque<Log>,
    requested_logs: Vec<(String, String)>,
    news: Vec<News>,
}

impl Pages {
    pub(super) fn new(guests: Arc<Guests>, jobs: &Jobs, words: Words) -> Self {
        Self {
            guests,
            words,
            send: match jobs {
                Jobs::Threads { send, .. } => Some(send.clone()),
                Jobs::Inline => None,
            },
            rows: vec![],
            now: Instant::now(),
            waiting: VecDeque::new(),
            active: HashSet::new(),
            serial: 0,
            actions: actions::Actions::default(),
            logs: VecDeque::new(),
            requested_logs: vec![],
            news: vec![],
        }
    }

    fn number(&mut self) -> u64 {
        self.serial += 1;
        self.serial
    }

    fn row(&self, id: &str) -> Option<&Row> {
        self.rows.iter().find(|r| r.id() == id)
    }

    pub(super) fn set_words(&mut self, words: Words) {
        self.words = words;
        for row in &mut self.rows {
            row.watches.clear();
        }
        self.waiting.clear();
    }

    pub(super) fn sync(&mut self, vms: &[Vm]) {
        let mut old: HashMap<_, _> = self
            .rows
            .drain(..)
            .map(|r| (r.id().to_owned(), r))
            .collect();
        for vm in vms {
            let place = Place::from(vm);
            let mut blocked = match vm.state {
                VmState::Running => None,
                VmState::Starting | VmState::Resuming => Some(Lack::Starting),
                _ => Some(Lack::Off),
            };
            if self.guests.elsewhere() {
                blocked = Some(Lack::Elsewhere);
            }
            if old.get(&vm.id).is_some_and(|r| {
                r.link.current()
                    && (r.link.vm == place && r.blocked == blocked || r.link.vm.on && place.on)
            }) && let Some(mut row) = old.remove(&vm.id)
            {
                if row.link.vm != place {
                    row.link = self.guests.connect(place, false);
                    row.reading = None;
                    for watch in row.watches.values_mut() {
                        watch.next = Some(self.now);
                    }
                }
                row.blocked = blocked;
                row.vm.clone_from(vm);
                self.rows.push(row);
                continue;
            }
            let previous = old.remove(&vm.id);
            let boot = place.on && previous.as_ref().is_some_and(|r| !r.link.vm.on);
            if previous.is_some() {
                self.actions.disconnect(&vm.id);
            }
            self.rows.push(Row {
                vm: vm.clone(),
                link: self.guests.connect(place, boot),
                installation: None,
                needs_update: false,
                blocked,
                podbag: None,
                programs: None,
                reading: None,
                watches: HashMap::new(),
            });
        }
        for id in old.keys() {
            self.waiting.retain(|(vm, _)| vm != id);
            self.actions.forget(id);
            self.news.retain(|item| item.vm() != id);
            self.logs.retain(|l| l.vm != *id);
            self.requested_logs.retain(|(vm, _)| vm != id);
        }
        self.check_installations();
        self.tick(self.now);
    }

    pub fn all(&self, tab: Tab) -> Vec<(&Vm, View<'_, podbag::Snapshot>)> {
        self.rows
            .iter()
            .map(|r| (&r.vm, r.podbag(tab, self.words)))
            .collect()
    }

    pub fn all_apps(&self, shelf: Shelf) -> Vec<(&Vm, View<'_, Vec<apps::App>>)> {
        self.rows
            .iter()
            .map(|r| (&r.vm, r.programs(shelf, self.words).map(|p| &p.rows)))
            .collect()
    }

    pub fn snapshot(&self, vm: &str, tab: Tab) -> View<'_, podbag::Snapshot> {
        self.row(vm)
            .map_or(View::Lack(&Lack::Off), |r| r.podbag(tab, self.words))
    }

    pub fn needs_update(&self, vm: &str) -> bool {
        self.row(vm).is_some_and(|row| row.needs_update)
    }

    pub fn containers(&self, vm: &str) -> View<'_, [podbag::Container]> {
        self.snapshot(vm, Tab::Containers)
            .map(|s| s.containers.as_slice())
    }

    pub fn images(&self, vm: &str) -> View<'_, [podbag::Image]> {
        self.snapshot(vm, Tab::Images).map(|s| s.images.as_slice())
    }

    pub fn volumes(&self, vm: &str) -> View<'_, [podbag::Volume]> {
        self.snapshot(vm, Tab::Volumes)
            .map(|s| s.volumes.as_slice())
    }

    pub fn networks(&self, vm: &str) -> View<'_, [podbag::Network]> {
        self.snapshot(vm, Tab::Networks)
            .map(|s| s.networks.as_slice())
    }

    pub fn projects(&self, vm: &str) -> View<'_, [podbag::Project]> {
        self.snapshot(vm, Tab::Projects)
            .map(|s| s.projects.as_slice())
    }

    pub fn engine(&self, vm: &str) -> View<'_, podbag::Engine> {
        self.snapshot(vm, Tab::Engine).map(|s| &s.engine)
    }

    pub fn programs(&self, vm: &str, shelf: Shelf) -> View<'_, Programs> {
        self.row(vm)
            .map_or(View::Lack(&Lack::Off), |r| r.programs(shelf, self.words))
    }

    pub fn apps(&self, vm: &str) -> View<'_, [apps::App]> {
        self.programs(vm, Shelf::Installed)
            .map(|p| p.rows.as_slice())
    }

    pub fn shelf(&self, vm: &str) -> View<'_, [apps::Choice]> {
        self.programs(vm, Shelf::Add)
            .map(|p| p.shelf.as_deref().unwrap_or_default())
    }

    pub fn updates(&self, vm: &str) -> View<'_, [apps::Package]> {
        self.programs(vm, Shelf::Updates)
            .map(|p| p.updates.as_deref().unwrap_or_default())
    }

    pub fn news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }

    /// Pass only the sandboxes and pages visible in this frame.
    pub fn frame(&mut self, now: Instant, looks: &[Look<'_>]) {
        self.actions.page(looks);
        self.read_frame(now, looks, false);
    }

    #[cfg(feature = "window")]
    pub(crate) fn observe(&mut self, now: Instant, looks: &[Look<'_>]) {
        self.actions.page(looks);
        self.read_frame(now, looks, true);
    }

    pub fn pause(&mut self, now: Instant) {
        self.read_frame(now, &[], true);
    }

    fn read_frame(&mut self, now: Instant, looks: &[Look<'_>], background: bool) {
        self.now = now;
        self.actions.visible(looks);
        for row in &mut self.rows {
            let vm = row.vm.id.as_str();
            row.watches
                .retain(|&what, _| looks.contains(&Look { vm, what }));
            for look in looks.iter().filter(|look| look.vm == vm) {
                let watch = row.watches.entry(look.what).or_insert(Watch {
                    activity: None,
                    next: Some(now),
                    force: false,
                    wake: false,
                    background: true,
                });
                if watch.background && !background && matches!(look.what, What::Podbag(_)) {
                    watch.force = true;
                    watch.wake = !row.podbag.as_ref().is_some_and(|r| r.answer.is_ok());
                    watch.next = Some(now);
                }
                watch.background = background;
            }
        }
        self.waiting
            .retain(|(vm, what)| looks.contains(&Look { vm, what: *what }));
        let visible = |vm: &str| {
            looks.contains(&Look {
                vm,
                what: What::Podbag(Tab::Containers),
            })
        };
        self.logs.retain(|log| visible(&log.vm));
        self.requested_logs.retain(|(vm, _)| visible(vm));
        self.tick(now);
        self.start();
    }

    pub fn refresh(&mut self, vm: &str) {
        if let Some(row) = self.rows.iter_mut().find(|r| r.id() == vm) {
            for watch in row.watches.values_mut() {
                watch.next = Some(self.now);
                watch.force = true;
                watch.wake = true;
            }
        }
        self.tick(self.now);
    }

    fn tick(&mut self, now: Instant) {
        for row in &mut self.rows {
            if row.blocked.is_some() {
                continue;
            }
            for (&what, watch) in &mut row.watches {
                if watch.next.is_some_and(|when| now >= when) {
                    let entry = (row.vm.id.clone(), what);
                    if !self.waiting.contains(&entry) {
                        self.waiting.push_back(entry);
                    }
                    watch.next = None;
                }
            }
        }
        self.pump();
    }

    fn pump(&mut self) {
        while self.active.len() < READERS {
            let Some(pos) = self.waiting.iter().position(|(id, what)| {
                self.row(id).is_some_and(|r| r.reading.is_none())
                    && (!matches!(what, What::Apps(_)) || !self.actions.writing_apps(id))
            }) else {
                break;
            };
            let Some((vm, target)) = self.waiting.remove(pos) else {
                break;
            };
            let id = self.number();
            let Some(row) = self.rows.iter_mut().find(|r| r.id() == vm) else {
                continue;
            };
            if row.blocked.is_some() || row.reading.is_some() {
                continue;
            }
            row.reading = Some((id, target));
            self.active.insert(id);
            let link = row.link.clone();
            let words = self.words;
            let watch = row.watches.get_mut(&target);
            let activity = watch.as_ref().and_then(|w| w.activity.clone());
            let (force, wake) = watch
                .map(|w| (std::mem::take(&mut w.force), std::mem::take(&mut w.wake)))
                .unwrap_or_default();
            let wake = wake
                && row
                    .podbag
                    .as_ref()
                    .and_then(|r| r.answer.as_ref().ok())
                    .is_none_or(|s| s.asleep);
            let read = move || {
                let answer = try_job(|| match target {
                    What::Podbag(tab) => {
                        let page = match tab {
                            Tab::Volumes if force => podbag::Page::Measure,
                            _ => tab.into(),
                        };
                        let reader = link.reader()?;
                        if wake {
                            reader.open(&link.vm, page)
                        } else {
                            reader.read(&link.vm, page)
                        }
                        .map(Answer::Podbag)
                        .map_err(Failure::from)
                    }
                    What::Apps(shelf) => {
                        let problem = |e| Failure::apps(e, words);
                        if let Some(wait) = activity
                            && wait.running(&link, words).map_err(problem)?
                        {
                            return Ok(Answer::Waiting(wait));
                        }
                        match link.installed(words, shelf, force) {
                            Ok(data) => Ok(Answer::Programs(data)),
                            Err(error) => Activity::from_problem(error)
                                .map(Answer::Waiting)
                                .map_err(problem),
                        }
                    }
                })
                .map_err(Failure::said)
                .and_then(|a| a);
                Report { id, target, answer }
            };
            if let Some(tx) = self.send.clone() {
                std::thread::spawn(move || send(&tx, Message::Read(Box::new(read()))));
            } else {
                self.read(read());
            }
        }
    }

    fn read(&mut self, report: Report) {
        self.active.remove(&report.id);
        let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.reading == Some((report.id, report.target)))
        else {
            return;
        };
        row.reading = None;
        let at = SystemTime::now();
        let mut every = report.target.every();
        if let Err(Failure::Lack(Lack::Starting | Lack::Busy)) = &report.answer {
            every = Some(Duration::from_secs(1));
        }
        if let Some(watch) = row.watches.get_mut(&report.target) {
            watch.next = every.map(|d| self.now + d);
            watch.activity = None;
        }
        match report.answer {
            Ok(Answer::Waiting(activity)) => {
                if let Some(watch) = row.watches.get_mut(&report.target) {
                    watch.next = Some(self.now + POLL);
                    watch.activity = Some(activity);
                }
            }
            Ok(Answer::Podbag(snapshot)) => {
                if report.target == What::Podbag(Tab::Containers) {
                    row.needs_update = false;
                }
                self.actions.seen(row.id(), &snapshot);
                row.podbag = Some(Read {
                    at: snapshot.observed.unwrap_or(at),
                    answer: Ok(snapshot),
                });
            }
            Ok(Answer::Programs(mut programs)) => {
                if let Some(Read {
                    answer: Ok(last), ..
                }) = &mut row.programs
                {
                    if programs.updates.is_none() {
                        programs.updates = last.updates.take();
                    }
                    if programs.shelf.is_none() {
                        programs.shelf = last.shelf.take();
                    }
                }
                row.programs = Some(Read {
                    at,
                    answer: Ok(programs),
                });
            }
            Err(Failure::Lack(Lack::Asleep))
                if matches!(report.target, What::Podbag(_))
                    && let Some(Read {
                        answer: Ok(rows), ..
                    }) = &mut row.podbag =>
            {
                rows.asleep = true;
            }
            Err(Failure::Lack(Lack::Starting | Lack::Busy))
                if match report.target {
                    What::Podbag(_) => row.podbag.as_ref().is_some_and(|r| r.answer.is_ok()),
                    What::Apps(_) => row.programs.as_ref().is_some_and(|r| r.answer.is_ok()),
                } => {}
            Err(error) => match report.target {
                What::Podbag(_) => {
                    if matches!(error, Failure::Lack(Lack::Kernel(_))) {
                        row.needs_update = true;
                    }
                    row.podbag = Some(Read {
                        at,
                        answer: Err(error),
                    })
                }
                What::Apps(_) => {
                    row.programs = Some(Read {
                        at,
                        answer: Err(error),
                    })
                }
            },
        }
    }

    pub(super) fn apply(&mut self, Reply(message): Reply) {
        match message {
            Message::Read(report) => {
                self.read(*report);
                self.tick(self.now);
            }
            Message::Action(done) => self.finished(*done),
            Message::Step(key, step) => self.actions.progress(&key, step),
            Message::Log(id, end) => self.end_log(id, end),
            Message::Lines(id) => self.lines(id),
            Message::WindowStarted(key, notice, count) => self.window_started(key, notice, count),
            Message::WindowEnded(key, problem) => self.window_ended(key, problem),
            Message::Ssh(serial, ready) => self.checked_ssh(serial, ready),
        }
    }
}
