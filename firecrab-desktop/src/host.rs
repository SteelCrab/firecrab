//! What the app knows and what it can ask for, apart from how it is done
//! (`cli::Cli` for real, `mock::Mock` for tests and pictures).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;

use crate::commands::{self, At, Catalog, Choice, End, Form, Line, Output, Stop, Table, Value};

/// A MicroVM of `firecrab vm list --json`. Unknown fields and states are kept out of the
/// way, so a newer service does not break the app.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vm {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub purpose: Purpose,
    pub state: VmState,
    pub template: String,
    pub cpu: u32,
    pub ram: u32,
    pub disk_gb: u32,
    #[serde(default)]
    pub ipv4: Option<String>,
    #[serde(default)]
    pub micro_network_id: String,
    pub networks: Option<Vec<crate::session::networks::Attachment>>,
    pub network_lock: Option<crate::session::networks::Lock>,
    pub guest_ipv4: Option<String>,
    pub egress_policy: Option<String>,
    pub max_networks: Option<usize>,
    #[serde(default)]
    pub port_forwards: Vec<crate::session::ports::Rule>,
    pub last_stop: Option<String>,
    pub previous_shutdown: Option<String>,
    pub network_warning: Option<String>,
    #[serde(
        default,
        rename = "startupTimeline",
        deserialize_with = "startup_error"
    )]
    pub startup_error: Option<String>,
    #[serde(default)]
    pub startup_step: Option<String>,
    pub kernel_version: Option<String>,
    pub kernel_next: Option<String>,
    pub kernel_refused: Option<firecrab_api_types::KernelRefusal>,
    pub kernel_updatable: Option<bool>,
}

#[test]
fn an_older_command_lists_former_members_as_ordinary_sandboxes() {
    let vm: Vm = serde_json::from_value(serde_json::json!({
        "id":"1", "name":"worker", "purpose":"pool", "state":"running",
        "template":"linux", "cpu":1, "ram":512, "diskGb":2
    }))
    .unwrap();
    assert_eq!(vm.purpose, Purpose::Instance);
}

impl Vm {
    pub(crate) fn stack_managed(&self) -> bool {
        self.network_lock
            .as_ref()
            .is_some_and(|lock| lock.kind == "stack")
    }

    pub(crate) fn short_name(&self) -> String {
        self.name.clone()
    }
}

fn startup_error<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<Option<String>, D::Error> {
    #[derive(Deserialize)]
    struct Step {
        outcome: Option<String>,
        detail: Option<String>,
    }
    let steps = Option::<Vec<Step>>::deserialize(reader)?.unwrap_or_default();
    Ok(steps
        .into_iter()
        .rev()
        .find(|step| step.outcome.as_deref() == Some("failed"))
        .and_then(|step| step.detail)
        .filter(|detail| !detail.trim().is_empty())
        .map(|detail| detail.trim().chars().take(300).collect()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Purpose {
    #[default]
    #[serde(alias = "pool")]
    Instance,
    /// Runs for another Firecrab feature.
    #[serde(other)]
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VmState {
    Created,
    Starting,
    Running,
    Pausing,
    Paused,
    Resuming,
    Stopping,
    Stopped,
    Error,
    #[serde(other)]
    Unknown,
}

impl VmState {
    pub fn can_start(self) -> bool {
        matches!(self, Self::Created | Self::Stopped | Self::Error)
    }

    pub(crate) fn turning_on(self) -> bool {
        matches!(self, Self::Starting | Self::Resuming)
    }

    pub(crate) fn heading_to(self, on: bool) -> bool {
        if on {
            self.turning_on() || self == Self::Running
        } else {
            matches!(self, Self::Created | Self::Stopping | Self::Stopped)
        }
    }

    pub fn moving(self) -> bool {
        matches!(
            self,
            Self::Starting | Self::Pausing | Self::Resuming | Self::Stopping
        )
    }
}

/// A row of `firecrab folder list --json`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Folder {
    pub folder: PathBuf,
    pub vm_id: String,
    pub state: String,
    /// The CLI's own sentence about the state.
    pub text: String,
    #[serde(default)]
    pub conflicts: Vec<Conflict>,
    #[serde(default)]
    pub more_conflicts: u64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub path: String,
}

pub(crate) const CONTAINER_KERNEL: [u32; 3] = [7, 3, 11];

#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageRow {
    #[serde(skip)]
    pub pinned_ubuntu: bool,
    pub version: String,
    pub rootfs_size_bytes: u64,
    pub rootfs_sha256: String,
    pub kernel_image: String,
    pub files: Vec<crate::session::imports::File>,
    pub alias: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub min_disk_gb: u32,
    pub kernel_version: Option<String>,
}

#[cfg(test)]
#[test]
fn image_kernel_accepts_two_or_three_numbers_and_a_release_suffix() {
    let parse = |version: &str| {
        ImageRow {
            kernel_version: Some(version.to_owned()),
            ..Default::default()
        }
        .kernel()
    };
    assert_eq!(parse("7.4"), Some([7, 4, 0]));
    assert_eq!(parse("7.4.1+local"), Some([7, 4, 1]));
    assert_eq!(parse("7.3.11-firecrab"), Some(CONTAINER_KERNEL));
    for value in ["7", "7.4.", "7.4.x", "7.4.1.2"] {
        assert!(parse(value).is_none());
    }
}

impl ImageRow {
    pub(crate) fn kernel(&self) -> Option<[u32; 3]> {
        kernel_numbers(self.kernel_version.as_deref()?)
    }
}

pub(crate) fn kernel_numbers(version: &str) -> Option<[u32; 3]> {
    let version = version.split(['-', '+']).next()?;
    let mut parts = version.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    let numbers = [major, minor, patch];
    parts.next().is_none().then_some(numbers)
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub id: String,
    pub name: String,
}

impl Network {
    fn pending(&self) -> bool {
        self.id.is_empty() && self.name == "sandbox"
    }

    pub fn note(&self, words: crate::words::Words) -> Option<&'static str> {
        self.pending().then(|| words.t("sandbox.network_new"))
    }

    pub fn label(&self, words: crate::words::Words) -> String {
        match self.note(words) {
            Some(note) => format!("{} · {note}", self.name),
            None => self.name.clone(),
        }
    }

    pub(crate) fn order(&self) -> u8 {
        match self.name.as_str() {
            "sandbox" => 0,
            name if name.starts_with("workspace-") => 2,
            _ => 1,
        }
    }
}

pub(crate) fn older_service(text: &str) -> bool {
    text.contains("The Firecrab service is older than this command.")
}

/// What the installed command can do. `shell` and `folder` exist on macOS only, and
/// only in newer versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abilities {
    pub shell: bool,
    pub no_folder: bool,
    pub distros: [bool; crate::create::DOWNLOADS.len()],
    pub folder: bool,
    pub orderly_stop: bool,
}

