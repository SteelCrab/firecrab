//! What every face of the app keeps about the sandboxes: the last look at them, which one
//! is chosen, and what is being done. The window, the terminal and the browser only show it
//! and pass on what the user asks for.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use crate::host::{Action, Choices, Host, SandboxImage, Snapshot, Trouble, Vm, VmState};
use crate::words::{Words, label};

mod account;
pub(crate) use account::AccountAction;
mod around;
mod commands;
pub(crate) mod controls;
mod deletion;
pub(crate) use deletion::Deletion;
pub mod edit;
mod files;
pub mod imports;
pub mod inside;
pub mod kernels;
mod launcher;
pub mod networks;
pub mod panel;
pub mod ports;
pub mod ssh;
mod starting;
mod stopping;
pub mod updates;
pub(crate) mod usage;
mod work;
pub use commands::{CommandNews, CommandState, Reply, Run, Shutdown};

/// Between two looks at the sandboxes, so changes from elsewhere show too.
const LOOK_EVERY: Duration = Duration::from_secs(4);

/// A window or server started by nohup must outlive the terminal.
#[cfg(unix)]
pub(crate) fn exit_signals() -> std::io::Result<&'static [i32]> {
    use libc::{SIG_IGN, SIGHUP, SIGINT, SIGTERM, sigaction};

    let mut action = std::mem::MaybeUninit::<sigaction>::uninit();
    // SAFETY: A null action only queries SIGHUP. On success sigaction wrote the old action.
    let action = unsafe {
        if sigaction(SIGHUP, std::ptr::null(), action.as_mut_ptr()) != 0 {
            return Err(std::io::Error::last_os_error());
        }
        action.assume_init()
    };
    if action.sa_sigaction == SIG_IGN {
        Ok(&[SIGINT, SIGTERM])
    } else {
        Ok(&[SIGHUP, SIGINT, SIGTERM])
    }
}

/// What a menu outside the window asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    Open,
    Update,
    Terminal(String),
    Start(String),
    Stop(String),
    Quit,
}

pub enum Msg {
    Usage(Box<Option<firecrab_api_types::UsageResponse>>),
    Ssh(Box<ssh::Reply>),
    Update(updates::Event),
    Networks(Box<networks::Reply>),
    Ports(Box<ports::Reply>),
    Edit(edit::Reply),
    Setup(crate::first::Event),
    Panel(panel::Reply),
    Around(Box<around::Answer>),
    Inside(Box<inside::Reply>),
    ReducedMotion(bool),
    SaveFailed,
    Commands(Box<Reply>),
    Ai(crate::ai::Msg),
    Snapshot(Result<Snapshot, Trouble>),
    /// How many refresh requests arrived before this read began.
    Refreshed(usize, Result<Snapshot, Trouble>),
    Choices(usize, Result<Choices, String>),
    CheckedStop {
        number: u64,
        active: Vec<String>,
    },
    FilesSaved {
        vms: Vec<Vm>,
        after: stopping::After,
        saved: bool,
    },
    Kernels(Box<kernels::Reply>),
    Images(Box<imports::Reply>),
    Downloaded,
    /// The stop was verified and the delete request can begin.
    Deleting(String),
    /// The stop in a restart was verified and the start request can begin.
    StartingAfterStop(String),
    /// An action ended.
    Done {
        key: String,
        action: Action,
        result: Result<(), String>,
    },
    Picked {
        vm: String,
        folder: Option<PathBuf>,
    },
    OpenApp {
        vm: String,
        id: String,
    },
    LauncherChecked {
        name: String,
        id: String,
        result: Result<String, String>,
    },
    Menu(MenuChoice),
    /// A terminal has something new to show.
    Terminals,
    #[cfg(feature = "window")]
    Window(crate::app::WindowEvent),
}

/// Where slow work runs.
pub enum Jobs {
    /// Threads that answer with a message, and the one that reads the snapshots.
    Threads {
        send: Arc<dyn Fn(Msg) + Send + Sync>,
        refresh: Sender<()>,
    },
    /// At once, on this thread (tests and pictures).
    Inline,
}

/// A failed job must still answer, so its caller can offer the action again.
pub(crate) fn try_job<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(work)).map_err(|panic| {
        let text = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("Box<dyn Any>");
        format!("firecrab-ui: {text}")
    })
}

/// Reads the sandboxes when `asked`, and from time to time, until nobody listens.
pub fn watch(host: &dyn Host, asked: &Receiver<()>, mut send: impl FnMut(Msg) -> bool) {
    let mut requests = 0;
    loop {
        let count = match asked.recv_timeout(LOOK_EVERY) {
            Ok(()) => 1 + asked.try_iter().count(),
            Err(RecvTimeoutError::Timeout) => 0,
            Err(RecvTimeoutError::Disconnected) => return,
        };
        requests += count;
        let state = try_job(|| host.snapshot())
            .map_err(Trouble::Other)
            .flatten();
        let message = if count == 0 {
            Msg::Snapshot(state)
        } else {
            Msg::Refreshed(requests, state)
        };
        if !send(message) {
            return;
        }
    }
}

/// What a message brought, for the face to show.
#[derive(Debug)]
pub enum News {
    /// The sandboxes were read again.
    Read,
    /// Only a successful delete confirms removal. A snapshot covers just one host.
    Deleted(String),
    Choices(Result<Choices, String>),
    /// The folder to connect to the sandbox `vm`, called `name`.
    Picked {
        vm: String,
        name: String,
        folder: PathBuf,
    },
    /// Something to say, and whether it is a failure.
    Said(String, bool),
    Failed(crate::cli::Issue),
    Ai(crate::ai::News),
}

pub const SERVICE: &str = "service";
pub const CREATE: &str = "create";

/// What `action` works on. Two actions with the same key do not run at the same time.
pub fn key_of(action: &Action) -> String {
    match action {
        Action::StartService => SERVICE.into(),
        Action::Create(_) => CREATE.into(),
        Action::Start(vm) | Action::Stop(vm) | Action::Delete(vm) => vm.clone(),
        Action::Terminal { vm, .. } => format!("terminal {vm}"),
        Action::Connect { vm, .. } => format!("connect {vm}"),
        Action::Disconnect { vm, folder } => format!("folder {vm} {}", folder.display()),
        Action::Resolve { vm, .. } => format!("resolve {vm}"),
    }
}

