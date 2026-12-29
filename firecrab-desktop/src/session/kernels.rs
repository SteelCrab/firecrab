//! The command owns the download and each restart. A view can go away mid-job.
use super::{Jobs, Msg, News, Session, Vm, VmState, imports, try_job};
use crate::commands::Stop;
use crate::download::{Rate, Reading};
use crate::host::kernel_numbers;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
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
        sandbox: String,
    },
    Check {
        sandbox: String,
    },
    Done {
        sandbox: Option<String>,
        kernel: Option<String>,
        #[serde(default)]
        next: bool,
        changed: Option<bool>,
    },
    Back {
        sandbox: String,
        kernel: String,
        refused: String,
    },
    Failed {
        sandbox: Option<String>,
    },
}

#[derive(Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Action {
    Offer { id: String },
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
    Group(Option<String>),
    Remove(Option<String>),
    Auto(bool),
}

#[derive(Clone, PartialEq)]
struct Target {
    id: String,
    name: String,
    running: bool,
}

#[derive(Clone, PartialEq)]
struct Plan {
    scope: Scope,
    version: String,
    targets: Vec<Target>,
    files: Vec<String>,
}

impl Plan {
    fn changes(&self, restart: bool) -> Vec<Change> {
        match self.scope {
            Scope::Auto(on) => vec![Change::Auto(on)],
            Scope::Remove(_) => vec![Change::Remove(self.files.clone())],
            _ => {
                // An off sandbox may turn on while the download runs. It was never
                // part of the restart question, so it never gets --restart.
                [true, false]
                    .into_iter()
                    .filter_map(|now| {
                        let ids: Vec<_> = self
                            .targets
                            .iter()
                            .filter(|v| (v.running && restart) == now)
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
    stop: Stop,
    event: Option<Event>,
    since: Instant,
    rate: Rate,
    reading: Reading,
}

impl Job {
    fn cancellable(&self) -> bool {
        !self.stop.asked()
            && matches!(self.event, Some(Event::Download { downloaded_bytes, total_bytes })
            if total_bytes.is_none_or(|n| n == 0 || downloaded_bytes < n))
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
    dismissed: HashMap<String, u64>,
    back: Vec<(String, String, String)>,
    failure: Option<(Vec<String>, String)>,
}

impl State {
    pub fn working(&self) -> bool {
        self.job.is_some()
    }
    pub(super) fn busy(&self, id: &str) -> bool {
        self.job
            .as_ref()
            .is_some_and(|j| j.plan.targets.iter().any(|t| t.id == id))
    }
    pub(super) fn restarting(&self, vm: &Vm) -> bool {
        matches!(self.job.as_ref().and_then(|j| j.event.as_ref()),
            Some(Event::Restart {sandbox} | Event::Check {sandbox}) if sandbox == &vm.name)
    }
    pub(crate) fn visit(&mut self, page: &str) {
        if self.page != page {
            self.leave();
            self.page = page.into();
        }
    }
    pub(crate) fn leave(&mut self) {
        self.updated.clear();
        self.question = None;
    }
}

pub enum Reply {
    List(u64, Result<List, String>),
    Step(Event),
    End(Vec<Event>, bool),
}

impl From<Reply> for Msg {
    fn from(reply: Reply) -> Self {
        Msg::Kernels(Box::new(reply))
    }
}

impl Session {
    pub fn open_kernels(&mut self) {
        self.kernels.opened = true;
        self.sync_kernels(true);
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
                        Scope::Group(version) => version.is_none() || *version == vm.kernel_version,
                        _ => false,
                    };
                    if selected && self.update_for(vm).is_some() {
                        plan.targets.push(Target {
                            id: vm.id.clone(),
                            name: vm.name.clone(),
                            running: vm.state == VmState::Running,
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
                if let Some(refused) = self.vm(&id).and_then(|v| v.kernel_refused.as_ref()) {
                    self.kernels.dismissed.insert(id.clone(), refused.at_ms);
                }
                self.kernels.back.retain(|(vm, _, _)| *vm != id);
                self.kernels.failure = None;
                return vec![];
            }
            Action::Cancel { token } => {
                if token == self.kernels.token {
                    self.kernels.question = None;
                    if let Some(job) = &self.kernels.job
                        && job.cancellable()
                    {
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
        let changes = plan.changes(restart);
        let stop = Stop::default();
        for target in &plan.targets {
            self.kernels.dismissed.remove(&target.id);
            self.kernels.back.retain(|(id, _, _)| *id != target.id);
        }
        self.kernels.job = Some(Job {
            plan,
            stop: stop.clone(),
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
                    if stop.asked() {
                        break;
                    }
                    let result = host.change_kernel(&change, &stop, &mut |event| {
                        if let Some(send) = &progress {
                            send(Reply::Step(event.clone()).into());
                        }
                        if matches!(
                            event,
                            Event::Done { .. } | Event::Back { .. } | Event::Failed { .. }
                        ) {
                            events.push(event);
                        }
                    });
                    if result.is_err() {
                        ok = false;
                        if matches!(events.last(), Some(Event::Failed { sandbox: None })) {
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
                k.list = result.unwrap_or_default();
            }
            Reply::Step(event) => {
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
                job.event = Some(event);
            }
            Reply::End(events, ok) => {
                let Some(job) = k.job.take() else {
                    return vec![];
                };
                let mut failed = Vec::new();
                let mut rolled_back = false;
                for event in events {
                    let target = |name: &str| job.plan.targets.iter().find(|t| t.name == name);
                    match event {
                        Event::Done {
                            sandbox: Some(name),
                            kernel: Some(version),
                            next: false,
                            changed,
                        } if changed != Some(false) => {
                            if let Some(t) = target(&name) {
                                k.updated.insert(t.id.clone(), version);
                                self.inside.refresh(&t.id);
                            }
                        }
                        Event::Back {
                            sandbox,
                            kernel,
                            refused,
                        } => {
                            if let Some(t) = target(&sandbox) {
                                k.back.push((t.id.clone(), refused, kernel));
                                rolled_back = true;
                            }
                        }
                        Event::Failed {
                            sandbox: Some(name),
                        } => failed.push(name),
                        _ => {}
                    }
                }
                if !job.stop.asked() && (!failed.is_empty() || (!ok && !rolled_back)) {
                    let affected = job
                        .plan
                        .targets
                        .into_iter()
                        .filter(|target| {
                            failed.is_empty()
                                || failed.contains(&target.name)
                                || failed.contains(&target.id)
                        })
                        .map(|target| target.id)
                        .collect();
                    k.failure = Some((affected, failed.join(", ")));
                }
                self.sync_kernels(true);
                return self.refresh();
            }
        }
        vec![]
    }
}