impl Default for Abilities {
    fn default() -> Self {
        Self {
            shell: false,
            no_folder: false,
            distros: [false; crate::create::DOWNLOADS.len()],
            folder: false,
            orderly_stop: true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Snapshot {
    pub abilities: Abilities,
    pub vms: Vec<Vm>,
    pub folders: Vec<Folder>,
    /// The folders could not be read although the sandboxes could.
    pub folder_error: Option<String>,
}

/// Why there is no snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// No `firecrab` command on this computer.
    NoCommand,
    Setup(Box<crate::first::Plan>),
    /// The command works, its service does not answer.
    ServiceOff,
    Other(String),
}

/// The choices of the new sandbox dialog.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choices {
    pub old_service: bool,
    pub images: Vec<ImageRow>,
    pub networks: Vec<Network>,
}

impl Choices {
    pub fn show_network(&self) -> bool {
        self.networks.len() > 1 || self.networks.first().is_some_and(Network::pending)
    }

    pub fn network(&self, index: usize) -> Option<String> {
        if index == 0 {
            return None;
        }
        self.networks.get(index).map(|network| network.id.clone())
    }

    pub(crate) fn ordered(mut self) -> Self {
        self.images
            .sort_by_cached_key(|image| crate::distro::Distro::order(&image.alias));
        self.networks.sort_by_key(Network::order);
        if self
            .networks
            .first()
            .is_none_or(|network| network.name != "sandbox")
        {
            self.networks.insert(
                0,
                Network {
                    id: String::new(),
                    name: "sandbox".into(),
                },
            );
        }
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum SandboxImage {
    Installed(String),
    Download(&'static str, &'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub struct NewSandbox {
    pub name: String,
    pub cpu: u32,
    pub ram_mib: u32,
    pub disk_gb: u32,
    /// A missing choice cannot be submitted.
    pub image: Option<SandboxImage>,
    /// With no choice, try to use or create the sandbox network.
    pub network: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    Computer,
    Sandbox,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    StartService,
    Start(String),
    Stop(String),
    Delete(String),
    Create(NewSandbox),
    Terminal {
        vm: String,
        folder: Option<PathBuf>,
    },
    Connect {
        vm: String,
        folder: PathBuf,
    },
    Disconnect {
        vm: String,
        folder: PathBuf,
    },
    Resolve {
        vm: String,
        file: PathBuf,
        keep: Keep,
    },
}

pub struct UpdateCheck {
    pub path: PathBuf,
    pub report: serde_json::Value,
    pub applied: Option<String>,
}

/// Every call may take long: never on the thread that draws.
pub trait Host: Send + Sync + 'static {
    fn for_browser(
        self: std::sync::Arc<Self>,
        words: crate::words::Words,
    ) -> std::sync::Arc<dyn Host>;
    fn sample_listeners(&self) -> Option<&str> {
        None
    }
    fn sample_data(&self) -> bool {
        false
    }
    fn ssh_available(&self) -> bool {
        false
    }
    fn ssh_key(&self, _args: &[String], _input: Option<&str>) -> Option<serde_json::Value> {
        None
    }
    fn details(&self, path: &str, at: &At) -> crate::plans::Around;
    fn guests(&self) -> std::sync::Arc<crate::session::inside::Guests>;
    fn can_save_files(&self) -> bool {
        false
    }
    fn save_files(&self, _vm: &Vm, _time: std::time::Duration) -> Result<(), crate::guest::Lack> {
        Err(crate::guest::Lack::Elsewhere)
    }
    fn set_words(&self, _words: crate::words::Words) {}
    fn catalog(&self) -> Result<Catalog, String>;
    fn version(&self) -> Option<String>;
    fn cached_networks(&self) -> Option<Vec<crate::session::networks::Network>> {
        None
    }
    fn networks(&self) -> Result<Vec<crate::session::networks::Network>, String>;
    fn create_network(&self, name: &str) -> Result<crate::session::networks::Network, String>;
    fn update_vm(
        &self,
        id: &str,
        change: &crate::session::edit::Change,
    ) -> Result<Vec<String>, String>;
    fn resources(&self) -> Option<serde_json::Value>;
    fn updater(&self) -> Option<PathBuf> {
        None
    }
    fn update_check(&self) -> Result<UpdateCheck, String>;
    /// Cached only. The session reads this on the UI thread after an update check.
    fn cached_abilities(&self) -> Option<Abilities> {
        None
    }
    fn table(&self, path: &str, at: &At) -> Result<Table, String>;
    fn choices_of(&self, kind: Value, at: &At, form: &Form) -> Result<Vec<Choice>, String> {
        commands::choices(self, kind, at, form).map(|(choices, _)| choices)
    }
    fn run(&self, line: &Line, stop: &Stop, send: &mut dyn FnMut(Output)) -> End;
    fn command(&self, line: &Line) -> Result<Command, String>;
    fn open_command(&self, line: &Line) -> Result<(), String>;
    fn snapshot(&self) -> Result<Snapshot, Trouble>;

    fn usage(&self) -> Option<firecrab_api_types::UsageResponse> {
        None
    }
    fn choices(&self) -> Result<Choices, String>;
    fn act(&self, action: &Action) -> Result<(), String> {
        self.act_with_progress(action, &mut |_| {})
    }
    fn follows_imports(&self) -> bool {
        true
    }
    fn kernels(&self) -> Result<crate::session::kernels::List, String>;
    fn change_kernel(
        &self,
        change: &crate::session::kernels::Change,
        stop: &Stop,
        send: &mut dyn FnMut(crate::session::kernels::Event),
    ) -> Result<(), String>;
    fn image_library(&self) -> Result<crate::session::imports::Library, String>;
    fn image_imports(&self) -> Result<Vec<crate::session::imports::Job>, String>;
    fn import_image(
        &self,
        reference: &str,
        progress: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<String, String>;
    fn delete_image(&self, alias: &str) -> Result<(), String>;
    fn act_with_progress(
        &self,
        action: &Action,
        downloaded: &mut dyn FnMut(Option<crate::session::imports::Job>),
    ) -> Result<(), String>;
    /// What `Action::Terminal` runs, for a terminal that is open already: the caller runs it
    /// there and waits for its end.
    fn shell(&self, vm: &str, folder: Option<&Path>) -> Result<Command, String>;
    /// The system's folder dialog.
    fn pick_folder(&self, title: &str) -> Option<PathBuf>;
}

/// The names the app accepts for a sandbox. A name must not read as an option of the
/// command it is given to.
pub fn valid_name(name: &str) -> bool {
    let mut characters = name.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && name.len() <= 63
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// `path` with the home folder as `~`.
pub fn short_path(path: &Path) -> String {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match home.as_deref().map(|home| path.strip_prefix(home)) {
        Some(Ok(rest)) if !rest.as_os_str().is_empty() => {
            format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display())
        }
        _ => path.display().to_string(),
    }
}