pub struct Session {
    pub(crate) usage: usage::State,
    work: Arc<std::sync::Mutex<work::Face>>,
    pub ssh: ssh::State,
    pub kernels: kernels::State,
    pub imports: imports::State,
    networks: networks::Networks,
    ports: HashMap<String, ports::Page>,
    edits: edit::Edits,
    pub(crate) setup: crate::first::State,
    host: Arc<dyn Host>,
    pub(crate) sample: bool,
    pub(crate) jobs: Jobs,
    pub ai: Option<crate::ai::Desk>,
    pub words: Words,
    pub commands: CommandState,
    pub updates: updates::Updates,
    panel: panel::State,
    pub inside: inside::Pages,
    pub terminals: crate::terminals::Terminals,
    launchers: Vec<launcher::Pending>,
    accounts: HashMap<(String, crate::ai::Provider), (String, AccountAction)>,
    around: crate::plans::Around,
    around_id: u64,
    state: Option<Result<Snapshot, Trouble>>,
    selected: Option<String>,
    settings: Option<crate::settings::Store>,
    starts: starting::Starts,
    stop_check: stopping::Check,
    tray_stop: Option<String>,
    saving: HashSet<String>,
    unsaved: HashSet<String>,
    /// The name of a new sandbox, to choose it once a snapshot has it.
    awaited: Option<String>,
    downloading: Option<&'static str>,
    /// What is being done, by the key of the action.
    busy: HashMap<String, Action>,
    requested: usize,
    choices_request: usize,
    /// The first refresh request after each successful action.
    finished: Vec<(String, usize)>,
}

impl Session {
    pub(crate) fn desktop_ai(
        &mut self,
        store: crate::settings::Store,
        face: &str,
        access: Option<Arc<crate::guest::access::Access>>,
    ) -> Result<(), crate::guest::Lack> {
        self.accounts.clear();
        if let Some(mut previous) = self.ai.take() {
            for id in previous.quit() {
                previous.stop(&id);
            }
        }
        access.ok_or(crate::guest::Lack::Elsewhere)?;
        self.attach_ai(crate::ai::Desk::desktop(store, face, self.host.guests())?);
        Ok(())
    }

    pub fn attach_ai(&mut self, mut desk: crate::ai::Desk) {
        desk.screens.language(self.words);
        if let Some(snapshot) = self.snapshot() {
            desk.read(snapshot);
        }
        self.ai = Some(desk);
    }

    pub(crate) fn screen_in_scope(&mut self, vm: &str) -> bool {
        if !self.vm(vm).is_some_and(|v| v.state == VmState::Running) {
            return false;
        }
        let Some(desk) = &mut self.ai else {
            return false;
        };
        desk.screens.need(vm);
        desk.screens.installed(vm)
    }

    pub fn film_accounts(&mut self) -> crate::scene::Accounts {
        use crate::ai::{Availability, Provider, View};
        use crate::scene::Accounts;

        let Some(vm) = self.chosen().filter(|vm| vm.state == VmState::Running) else {
            return Accounts::None;
        };
        let id = vm.id.clone();
        let Some(View::Ready(agents)) = self.ai.as_mut().map(|desk| desk.agents(&id)) else {
            return Accounts::None;
        };
        if agents.iter().any(|agent| {
            matches!(agent.provider, Provider::Codex | Provider::Claude)
                && matches!(agent.state, Availability::NoLogin | Availability::Ready(_))
        }) {
            Accounts::One
        } else {
            Accounts::None
        }
    }

    pub fn ai_frame(&mut self, now: std::time::Instant) -> (bool, Vec<News>) {
        let Some(desk) = &mut self.ai else {
            return (false, Vec::new());
        };
        (
            desk.frame(now),
            desk.news().into_iter().map(News::Ai).collect(),
        )
    }

    pub fn set_words(&mut self, words: Words) {
        self.words = words;
        if !self.updates.editions.is_empty() {
            self.updates.reload(words)
        }
        self.around.words = Some(words);
        self.inside.set_words(words);
        if let Some(desk) = &mut self.ai {
            desk.screens.language(words);
        }
        self.host.set_words(words);
    }

    pub fn new(host: Arc<dyn Host>, jobs: Jobs, words: Words) -> Self {
        host.set_words(words);
        let guests = host.guests();
        let hub = guests.clone();
        let source: crate::terminals::Source = Arc::new(move || {
            guests
                .access()
                .map(|access| access as Arc<dyn crate::guest::shell::Shell>)
                .ok_or(crate::guest::Lack::Elsewhere)
        });
        let wake: crate::terminals::Wake = match &jobs {
            Jobs::Threads { send, .. } => {
                let send = send.clone();
                Arc::new(move || send(Msg::Terminals))
            }
            Jobs::Inline => Arc::new(|| {}),
        };
        Self {
            usage: usage::State::default(),
            work: hub.work.join(),
            ssh: ssh::State::default(),
            kernels: kernels::State::default(),
            imports: imports::State::default(),
            terminals: crate::terminals::Terminals::join(&hub.terminals, source, wake),
            inside: inside::Pages::new(host.guests(), &jobs, words),
            launchers: Vec::new(),
            accounts: HashMap::new(),
            around: crate::plans::Around {
                words: Some(words),
                ..Default::default()
            },
            around_id: 0,
            sample: host.sample_data(),
            host,
            jobs,
            ai: None,
            words,
            commands: CommandState::default(),
            setup: crate::first::State::default(),
            updates: updates::Updates::new(),
            panel: panel::State::default(),
            state: None,
            selected: None,
            networks: Default::default(),
            ports: Default::default(),
            edits: Default::default(),
            settings: None,
            starts: Default::default(),
            stop_check: stopping::Check::default(),
            tray_stop: None,
            saving: HashSet::new(),
            unsaved: HashSet::new(),
            awaited: None,
            downloading: None,
            busy: HashMap::new(),
            requested: 0,
            choices_request: 0,
            finished: Vec::new(),
        }
    }

