use std::collections::HashSet;
use std::process::Command;
use std::sync::Mutex;
use std::time::SystemTime;

use super::super::shell::{End, Lack, Place, Step, Stop};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Running,
    Paused,
    Stopped { code: Option<i32> },
    Starting,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub outside: u16,
    pub inside: u16,
    pub protocol: String,
}

impl Port {
    pub fn tcp(outside: u16, inside: u16) -> Self {
        Self {
            outside,
            inside,
            protocol: "tcp".into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Use {
    /// One hundredth of a percent.
    pub cpu: u32,
    pub memory: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mount {
    pub name: String,
    pub path: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub image_id: String,
    pub state: State,
    pub health: Option<String>,
    /// Status duration from the service. Created is Unix time, not last start.
    pub since: String,
    pub created: u64,
    pub ports: Option<Vec<Port>>,
    pub project: Option<String>,
    pub service: Option<String>,
    pub volumes: Vec<Mount>,
    pub networks: Vec<String>,
    pub ours: bool,
    pub r#use: Option<Use>,
    pub(super) owner: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Image {
    pub name: String,
    pub id: String,
    pub bytes: u64,
    pub created: u64,
    pub used_by: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub created: String,
    pub(super) stamp: String,
    pub bytes: Option<u64>,
    pub used_by: Vec<String>,
    pub project: Option<String>,
    pub(super) owner: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub name: String,
    pub id: String,
    pub subnet: String,
    pub members: Vec<String>,
    pub project: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Member {
    pub name: String,
    pub service: String,
    pub running: bool,
    pub ports: Option<Vec<Port>>,
    pub health: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub name: String,
    pub file: Option<String>,
    pub members: Vec<Member>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Engine {
    pub version: String,
    pub disk_used: Option<u64>,
    pub disk_free: Option<u64>,
    pub limit: Option<u64>,
    pub starts_with_sandbox: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Page {
    #[default]
    Overview,
    /// Visible containers. Only this page requests stats.
    Containers,
    Images,
    Volumes,
    Networks,
    Projects,
    Engine,
    Measure,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub containers: Vec<Container>,
    pub images: Vec<Image>,
    pub volumes: Vec<Volume>,
    pub networks: Vec<Network>,
    pub projects: Vec<Project>,
    pub engine: Engine,
    pub observed: Option<SystemTime>,
    pub asleep: bool,
    /// Invalid rows are omitted from the page. Never use a partial list for a removal.
    pub skipped: usize,
    pub missing: Vec<Page>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Compose {
    pub name: String,
    pub file: String,
}

#[derive(Default)]
pub struct NewContainer {
    pub name: String,
    pub image: String,
    pub ports: Vec<Port>,
    /// Mount an existing named volume, or create name-data for data_at.
    pub volumes: Vec<Mount>,
    pub data_at: Option<String>,
    pub memory: Option<u64>,
    pub args: Vec<String>,
    pub environment: Vec<(String, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Ord, PartialOrd)]
pub enum What {
    Containers,
    Images,
    Volumes,
    Networks,
}

pub enum Act {
    Check,
    Prepare,
    Update,
    StartWithSandbox(bool),
    Create(NewContainer),
    Start(String),
    Stop(String),
    Restart(String),
    Rename { name: String, to: String },
    Remove { name: String, data: bool },
    Pull(String),
    RemoveImage(String),
    CreateVolume(String),
    RemoveVolume(String),
    RemoveNetwork(String),
    Up(Compose),
    StopProject(String),
    Down(Compose),
    RemoveProjectData(String),
    Clean(What),
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Row {
    pub kind: What,
    pub name: String,
    pub id: String,
    pub bytes: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kept {
    pub name: String,
    /// The service may be replaced if its image changes during a rebuild.
    pub rebuild: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Plan {
    /// New service names for Up, or the chosen container name for Create.
    pub comes: Vec<String>,
    /// Existing project containers that can be kept or started.
    pub kept: Vec<Kept>,
    pub goes: Vec<Row>,
    pub data: bool,
    pub bytes: Option<u64>,
    pub print: String,
    pub setup: Option<Box<Setup>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Setup {
    pub from: String,
    pub version: &'static str,
    pub download: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub name: Option<String>,
    pub ports: Vec<Port>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Lack(Lack),
    Changed(Box<Plan>),
    UsedBy(Vec<String>),
    Protected,
    NotFound,
    Invalid,
    Environment(String),
    Incomplete,
    Program(Vec<String>),
    Download(String),
    MissingCurl(String),
    Architecture,
    NoPort,
    Checksum,
}
impl From<Lack> for Error {
    fn from(lack: Lack) -> Self {
        Self::Lack(lack)
    }
}

pub trait Podbag: Send + Sync {
    fn requirements(&self, vm: &Place) -> Result<(), Lack>;
    fn read(&self, vm: &Place, page: Page) -> Result<Snapshot, Lack>;
    fn open(&self, vm: &Place, page: Page) -> Result<Snapshot, Lack> {
        self.read(vm, page)
    }
    fn plan(&self, vm: &Place, act: &Act) -> Result<Plan, Error>;
    fn apply(
        &self,
        vm: &Place,
        act: &Act,
        confirmed: &Plan,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Done, Error>;
    fn logs(&self, vm: &Place, name: &str, stop: &Stop, line: &mut dyn FnMut(String)) -> End;
    fn processes(&self, vm: &Place, name: &str) -> Result<Vec<String>, Error>;
    fn terminal(&self, vm: &Place, name: &str) -> Result<Command, Error>;
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    Page(Page),
    Long,
    Short,
}

impl Act {
    pub(super) fn slot(&self) -> Slot {
        match self {
            Self::Prepare | Self::Update | Self::Pull(_) | Self::Create(_) | Self::Up(_) => {
                Slot::Long
            }
            _ => Slot::Short,
        }
    }
}

#[derive(Default)]
pub(super) struct Slots(Mutex<HashSet<(String, Slot)>>);

impl Slots {
    pub(super) fn enter(&self, vm: &Place, slot: Slot) -> Result<Active<'_>, Lack> {
        let key = (vm.id.clone(), slot);
        if !self.0.lock().map_err(|_| Lack::Busy)?.insert(key.clone()) {
            return Err(Lack::Busy);
        }
        Ok(Active { slots: self, key })
    }
}

pub(super) struct Active<'a> {
    slots: &'a Slots,
    key: (String, Slot),
}

impl Drop for Active<'_> {
    fn drop(&mut self) {
        if let Ok(mut active) = self.slots.0.lock() {
            active.remove(&self.key);
        }
    }
}
