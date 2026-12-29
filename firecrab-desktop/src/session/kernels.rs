//! The command owns the download and each restart. A view can go away mid-job.
use super::{Jobs, Msg, News, Session, Vm, VmState, imports, try_job};
use crate::commands::Stop;
use crate::download::{Rate, Reading};
use crate::host::kernel_numbers;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

mod view;
pub use view::{Card, Foot, Page, Row};
#[cfg(test)]
mod tests;

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct List {
    pub kernels: Vec<Release>,
    #[serde(default)]
    pub distribution: Vec<User>,
    pub auto_update: Option<bool>,
    #[serde(skip)]
    pub old_command: bool,
}

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Release {
    pub version: String,
    pub installed: bool,
    pub newest: bool,
    pub catalog_online: Option<bool>,
    pub in_use: bool,
    pub size_bytes: Option<u64>,
    pub sandboxes: Vec<User>,
}

impl Release {
    fn removable(&self) -> bool {
        self.installed && !self.in_use && self.sandboxes.is_empty()
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct User {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub next: bool,
}

impl List {
    fn target(&self) -> Option<&Release> {
        self.auto_update?;
        self.kernels
            .iter()
            .find(|r| r.newest && (r.installed || r.catalog_online != Some(false)))
    }

    fn catalog_online(&self) -> Option<bool> {
        self.kernels.iter().find_map(|row| row.catalog_online)
    }
}

#[derive(Clone)]
pub enum Change {
    Update {
        ids: Vec<String>,
        version: String,
        restart: bool,
    },
    Auto(bool),
    Remove(Vec<String>),
}

#[derive(Clone, Deserialize)]
#[serde(
    tag = "step",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum Event {
    Download {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Restart {
        id: Option<String>,
        sandbox: String,
    },
    Check {
        id: Option<String>,
        sandbox: String,
    },
    Done {
        id: Option<String>,
        sandbox: Option<String>,
        kernel: Option<String>,
        #[serde(default)]
        next: bool,
        changed: Option<bool>,
    },
    Back {
        id: Option<String>,
        at_ms: Option<u64>,
        sandbox: String,
        kernel: String,
        refused: String,
    },
    Failed {
        id: Option<String>,
        sandbox: Option<String>,
    },
}

impl Event {
    pub(crate) fn downloading(&self) -> bool {
        matches!(self, Self::Download { downloaded_bytes, total_bytes }
            if total_bytes.is_none_or(|n| n == 0 || *downloaded_bytes < n))
    }
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Offer { id: String },
    Repair { id: String },
    Group { version: Option<String> },
    Auto { on: bool },
    Remove { version: Option<String> },
    Accept { token: u64, restart: bool },
    Cancel { token: u64 },
    Dismiss { id: String },
    Read,
    Leave,
}

#[derive(Clone, PartialEq)]
enum Scope {
    One(String),
    Repair(String),
    Group(Option<String>),
    Remove(Option<String>),
    Auto(bool),
}

#[derive(Clone, PartialEq)]
struct Target {
    id: String,
    name: String,
    running: bool,
    prior_refusal: Option<u64>,
}

struct Back {
    id: String,
    from: String,
    to: String,
    at_ms: Option<u64>,
    prior_refusal: Option<u64>,
    closed: bool,
}

#[derive(Clone, PartialEq)]
struct Plan {
    scope: Scope,
    version: String,
    targets: Vec<Target>,
    files: Vec<String>,
}

impl Plan {
    fn target(&self, id: Option<&str>, name: &str) -> Option<&Target> {
        if let Some(id) = id {
            return self.targets.iter().find(|t| t.id == id);
        }
        // Older commands reported the argument itself on a failed selection.
        self.targets
            .iter()
            .find(|t| t.id == name)
            .or_else(|| self.targets.iter().find(|t| t.name == name))
    }

    fn changes(&self, restart: bool, edits: &[String]) -> Vec<Change> {
        match self.scope {
            Scope::Auto(on) => vec![Change::Auto(on)],
            Scope::Remove(_) => vec![Change::Remove(self.files.clone())],
            _ => {
                // An off sandbox may turn on while the download runs. It was never
                // part of the restart question, so it never gets --restart.
                // A sandbox with a saved edit restarts after this, with the edit.
                [true, false]
                    .into_iter()
                    .filter_map(|now| {
                        let ids: Vec<_> = self
                            .targets
                            .iter()
                            .filter(|v| (v.running && restart && !edits.contains(&v.id)) == now)
                            .map(|v| v.id.clone())
                            .collect();
                        (!ids.is_empty()).then(|| Change::Update {
                            ids,
                            version: self.version.clone(),
                            restart: now,
                        })
                    })
                    .collect()
            }
        }
    }
}

struct Job {
    plan: Plan,
    /// The sandboxes that restart with their saved edit when the kernel is marked.
    edits: Vec<String>,
    stop: Stop,
    cancel_requested: bool,
    event: Option<Event>,
    since: Instant,
    rate: Rate,
    reading: Reading,
}

impl Job {
    fn cancellable(&self) -> bool {
        !self.stop.asked() && self.event.as_ref().is_some_and(Event::downloading)
    }
}

#[derive(Default)]
pub struct State {
    list: List,
    page: String,
    opened: bool,
    read_at: Option<Instant>,
    reading: bool,
    unavailable: bool,
    token: u64,
    question: Option<Plan>,
    job: Option<Job>,
    updated: HashMap<String, String>,
    dismissed: BTreeMap<String, u64>,
    back: Vec<Back>,
    failure: Option<(Vec<String>, String)>,
}

impl State {
    pub fn working(&self) -> bool {
        self.job.is_some()
    }
    pub(crate) fn repair(&self) -> Option<&str> {
        let plan = self
            .question
            .as_ref()
            .or_else(|| self.job.as_ref().map(|j| &j.plan))?;
        match &plan.scope {
            Scope::Repair(id) => Some(id),
            _ => None,
        }
    }
    pub(super) fn busy(&self, id: &str) -> bool {
        self.job
            .as_ref()
            .is_some_and(|j| j.plan.targets.iter().any(|t| t.id == id))
    }
    pub(super) fn restarting(&self, vm: &Vm) -> bool {
        self.job.as_ref().is_some_and(|job| {
            matches!(&job.event, Some(Event::Restart {id, sandbox} | Event::Check {id, sandbox})
                if job.plan.target(id.as_deref(), sandbox).is_some_and(|t| t.id == vm.id))
        })
    }
    pub(crate) fn visit(&mut self, page: &str) {
        if self.page != page {
            self.leave();
            self.page = page.into();
        }
    }
    pub(crate) fn leave(&mut self) {
        self.updated.clear();
        self.back.retain(|b| b.closed);
        self.question = None;
    }
}

pub enum Reply {
    List(u64, Result<List, String>),
    Step(Event, Stop),
    End(Vec<Event>, bool),
}

impl From<Reply> for Msg {
    fn from(reply: Reply) -> Self {
        Msg::Kernels(Box::new(reply))
    }
}

impl Session {
    /// A list of another host also lacks a sandbox, so only its deletion forgets this.
    pub(super) fn forget_kernel_notice(&mut self, id: &str) {
        if self.kernels.dismissed.remove(id).is_some()
            && let Some(store) = &mut self.settings
        {
            store.remember_kernel_notice(id, None);
        }
    }

    pub fn open_kernels(&mut self) {
        self.kernels.opened = true;
        self.sync_kernels(true);
    }

    pub(super) fn sync_kernel_notices(&mut self, vms: &[Vm]) {
        let k = &mut self.kernels;
        if let Some(store) = &mut self.settings {
            store.refresh();
            if store.dismissed_kernels() != &k.dismissed {
                k.dismissed.clone_from(store.dismissed_kernels());
            }
        }
        k.back.retain_mut(|back| {
            let Some(vm) = vms.iter().find(|v| v.id == back.id) else {
                return false;
            };
            if vm.kernel_next.is_some() || vm.kernel_version.as_ref() != Some(&back.to) {
                return false;
            }
            // Older commands omit the time. Wait for the new refusal, even
            // when the previous start refused the very same version.
            let Some(record) = vm
                .kernel_refused
                .as_ref()
                .filter(|r| Some(r.at_ms) != back.prior_refusal)
            else {
                return true;
            };
            if record.version != back.from || back.at_ms.is_some_and(|at| at != record.at_ms) {
                return false;
            }
            back.at_ms = Some(record.at_ms);
            if k.dismissed.get(&vm.id) == Some(&record.at_ms) {
                return false;
            }
            if back.closed {
                k.dismissed.insert(vm.id.clone(), record.at_ms);
                if let Some(store) = &mut self.settings {
                    store.remember_kernel_notice(&vm.id, Some(record.at_ms));
                }
                return false;
            }
            vm.state == VmState::Running
        });
    }

    pub(super) fn sync_kernels(&mut self, force: bool) {
        let k = &self.kernels;
        if k.working()
            || k.reading
            || (!force
                && (k
                    .read_at
                    .is_some_and(|at| at.elapsed() < Duration::from_secs(30))
                    || !k.opened
                        && !self.snapshot().is_some_and(|s| {
                            s.vms.iter().any(|vm| vm.kernel_updatable == Some(true))
                        })))
        {
            return;
        }
        let token = k.token;
        self.kernels.reading = true;
        let _ =
            self.job(move |host| Reply::List(token, try_job(|| host.kernels()).flatten()).into());
    }

    fn update_for(&self, vm: &Vm) -> Option<&str> {
        if vm.kernel_updatable != Some(true)
            || self.kernels.unavailable
            || vm.stack_managed()
            || vm.state.moving()
            || vm.state == VmState::Unknown
            || self.is_busy(&vm.id)
            || self.opening(&vm.id)
        {
            return None;
        }
        let target = self.kernels.list.target()?.version.as_str();
        let current = kernel_numbers(vm.kernel_version.as_deref()?)?;
        (kernel_numbers(target)? > current && vm.kernel_next.as_deref() != Some(target))
            .then_some(target)
    }

    fn kernel_plan(&self, scope: Scope) -> Option<Plan> {
        let k = &self.kernels;
        let auto = k.list.auto_update?;
        if k.working() || k.unavailable {
            return None;
        }
        let mut plan = Plan {
            scope,
            version: String::new(),
            targets: vec![],
            files: vec![],
        };
        match &plan.scope {
            Scope::Auto(on) => {
                if auto == *on {
                    return None;
                }
            }
            Scope::Remove(version) => {
                plan.files = k
                    .list
                    .kernels
                    .iter()
                    .filter(|r| r.removable() && version.as_ref().is_none_or(|v| *v == r.version))
                    .map(|r| r.version.clone())
                    .collect();
                if plan.files.is_empty() {
                    return None;
                }
            }
            scope => {
                plan.version.clone_from(&k.list.target()?.version);
                for vm in &self.snapshot()?.vms {
                    let selected = match scope {
                        Scope::One(id) => *id == vm.id,
                        Scope::Repair(id) => *id == vm.id && self.container_update(id),
                        Scope::Group(version) => version.is_none() || *version == vm.kernel_version,
                        _ => false,
                    };
                    if selected && self.update_for(vm).is_some() {
                        plan.targets.push(Target {
                            id: vm.id.clone(),
                            name: vm.name.clone(),
                            running: vm.state == VmState::Running,
                            prior_refusal: vm.kernel_refused.as_ref().map(|r| r.at_ms),
                        });
                    }
                }
                if plan.targets.is_empty() {
                    return None;
                }
            }
        }
        Some(plan)
    }

    pub fn kernel_action(&mut self, action: Action) -> Vec<News> {
        let scope = match action {
            Action::Read => {
                self.open_kernels();
                return vec![];
            }
            Action::Leave => {
                self.kernels.leave();
                return vec![];
            }
            Action::Dismiss { id } => {
                if id.is_empty() {
                    self.kernels.failure = None;
                    return vec![];
                }
                let at = if let Some(back) = self.kernels.back.iter_mut().find(|b| b.id == id) {
                    back.closed = true;
                    back.at_ms
                } else {
                    self.vm(&id)
                        .and_then(|v| v.kernel_refused.as_ref())
                        .map(|r| r.at_ms)
                };
                if let Some(at) = at {
                    self.kernels.dismissed.insert(id.clone(), at);
                    if let Some(store) = &mut self.settings {
                        store.remember_kernel_notice(&id, Some(at));
                    }
                }
                return vec![];
            }
            Action::Cancel { token } => {
                if token == self.kernels.token {
                    self.kernels.question = None;
                    if let Some(job) = &mut self.kernels.job
                        && job.cancellable()
                    {
                        job.cancel_requested = true;
                        job.stop.ask();
                    }
                }
                return vec![];
            }
            Action::Accept { token, restart } => {
                if token != self.kernels.token {
                    return vec![];
                }
                let Some(plan) = self.kernels.question.take() else {
                    return vec![];
                };
                if self.kernel_plan(plan.scope.clone()).as_ref() != Some(&plan) {
                    return vec![News::Said(self.words.t("web.changed").into(), true)];
                }
                return self.start_kernel(plan, restart);
            }
            Action::Offer { id } => Scope::One(id),
            Action::Repair { id } => Scope::Repair(id),
            Action::Group { version } => Scope::Group(version),
            Action::Remove { version } => Scope::Remove(version),
            Action::Auto { on } => Scope::Auto(on),
        };
        let Some(plan) = self.kernel_plan(scope) else {
            return vec![];
        };
        self.kernels.token += 1;
        self.kernels.question = None;
        self.kernels.failure = None;
        if !plan.files.is_empty() || plan.targets.iter().any(|v| v.running) {
            self.kernels.question = Some(plan);
            vec![]
        } else {
            self.start_kernel(plan, false)
        }
    }

    fn start_kernel(&mut self, plan: Plan, restart: bool) -> Vec<News> {
        // A read may have started while the confirmation was open.
        self.kernels.token += 1;
        let edits: Vec<_> = plan
            .targets
            .iter()
            .filter(|t| restart && t.running && self.pending_edit(&t.id))
            .map(|t| t.id.clone())
            .collect();
        let changes = plan.changes(restart, &edits);
        for target in &plan.targets {
            self.kernels.back.retain(|b| b.id != target.id);
        }
        self.kernels.job = Some(Job {
            plan,
            edits,
            stop: Stop::default(),
            cancel_requested: false,
            event: None,
            since: Instant::now(),
            rate: Rate::default(),
            reading: Reading::default(),
        });
        let progress = match &self.jobs {
            Jobs::Threads { send, .. } => Some(send.clone()),
            Jobs::Inline => None,
        };
        self.job(move |host| {
            let mut events = Vec::new();
            let ok = try_job(|| {
                let mut ok = true;
                for change in changes {
                    // A late interrupt belongs only to the download that
                    // offered Cancel, never to the marking-only command.
                    let stop = Stop::default();
                    let mut started = false;
                    let result = host.change_kernel(&change, &stop, &mut |event| {
                        if let Some(send) = &progress {
                            send(Reply::Step(event.clone(), stop.clone()).into());
                        }
                        started |= !matches!(
                            event,
                            Event::Download { .. } | Event::Failed { sandbox: None, .. }
                        );
                        if matches!(
                            event,
                            Event::Done { .. } | Event::Back { .. } | Event::Failed { .. }
                        ) {
                            events.push(event);
                        }
                    });
                    if result.is_err() {
                        if stop.asked() && !started {
                            break;
                        }
                        ok = false;
                        if matches!(events.last(), Some(Event::Failed { sandbox: None, .. })) {
                            break;
                        }
                    }
                }
                ok
            })
            .unwrap_or(false);
            Reply::End(events, ok).into()
        })
    }

    pub(super) fn kernel_reply(&mut self, reply: Reply) -> Vec<News> {
        let k = &mut self.kernels;
        match reply {
            Reply::List(token, result) => {
                k.reading = false;
                if k.token != token {
                    self.sync_kernels(true);
                    return vec![];
                }
                k.read_at = Some(Instant::now());
                k.unavailable = result.is_err();
                if let Ok(list) = result {
                    k.list = list;
                }
            }
            Reply::Step(event, stop) => {
                let Some(job) = &mut k.job else { return vec![] };
                if let Event::Download {
                    downloaded_bytes,
                    total_bytes,
                } = event
                {
                    job.reading =
                        job.rate
                            .sample(job.since.elapsed(), downloaded_bytes, total_bytes);
                }
                job.stop = stop;
                job.event = Some(event);
            }
            Reply::End(events, ok) => {
                let Some(job) = k.job.take() else {
                    return vec![];
                };
                let mut completed = Vec::new();
                let mut restart = Vec::new();
                let mut failed = Vec::new();
                let mut rolled_back = false;
                for event in events {
                    if let Event::Done {
                        id,
                        sandbox: Some(name),
                        next: true,
                        ..
                    } = &event
                        && !job.cancel_requested
                        && let Some(t) = job.plan.target(id.as_deref(), name)
                        && job.edits.contains(&t.id)
                    {
                        restart.push(t.id.clone());
                    }
                    match event {
                        Event::Done {
                            id,
                            sandbox: Some(name),
                            kernel: Some(version),
                            next,
                            changed,
                        } if changed != Some(false) => {
                            let Some(t) = job.plan.target(id.as_deref(), &name) else {
                                continue;
                            };
                            if job.cancel_requested {
                                let result = if next {
                                    self.words.fill("kernels.next", &[("version", &version)])
                                } else {
                                    format!("{} · {version}", self.words.t("kernels.updated"))
                                };
                                completed.push(format!("{} · {result}", t.name));
                            }
                            if !next {
                                k.updated.insert(t.id.clone(), version);
                                self.inside.refresh(&t.id);
                            }
                        }
                        Event::Back {
                            id,
                            at_ms,
                            sandbox,
                            kernel,
                            refused,
                        } => {
                            if let Some(t) = job.plan.target(id.as_deref(), &sandbox) {
                                k.back.push(Back {
                                    id: t.id.clone(),
                                    from: refused,
                                    to: kernel,
                                    at_ms,
                                    prior_refusal: t.prior_refusal,
                                    closed: false,
                                });
                                rolled_back = true;
                            }
                        }
                        Event::Failed {
                            id,
                            sandbox: Some(name),
                        } => {
                            if let Some(t) = job.plan.target(id.as_deref(), &name) {
                                failed.push(t);
                            }
                        }
                        _ => {}
                    }
                }
                if !failed.is_empty() || (!ok && !rolled_back) {
                    let names = failed
                        .iter()
                        .map(|t| t.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ");
                    let affected = if failed.is_empty() {
                        job.plan.targets.into_iter().map(|t| t.id).collect()
                    } else {
                        failed.into_iter().map(|t| t.id.clone()).collect()
                    };
                    k.failure = Some((affected, names));
                }
                self.sync_kernels(true);
                let mut news = self.refresh();
                if !completed.is_empty() {
                    news.push(News::Said(completed.join(", "), false));
                }
                for id in restart {
                    news.extend(self.restart_edit(&id));
                }
                return news;
            }
        }
        vec![]
    }
}