    // ----- What there is -----

    /// `None` until the first look ended.
    pub fn state(&self) -> Option<&Result<Snapshot, Trouble>> {
        self.state.as_ref()
    }

    pub fn snapshot(&self) -> Option<&Snapshot> {
        self.state()?.as_ref().ok()
    }

    // The capability check is shared with the old-service fallback in the CLI.
    // Updating this computer cannot make a remote sandbox local.
    pub(crate) fn terminal_needs_update(&self) -> bool {
        self.snapshot().is_some_and(|s| !s.abilities.orderly_stop)
            && !self.host.guests().elsewhere()
    }

    pub fn vm(&self, id: &str) -> Option<&Vm> {
        self.snapshot()?.vms.iter().find(|vm| vm.id == id)
    }

    /// There is one as long as there is a sandbox.
    pub fn chosen(&self) -> Option<&Vm> {
        let vms = &self.snapshot()?.vms;
        vms.iter()
            .find(|vm| Some(&vm.id) == self.selected.as_ref())
            .or_else(|| vms.iter().find(|vm| vm.state == VmState::Running))
            .or_else(|| vms.first())
    }

    pub(crate) fn restore_selection(&mut self, store: &crate::settings::Store) {
        self.updates.restore(store.data_folder());
        self.selected = store.last_sandbox();
        self.settings = Some(store.clone());
        self.read_edits();
    }

    pub fn choose(&mut self, vm: String) {
        if self.selected.as_ref() != Some(&vm) {
            if let Some(settings) = &self.settings
                && self.vm(&vm).is_some()
            {
                settings.remember_sandbox(&vm);
            }
            self.selected = Some(vm);
        }
    }

    /// Goes to the next sandbox, or to the one before, and around at the ends.
    pub fn choose_next(&mut self, back: bool) {
        let Some(snapshot) = self.snapshot() else {
            return;
        };
        let count = snapshot.vms.len();
        let chosen = self.chosen().map(|vm| &vm.id);
        let Some(now) = snapshot.vms.iter().position(|vm| Some(&vm.id) == chosen) else {
            return;
        };
        let next = (now + if back { count - 1 } else { 1 }) % count;
        self.choose(snapshot.vms[next].id.clone());
    }

    /// What is being done with the thing behind `key` (a sandbox id, or see `key_of`).
    pub fn doing(&self, key: &str) -> Option<&Action> {
        self.busy.get(key)
    }

    pub fn is_busy(&self, key: &str) -> bool {
        self.kernels.busy(key)
            || self.busy.contains_key(key)
            || self.saving.contains(key)
            || self.stop_check.busy(key)
            || self.edits.working.contains_key(key)
            || self.settings.as_ref().is_some_and(|s| s.applying(key))
            || self.port_busy(key)
            || self.networks.creating.as_deref() == Some(key)
    }

    pub(crate) fn has_finished_actions(&self) -> bool {
        !self.finished.is_empty()
    }

    pub fn is_taken(&self, name: &str) -> bool {
        self.snapshot()
            .is_some_and(|s| s.vms.iter().any(|vm| vm.name == name))
    }

    /// The name of the sandbox that is being made, until the list has it.
    pub fn making(&self) -> Option<&str> {
        let Some(Action::Create(new)) = self.doing(CREATE) else {
            return None;
        };
        (!self.is_taken(&new.name)).then_some(&new.name)
    }

    /// What happens to the sandbox `name` that is being made.
    pub fn making_text(&self, name: &str) -> String {
        if let Some(meter) = self.making_meter() {
            return format!("{name} · {} {}", meter.text, meter.percent)
                .trim()
                .into();
        }
        match self.downloading {
            Some(distro) => self.words.downloading(name, distro),
            None => self.words.making(name),
        }
    }

    pub fn making_notice(&self, name: &str) -> String {
        if self.making_meter().is_some() {
            return self.making_text(name);
        }
        match self.downloading {
            Some(distro) => self.words.fill(
                "sandbox.downloading_long",
                &[("name", name), ("distro", distro)],
            ),
            None => self.words.making(name),
        }
    }

    pub fn making_hint(&self) -> Option<&'static str> {
        if self.making_meter().is_some() {
            return None;
        }
        self.downloading
            .map(|_| self.words.of(label::DOWNLOAD_HINT))
    }

    pub fn sample_label(&self) -> Option<&'static str> {
        self.sample.then(|| self.words.t("mock.sample"))
    }

    pub fn needs_start(&self, id: &str) -> bool {
        self.vm(id).is_some_and(|vm| vm.state.can_start())
            && self.snapshot().is_some_and(|s| !s.abilities.shell)
    }

    pub fn opening(&self, id: &str) -> bool {
        self.is_busy(&format!("terminal {id}"))
    }

    pub(crate) fn notices(&self, vm: &Vm) -> Vec<String> {
        let mut notices = self.words.notices(vm);
        if self.inside.first_start_pending(&vm.id) {
            notices.insert(0, self.words.t("sandbox.installing").into());
        }
        notices
    }

    pub fn state_text(&self, vm: &Vm) -> &'static str {
        if self.kernels.restarting(vm) {
            return self.words.t("kernels.restarting");
        }
        if self.saving.contains(&vm.id) {
            return self.words.t("sandbox.saving");
        }
        if vm.state.can_start() && self.opening(&vm.id) {
            return self.words.vm_state(VmState::Starting);
        }
        self.words.state(vm, self.doing(&vm.id))
    }

    pub fn stop_question(&self, id: &str) -> Option<(String, String)> {
        let vm = self.vm(id)?;
        let warning = self.save_warning(vm);
        if self.writing_packages(id) {
            return Some(self.package_question(&vm.name, warning));
        }
        warning.then(|| {
            let (title, text) = self.words.stop(&vm.name);
            (title, text.into())
        })
    }

    pub fn take_stop_question(&mut self) -> Option<String> {
        self.tray_stop.take()
    }

    // ----- Work -----

    fn job(&mut self, work: impl FnOnce(&dyn Host) -> Msg + Send + 'static) -> Vec<News> {
        self.publish_work();
        match &self.jobs {
            Jobs::Threads { send, .. } => {
                let (host, send) = (self.host.clone(), send.clone());
                std::thread::spawn(move || send(work(&*host)));
                Vec::new()
            }
            Jobs::Inline => {
                let message = work(&*self.host);
                self.apply(message)
            }
        }
    }

    #[must_use]
    pub fn refresh(&mut self) -> Vec<News> {
        self.requested += 1;
        match &self.jobs {
            Jobs::Threads { refresh, .. } => {
                if refresh.send(()).is_err() {
                    self.release(self.requested);
                }
                Vec::new()
            }
            Jobs::Inline => {
                let state = self.host.snapshot();
                self.apply(Msg::Refreshed(self.requested, state))
            }
        }
    }

    pub(crate) fn power_requested(&self, id: &str, on: bool) -> bool {
        self.vm(id).is_some_and(|vm| vm.state.heading_to(on))
            || matches!(
                (self.doing(id), on),
                (Some(Action::Start(_)), true) | (Some(Action::Stop(_)), false)
            )
    }

    /// Starts an action, unless the same thing is already being worked on.
    #[must_use]
    pub fn act(&mut self, action: Action) -> Vec<News> {
        if let Action::Delete(id) = &action
            && !self.vm(id).is_some_and(|vm| vm.state.can_start())
        {
            return Vec::new();
        }
        if let Action::Stop(id) = &action
            && let Some(vm) = self.vm(id)
        {
            if self.power_requested(id, false) {
                return Vec::new();
            }
            return self
                .check_stop(vec![vm.clone()], stopping::After::Stop)
                .unwrap_or_else(|text| vec![News::Said(text.into(), true)]);
        }
        self.begin_action(action, false)
    }

    fn begin_action(&mut self, action: Action, saved: bool) -> Vec<News> {
        let key = key_of(&action);
        if self.is_busy(&key)
            || match &action {
                Action::Start(id) => self.power_requested(id, true),
                Action::Stop(id) => self.power_requested(id, false),
                _ => false,
            }
        {
            return Vec::new();
        }
        let mut start = None;
        if let Action::Terminal { vm, .. } = &action {
            if self.is_busy(vm)
                || self
                    .vm(vm)
                    .is_none_or(|v| !v.state.can_start() && v.state != VmState::Running)
            {
                return Vec::new();
            }
            if self.needs_start(vm) {
                start = Some(Action::Start(vm.clone()));
            }
        } else if self.opening(&key) {
            return Vec::new();
        }
        if let Action::Stop(id) = &action
            && !saved
            && !self.unsaved.remove(id)
            && let Some(vm) = self.vm(id)
            && self.needs_save(vm)
            && self.can_save(vm)
        {
            return self.save_files(vec![vm.clone()], stopping::After::Stop);
        }
        let mut progress = None;
        if let Action::Create(new) = &action
            && let Some(SandboxImage::Download(name, reference)) = new.image
            && let Jobs::Threads { send, .. } = &self.jobs
        {
            self.downloading = Some(name);
            progress = Some((send.clone(), reference));
        }
        let mut downloaded = move |job| {
            if let Some((send, reference)) = &progress {
                if let Some(job) = job {
                    send(Msg::Images(Box::new(imports::Reply::Progress(
                        job,
                        (*reference).into(),
                    ))));
                } else {
                    send(Msg::Downloaded);
                }
            }
        };
        let removed = match &action {
            Action::Delete(id) => self.vm(id).cloned(),
            _ => None,
        };
        if let Action::Start(id) | Action::Stop(id) = &action {
            self.starting(id);
        }
        if let Action::Terminal { vm, .. } = &action
            && self.vm(vm).is_some_and(|v| v.state.can_start())
        {
            self.starting(vm);
        }
        self.busy.insert(key.clone(), action.clone());
        self.job(move |host| Msg::Done {
            result: try_job(|| {
                if let Some(start) = start {
                    host.act(&start)?;
                }
                host.act_with_progress(&action, &mut downloaded)?;
                if let Some(vm) = removed {
                    host.guests().removed(&vm);
                }
                Ok(())
            })
            .flatten(),
            key,
            action,
        })
    }

    /// Reads the images and networks for a new sandbox.
    #[must_use]
    pub fn load_choices(&mut self) -> Vec<News> {
        self.choices_request += 1;
        let request = self.choices_request;
        self.job(move |host| Msg::Choices(request, try_job(|| host.choices()).flatten()))
    }

    /// Asks for a folder with the dialog of the system.
    #[must_use]
    pub fn pick_folder(&mut self, vm: String, title: &'static str) -> Vec<News> {
        self.job(move |host| Msg::Picked {
            vm,
            folder: host.pick_folder(title),
        })
    }

    #[must_use]
    pub fn apply(&mut self, message: Msg) -> Vec<News> {
        let news = self.receive(message);
        self.publish_work();
        news
    }

    fn receive(&mut self, message: Msg) -> Vec<News> {
        if matches!(message, Msg::Snapshot(_) | Msg::Refreshed(..)) {
            self.update_tick(updates::now());
        }
        match message {
            Msg::Ssh(answer) => {
                self.ssh.finish(*answer);
                Vec::new()
            }
            Msg::Update(event) => {
                self.update_event(event);
                vec![]
            }
            Msg::Networks(answer) => self.networks_read(*answer),
            Msg::Ports(answer) => self.ports_read(*answer),
            Msg::Edit(answer) => self.edited(answer),
            Msg::Around(answer) => {
                self.remember_around(*answer);
                Vec::new()
            }
            Msg::Inside(reply) => {
                self.inside.apply(*reply);
                Vec::new()
            }
            Msg::Setup(event) => {
                self.setup_event(event);
                Vec::new()
            }
            Msg::ReducedMotion(_) => Vec::new(),
            Msg::SaveFailed => vec![News::Said(
                self.words.t("settings.save_failed").into(),
                true,
            )],
            Msg::Commands(reply) => self.apply_command(*reply),
            Msg::Panel(reply) => {
                self.receive_panel(reply);
                vec![]
            }
            Msg::Ai(msg) => self
                .ai
                .as_mut()
                .map(|desk| desk.apply(msg))
                .into_iter()
                .flatten()
                .map(News::Ai)
                .collect(),
            Msg::Usage(usage) => {
                self.usage.receive(*usage);
                Vec::new()
            }
            Msg::Snapshot(state) => self.read(state),
            Msg::Refreshed(request, state) => {
                self.release(request);
                self.read(state)
            }
            Msg::Choices(request, choices) if request == self.choices_request => {
                vec![News::Choices(choices)]
            }
            Msg::Choices(..) => Vec::new(),
            Msg::CheckedStop { number, active } => self.checked_stop(number, active),
            Msg::FilesSaved { vms, after, saved } => self.after_save(vms, after, saved),
            Msg::Kernels(reply) => self.kernel_reply(*reply),
            Msg::Images(reply) => {
                self.image_reply(*reply);
                vec![]
            }
            Msg::Downloaded => {
                if let Some(Action::Create(new)) = self.doing(CREATE)
                    && let Some(SandboxImage::Download(_, reference)) = new.image
                    && self.imports.get(reference).is_some()
                {
                    self.image_reply(imports::Reply::End(reference.into(), Ok(String::new())));
                }
                self.downloading = None;
                Vec::new()
            }
            Msg::Picked { vm, folder } => {
                let name = self.vm(&vm).map(|vm| vm.name.clone());
                match (folder, name) {
                    (Some(folder), Some(name)) => vec![News::Picked { vm, name, folder }],
                    _ => Vec::new(),
                }
            }
            Msg::StartingAfterStop(key) => {
                if let Some(action @ Action::Stop(_)) = self.busy.get_mut(&key) {
                    *action = Action::Start(key);
                }
                Vec::new()
            }
            Msg::Deleting(key) => {
                if let Some(action @ Action::Stop(_)) = self.busy.get_mut(&key) {
                    *action = Action::Delete(key);
                }
                Vec::new()
            }
            Msg::Done {
                key,
                action,
                result,
            } => {
                if key == SERVICE && self.panel.service_opened() {
                    self.open_panel("service");
                }
                let mut news = Vec::new();
                if key == CREATE {
                    if self.downloading.is_some()
                        && let Action::Create(new) = &action
                        && let Some(SandboxImage::Download(_, reference)) = new.image
                        && self.imports.get(reference).is_some()
                    {
                        self.image_reply(imports::Reply::End(
                            reference.into(),
                            result.clone().map(|_| String::new()),
                        ));
                    }
                    self.downloading = None;
                }
                match result {
                    Ok(()) => {
                        self.finished.push((key, self.requested + 1));
                        news.extend(self.words.done(&action).map(|text| News::Said(text, false)));
                        match &action {
                            Action::Create(new) => self.awaited = Some(new.name.clone()),
                            Action::Delete(id) => {
                                self.forget_kernel_notice(id);
                                news.push(News::Deleted(id.clone()));
                            }
                            _ => {}
                        }
                    }
                    Err(error) => {
                        if let Action::Start(vm) = &action {
                            self.launchers.retain(|app| app.vm.as_ref() != Some(vm));
                            self.accounts.retain(|(id, _), _| id != vm);
                        }
                        self.busy.remove(&key);
                        news.push(News::Failed(self.action_issue(&action, &error)));
                    }
                }
                news.extend(self.refresh());
                // The image may be installed even if creating or starting the sandbox failed.
                if let Action::Create(new) = &action
                    && matches!(new.image, Some(SandboxImage::Download(..)))
                {
                    news.extend(self.load_choices());
                }
                news
            }
            Msg::OpenApp { vm, id } => self.open_app(vm, id),
            Msg::LauncherChecked { name, id, result } => match result {
                Ok(vm) => self.launch_app(name, vm, id),
                Err(error) => vec![News::Said(error, true)],
            },
            Msg::Menu(MenuChoice::Terminal(vm)) => self.act(Action::Terminal { vm, folder: None }),
            Msg::Menu(MenuChoice::Start(vm)) => self.act(Action::Start(vm)),
            Msg::Menu(MenuChoice::Stop(vm)) if self.stop_question(&vm).is_some() => {
                self.tray_stop = Some(vm);
                Vec::new()
            }
            Msg::Menu(MenuChoice::Stop(vm)) => self.act(Action::Stop(vm)),
            // These need the window.
            Msg::Menu(MenuChoice::Open | MenuChoice::Update | MenuChoice::Quit)
            | Msg::Terminals => Vec::new(),
            #[cfg(feature = "window")]
            Msg::Window(_) => Vec::new(),
        }
    }

    fn release(&mut self, request: usize) {
        self.finished.retain(|(key, after)| {
            if *after > request {
                return true;
            }
            self.busy.remove(key);
            false
        });
    }

    fn sync_abilities(&mut self) {
        let Some(abilities) = self.host.cached_abilities() else {
            return;
        };
        if let Some(Ok(snapshot)) = &mut self.state {
            snapshot.abilities = abilities;
        }
        let save = self.host.can_save_files();
        if let Some(Ok(catalog)) = &mut self.commands.catalog {
            catalog.configure(abilities, save);
        }
        if let Some(form) = &mut self.commands.form {
            form.command.configure(abilities, save);
        }
    }

    fn read(&mut self, state: Result<Snapshot, Trouble>) -> Vec<News> {
        self.unsaved.retain(|id| {
            state.as_ref().is_ok_and(|snapshot| {
                snapshot
                    .vms
                    .iter()
                    .any(|vm| vm.id == *id && vm.state == VmState::Running)
            })
        });
        if let Ok(snapshot) = &state {
            self.terminals.rename(&snapshot.vms);
            crate::guest::apps::rename(&snapshot.vms);
            self.sync_ports(&snapshot.vms);
            self.sync_kernel_notices(&snapshot.vms);
            self.inside.sync(&snapshot.vms);
            for vm in self.terminals.sandboxes() {
                let on = snapshot
                    .vms
                    .iter()
                    .any(|v| v.id == vm && !v.state.can_start() && v.state != VmState::Stopping);
                if !on {
                    self.terminals.sandbox_off(&vm);
                }
            }
        }
        self.remember_snapshot(state.as_ref().ok());
        self.setup_snapshot(&state);
        self.state = Some(state);
        self.observe_starts();
        if self.snapshot().is_some() {
            self.sync_images();
            self.sync_kernels(false);
        }
        self.sync_ssh();
        self.sync_abilities();
        self.keep_selection();
        let mut news = vec![News::Read];
        if let (Some(desk), Some(Ok(snapshot))) = (&mut self.ai, &self.state) {
            news.extend(desk.read(snapshot).into_iter().map(News::Ai));
        }
        news.extend(self.resume_accounts());
        news.extend(self.sync_edits());
        news.extend(self.resume_launchers());
        news
    }

    fn keep_selection(&mut self) {
        let Some(Ok(snapshot)) = &self.state else {
            return;
        };
        let vms = &snapshot.vms;
        if let Some(vm) = vms
            .iter()
            .find(|vm| Some(&vm.name) == self.awaited.as_ref())
        {
            self.awaited = None;
            self.inside.first_start(&vm.id);
            self.choose(vm.id.clone());
        } else if self.selected.is_none()
            && let Some(vm) = self.chosen()
        {
            self.choose(vm.id.clone());
        }
    }
}

// Desk keeps each sandbox's chats newest first.
pub(crate) fn sidebar_chats<'a>(
    heads: &'a [crate::ai::Head],
    open: Option<&crate::ai::ChatId>,
) -> Vec<&'a crate::ai::Head> {
    let busy = |h: &crate::ai::Head| h.asks > 0 || h.phase.running();
    heads
        .iter()
        .filter(|h| busy(h))
        .chain(heads.iter().filter(|h| !busy(h) && Some(&h.chat) == open))
        .chain(heads.iter().filter(|h| !busy(h) && Some(&h.chat) != open))
        .take(3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::Mock;
    use std::sync::mpsc::channel;

    #[test]
    fn delete_stays_failed_until_the_sandbox_disappears() {
        let host = Arc::new(Mock::sample());
        let mut s = Session::new(host.clone(), Jobs::Inline, Words::EN);
        let _ = s.apply(Msg::Snapshot(host.snapshot()));
        let request = s.deletion("1").unwrap();
        host.state.lock().unwrap().as_mut().unwrap().vms[0].state = crate::host::VmState::Stopped;
        let news = s.confirm_delete(&request);
        assert!(
            news.iter().any(
                |n| matches!(n, News::Failed(issue) if !issue.resolved(s.snapshot().unwrap()))
            )
        );
    }

    #[test]
    fn restart_shows_starting_as_soon_as_the_stop_is_verified() {
        let host = Arc::new(Mock::sample());
        let (mut s, _asked, replies) = threaded(host.clone());
        let _ = s.apply(Msg::Snapshot(host.snapshot()));
        let _ = s.restart_sandbox("1");
        assert_eq!(
            s.state_text(s.vm("1").unwrap()),
            Words::EN.t("state.stopping")
        );
        let _ = s.apply(
            replies
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
        );
        let mut vm = s.vm("1").unwrap().clone();
        vm.state = VmState::Starting;
        vm.startup_step = Some("startingProcess".into());
        let text = s.wait_text(&vm).unwrap();
        assert!(text.starts_with(Words::EN.t("state.starting")));
        assert!(text.ends_with(Words::EN.t("power.process")));
        assert!(!s.power(&vm).enabled);
        let _ = s.apply(
            replies
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
        );
        let _ = s.apply(Msg::Refreshed(s.requested, host.snapshot()));
        assert!(!s.is_busy("1"));
    }

    #[test]
    fn delete_label_follows_the_verified_stop() {
        let host = Arc::new(Mock::sample());
        let (mut s, _asked, replies) = threaded(host.clone());
        let _ = s.apply(Msg::Snapshot(host.snapshot()));
        let request = s.deletion("1").unwrap();
        let _ = s.confirm_delete(&request);
        assert_eq!(
            s.state_text(s.vm("1").unwrap()),
            Words::EN.t("state.stopping")
        );
        let _ = s.apply(
            replies
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
        );
        assert_eq!(
            s.state_text(s.vm("1").unwrap()),
            Words::EN.t("state.deleting")
        );
        let _ = s.apply(
            replies
                .recv_timeout(std::time::Duration::from_secs(3))
                .unwrap(),
        );
        let _ = s.apply(Msg::Refreshed(s.requested, host.snapshot()));
        assert!(!s.busy.contains_key("1"));
    }

    fn threaded(host: Arc<Mock>) -> (Session, Receiver<()>, Receiver<Msg>) {
        let (send, replies) = channel();
        let (refresh, asked) = channel();
        let jobs = Jobs::Threads {
            send: Arc::new(move |msg| {
                let _ = send.send(msg);
            }),
            refresh,
        };
        (Session::new(host, jobs, Words::EN), asked, replies)
    }

    #[test]
    fn saving_files_before_a_forced_stop_only_asks_when_the_save_fails_or_times_out() {
        use crate::guest::Lack;
        for result in [Ok(()), Err(Lack::Invalid), Err(Lack::Timeout)] {
            let mut host = Mock::sample();
            host.state
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .abilities
                .orderly_stop = false;
            host.save_result = Some(result.clone());
            let host = Arc::new(host);
            let (mut session, _refresh, rx) = threaded(host.clone());
            let _ = session.apply(Msg::Snapshot(host.snapshot()));
            assert!(session.stop_question("1").is_none());
            let _ = session.apply(Msg::Menu(MenuChoice::Stop("1".into())));
            assert_eq!(
                session.state_text(session.vm("1").unwrap()),
                "Saving files…"
            );
            let _ = session.act(Action::Stop("1".into()));
            assert!(host.asked().is_empty());
            let _ = session.apply(rx.recv_timeout(Duration::from_secs(5)).unwrap());
            if result.is_err() {
                assert_eq!(session.take_stop_question().as_deref(), Some("1"));
                assert!(session.stop_question("1").is_some());
                assert!(host.asked().is_empty());
                let _ = session.act(Action::Stop("1".into()));
            }
            let _ = session.apply(rx.recv_timeout(Duration::from_secs(5)).unwrap());
            assert_eq!(host.asked(), [Action::Stop("1".into())]);
            assert_eq!(
                *host.saves.lock().unwrap(),
                [("1".into(), Duration::from_secs(10))]
            );
        }
    }

    #[test]
    fn service_stop_and_restart_save_each_running_sandbox_before_the_command() {
        for path in ["service stop", "service restart", "vm stop"] {
            for result in [Ok(()), Err(crate::guest::Lack::Timeout)] {
                let mut host = Mock::sample();
                host.state
                    .lock()
                    .unwrap()
                    .as_mut()
                    .unwrap()
                    .abilities
                    .orderly_stop = false;
                host.save_result = Some(result.clone());
                let host = Arc::new(host);
                let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
                let _ = session.refresh();
                let _ = session.load_catalog();
                let form = |session: &Session| {
                    let command = session.commands.catalog().unwrap().command(path).unwrap();
                    let mut form = crate::commands::Form::new(command);
                    if path == "vm stop" {
                        form.set("<VM>", "1");
                    }
                    form
                };
                let first = form(&session);
                assert!(!first.warning(Words::EN).is_some_and(|s| s.contains("sync")));
                let _ = session.run(first.line());
                if result.is_err() {
                    assert!(host.lines.lock().unwrap().is_empty());
                    let retry = form(&session);
                    assert!(retry.warning(Words::EN).unwrap().contains("sync"));
                    let _ = session.run(retry.line());
                    assert!(
                        !form(&session)
                            .warning(Words::EN)
                            .is_some_and(|s| s.contains("sync"))
                    );
                }
                let saves = host.saves.lock().unwrap();
                assert_eq!(saves.len(), if path == "vm stop" { 1 } else { 2 });
                assert_eq!(host.lines.lock().unwrap().len(), 1);
            }
        }
    }

    #[test]
    fn a_new_sandbox_shows_the_download_then_the_creation() {
        for korean in [true, false] {
            let host = Arc::new(Mock::without_images());
            host.hold.store(true, std::sync::atomic::Ordering::Relaxed);
            let (mut session, _asked, replies) = threaded(host.clone());
            let words = if korean { Words::KO } else { Words::EN };
            session.words = words;
            assert!(host.choices().unwrap().images.is_empty());
            assert_eq!(session.making_hint(), None);
            assert!(session.act(download()).is_empty());
            assert_eq!(
                session.making_hint(),
                crate::create::sources(&[])[0].hint(words)
            );
            assert_eq!(
                session.making_text("dev"),
                if words == Words::KO {
                    "dev: Ubuntu 내려받는 중"
                } else {
                    "dev: downloading Ubuntu"
                }
            );
            host.hold.store(false, std::sync::atomic::Ordering::Relaxed);
            assert!(session.apply(replies.recv().unwrap()).is_empty());
            assert_eq!(session.making_hint(), None);
            assert_eq!(session.making_text("dev"), words.making("dev"));
            let news = session.apply(replies.recv().unwrap());
            assert!(matches!(news.as_slice(), [News::Said(_, false)]));
            let _ = session.apply(Msg::Snapshot(host.snapshot()));
            assert_eq!(session.making(), None);
            assert_eq!(session.snapshot().unwrap().vms[0].template, "ubuntu-latest");
            let news = session.apply(replies.recv().unwrap());
            assert!(
                matches!(&news[..], [News::Choices(Ok(choices))] if choices.images[0].alias == "ubuntu-latest")
            );
        }
    }

    #[test]
    fn quitting_asks_until_the_new_sandbox_is_ready_even_if_it_already_appears() {
        for korean in [true, false] {
            let host = Arc::new(Mock::without_images());
            let (mut session, _asked, replies) = threaded(host.clone());
            session.words = if korean { Words::KO } else { Words::EN };
            let _ = session.act(download());
            let warning = if session.words == Words::KO {
                "dev 샌드박스를 아직 만드는 중입니다. 지금 끝내면 완성되지 않을 수 있습니다."
            } else {
                "The sandbox dev is still being made. It may not be finished if you quit now."
            };
            assert_eq!(session.unfinished().as_deref(), Some(warning));
            let _ = session.apply(replies.recv().unwrap());
            let _ = session.apply(replies.recv().unwrap());
            let _ = session.apply(Msg::Snapshot(host.snapshot()));
            assert_eq!(session.unfinished().as_deref(), Some(warning));
            let _ = session.apply(Msg::Refreshed(1, host.snapshot()));
            assert_eq!(session.unfinished(), None);
        }
    }

    #[test]
    fn a_creation_and_a_running_command_both_count_when_quitting() {
        let host = Arc::new(Mock::sample());
        let catalog = host.catalog().unwrap();
        let (mut session, _asked, _replies) = threaded(host);
        let form = crate::commands::Form::new(catalog.command("vm stop").unwrap());
        let _ = session.run(form.line());
        assert_eq!(
            session.unfinished(),
            Some(session.words.unfinished("vm stop"))
        );
        let _ = session.act(download());
        assert_eq!(
            session.unfinished(),
            Some(format!(
                "{}\n1 other task will end",
                session.words.unfinished_sandbox("dev")
            ))
        );
    }

    #[test]
    fn a_late_list_from_before_the_download_cannot_hide_an_installed_image() {
        let (mut session, _asked, replies) = threaded(Arc::new(Mock::without_images()));
        let _ = session.load_choices();
        let old = replies.recv().unwrap();
        let _ = session.act(download());
        let _ = session.apply(replies.recv().unwrap());
        let _ = session.apply(replies.recv().unwrap());
        let news = session.apply(replies.recv().unwrap());
        assert!(
            matches!(&news[..], [News::Choices(Ok(choices))] if choices.images[0].alias == "ubuntu-latest")
        );
        assert!(session.apply(old).is_empty());
    }

    #[test]
    fn after_a_download_the_new_image_is_offered_without_another_request() {
        let mut session = Session::new(Arc::new(Mock::without_images()), Jobs::Inline, Words::EN);
        let news = session.act(download());
        assert!(news.iter().any(|item| matches!(item, News::Choices(Ok(choices)) if choices.images[0].alias == "ubuntu-latest")));
    }

    fn download() -> Action {
        Action::Create(crate::host::NewSandbox {
            name: "dev".into(),
            cpu: 2,
            ram_mib: 4096,
            disk_gb: 16,
            image: Some(crate::create::sources(&[])[0].image()),
            network: None,
        })
    }

    #[test]
    fn a_failure_is_said_once_and_keeps_a_finished_download() {
        for downloaded in [false, true] {
            let host = Arc::new(Mock::without_images());
            let failure = if downloaded {
                &host.failure
            } else {
                &host.download_failure
            };
            *failure.lock().unwrap() = Some("no space".into());
            let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
            let news = session.act(download());
            let [News::Failed(issue), News::Read, News::Choices(Ok(choices))] = news.as_slice()
            else {
                panic!("{news:?}");
            };
            assert_eq!(issue.text, "no space");
            assert_eq!(choices.images.len(), usize::from(downloaded));
            assert_eq!(session.making(), None);
            assert!(host.snapshot().unwrap().vms.is_empty());
            assert_eq!(
                host.choices().unwrap().images.len(),
                usize::from(downloaded)
            );
        }
    }

    #[test]
    fn a_read_already_on_its_way_cannot_offer_the_same_action_again() {
        let host = Arc::new(Mock::sample());
        host.state.lock().unwrap().as_mut().unwrap().vms[1].state = VmState::Running;
        let (mut session, asked, replies) = threaded(host.clone());
        let _ = session.refresh();
        let mut reads = 0;
        watch(&*host, &asked, |msg| {
            reads += 1;
            if reads <= 2 {
                let _ = session.act(Action::Stop(reads.to_string()));
                let _ = session.apply(replies.recv().unwrap());
            }
            let _ = session.apply(msg);
            assert_eq!(session.is_busy("1"), reads == 1);
            assert_eq!(session.is_busy("2"), reads == 2);
            reads < 3
        });
        assert_eq!(reads, 3);
    }

    #[test]
    fn a_failed_read_lets_the_service_be_tried_again() {
        let host = Arc::new(Mock::new(Err(Trouble::ServiceOff)));
        let (mut session, asked, replies) = threaded(host.clone());
        let _ = session.act(Action::StartService);
        let _ = session.apply(replies.recv().unwrap());
        let _ = session.apply(Msg::Snapshot(Err(Trouble::ServiceOff)));
        assert!(session.is_busy(SERVICE));
        let _ = session.refresh();
        watch(&*host, &asked, |msg| {
            let _ = session.apply(msg);
            false
        });
        assert!(!session.is_busy(SERVICE));
        assert_eq!(session.state(), Some(&Err(Trouble::ServiceOff)));
    }

    #[test]
    fn an_action_that_outlives_the_watcher_can_be_tried_again() {
        let host = Arc::new(Mock::sample());
        let (mut session, asked, replies) = threaded(host.clone());
        let _ = session.refresh();
        watch(&*host, &asked, |msg| {
            let _ = session.apply(msg);
            false
        });
        drop(asked);
        let _ = session.act(Action::Stop("1".into()));
        let _ = session.apply(replies.recv().unwrap());
        assert!(!session.is_busy("1"));
    }

    #[test]
    fn a_chosen_sandbox_is_remembered_even_when_turned_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let open = || {
            let host = Arc::new(Mock::sample());
            let mut snapshot = host.snapshot().unwrap();
            snapshot.vms[1].state = VmState::Stopped;
            let mut session = Session::new(host, Jobs::Inline, Words::EN);
            session.restore_selection(&crate::settings::Store::at(file.clone()));
            session.read(Ok(snapshot));
            session
        };
        let mut session = open();
        session.choose_next(false);
        assert_eq!(session.chosen().unwrap().state, VmState::Stopped);
        assert_eq!(open().chosen().unwrap().id, session.chosen().unwrap().id);
    }

    #[test]
    fn a_different_host_does_not_replace_the_last_chosen_sandbox() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let host = Arc::new(Mock::sample());
        let all = host.snapshot().unwrap();
        let mut other = all.clone();
        other.vms.retain(|v| v.id != "2");
        let mut session = Session::new(host, Jobs::Inline, Words::EN);
        session.restore_selection(&crate::settings::Store::at(file.clone()));
        session.read(Ok(all.clone()));
        session.choose("2".into());
        session.read(Ok(other.clone()));
        assert_eq!(session.chosen().unwrap().id, "1");
        assert_eq!(
            crate::settings::Store::at(file).last_sandbox().as_deref(),
            Some("2")
        );
        session.read(Ok(all.clone()));
        assert_eq!(session.chosen().unwrap().id, "2");
        session.read(Ok(other));
        session.choose_next(false);
        session.read(Ok(all));
        assert_eq!(session.chosen().unwrap().id, "3");
    }

    #[test]
    fn opening_the_app_prefers_a_running_sandbox_when_the_last_one_is_gone() {
        let host = Arc::new(crate::mock::Mock::sample());
        let mut snapshot = host.snapshot().unwrap();
        snapshot.vms[0].state = VmState::Stopped;
        snapshot.vms[1].state = VmState::Running;
        let wanted = snapshot.vms[1].id.clone();
        let mut session = Session::new(host, Jobs::Inline, Words::EN);
        session.choose("missing".into());
        session.read(Ok(snapshot));
        assert_eq!(session.chosen().unwrap().id, wanted);
    }
}
