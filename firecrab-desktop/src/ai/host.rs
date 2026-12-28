use super::model::private_debug;
use super::*;
use crate::guest::access::Access;
use crate::guest::shell::{Lack, Place, Shell};
use crate::host::Snapshot;
use crate::session::inside::Guests;
use crate::settings;
use crate::words::Words;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, SystemTime};

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub rights: BTreeMap<String, Rights>,
    pub endpoints: BTreeMap<String, String>,
}

pub trait Host: Send + Sync {
    fn open(&self, vm: &str, line: &str) -> io::Result<Child>;
    fn open_tunnel(&self, vm: &str, line: &str, forward: Option<&str>) -> io::Result<Child> {
        if forward.is_some() {
            return Err(io::ErrorKind::Unsupported.into());
        }
        self.open(vm, line)
    }
    fn endpoint(&self, _vm: &str, _p: Provider) -> Option<String> {
        None
    }
    fn save_endpoint(&self, _vm: &str, _p: Provider, _address: Option<String>) {}
    fn update(&self, _snapshot: &Snapshot) {}
    fn on(&self, vm: &str) -> bool;
    fn rights(&self, vm: &str) -> Rights;
    fn save_rights(&self, vm: &str, rights: Rights);
    fn refresh_rights(&self) -> Vec<(String, Rights)> {
        vec![]
    }
}

#[derive(Clone)]
pub struct NewChat {
    pub provider: Provider,
    pub account: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub folder: String,
    pub first: String,
}
impl NewChat {
    pub fn new(provider: Provider, first: impl Into<String>) -> Self {
        Self {
            provider,
            account: None,
            model: None,
            effort: None,
            folder: "/root".into(),
            first: first.into(),
        }
    }
}
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Head {
    pub chat: ChatId,
    pub vm: String,
    pub provider: Provider,
    pub title: String,
    pub folder: String,
    pub session: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub made: SystemTime,
    #[serde(default = "epoch")]
    pub changed: SystemTime,
    pub phase: Phase,
    pub last: String,
    pub asks: usize,
}
fn epoch() -> SystemTime {
    SystemTime::UNIX_EPOCH
}
#[derive(Clone, PartialEq, Eq)]
pub struct Hit {
    pub head: Head,
    pub piece: String,
    /// First match in piece, or 0..0 for a title-only hit.
    pub at: std::ops::Range<usize>,
    /// UTF-8 byte offsets in piece and head.title respectively.
    pub ranges: Vec<std::ops::Range<usize>>,
    pub title_ranges: Vec<std::ops::Range<usize>>,
    pub when: SystemTime,
}
private_debug!(Hit);

impl Head {
    pub fn new(vm: &str, chat: ChatId, new: &NewChat, made: SystemTime) -> Self {
        Self {
            chat,
            vm: vm.into(),
            provider: new.provider,
            title: new.first.trim().chars().take(40).collect(),
            folder: new.folder.clone(),
            session: None,
            model: new.model.clone(),
            effort: new.effort.clone(),
            made,
            changed: made,
            phase: Phase::Idle,
            last: String::new(),
            asks: 0,
        }
    }
    pub(super) fn update(&mut self, s: &Shown) {
        self.phase = s.phase.clone();
        self.asks = s.asks().count();
        self.session.clone_from(&s.session);
        self.model.clone_from(&s.model);
        self.effort.clone_from(&s.effort);
        if let Some(title) = &s.title {
            self.title.clone_from(title);
        }
        if let Some(line) = s.items.iter().rev().find_map(|i| match i {
            Item::Person(s) | Item::Agent(s) => Some(&s.text),
            _ => None,
        }) {
            self.last = line.chars().take(140).collect();
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum News {
    AiAsks {
        vm: String,
        chat: ChatId,
    },
    AiEnded {
        vm: String,
        chat: ChatId,
        how: EndOf,
    },
    AiNeedsOn {
        vm: String,
    },
    AiRights {
        vm: String,
        rights: Rights,
    },
    LoginStopped {
        vm: String,
        provider: Provider,
    },
    LoginFailed {
        vm: String,
        provider: Provider,
        reason: String,
    },
    Login {
        vm: String,
        provider: Provider,
        url: String,
        code: Option<String>,
    },
    Terminal {
        vm: String,
        provider: Provider,
        command: String,
    },
    Problem(&'static str),
    /// Refused because a person holds the screen. The input field says why: see `Desk::blocked`.
    Program(String),
    Prepared {
        vm: String,
        provider: Provider,
        step: Step,
    },
    LoggedIn {
        vm: String,
        provider: Provider,
    },
}
pub enum Msg {
    Catalog(Index),
    Removed(ChatId),
    Saved(ChatId, bool),
    Rights(String, Rights),
    Loaded(Box<History>),
    OpenFailed(ChatId),
    Recheck(String, Provider),
    Notice(Box<News>),
    Fault {
        vm: String,
        provider: Option<Provider>,
        message: String,
    },

    Events {
        chat: ChatId,
        events: Vec<Event>,
    },
    Limits(String, Provider, Vec<Limit>),
    Models {
        vm: String,
        provider: Provider,
        models: Models,
    },
    Agents {
        vm: String,
        agents: Vec<Agent>,
    },
}

#[derive(Clone, PartialEq, Eq, Default)]
pub enum View<T> {
    #[default]
    Loading,
    Off,
    Ready(T),
    Failed(String),
}

pub type Models = Vec<Model>;
#[derive(Clone, PartialEq, Eq)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub efforts: Vec<String>,
    pub standard: bool,
}

impl Model {
    pub fn keep_selected(models: &mut [Self], id: Option<&str>) {
        if models.len() <= 8 {
            return;
        }
        if let Some(selected) = Self::selected(models, id)
            && let Some(at) = models.iter().position(|m| m.id == selected.id)
            && at >= 8
        {
            models.swap(7, at);
        }
    }

    pub fn selected<'a>(models: &'a [Self], id: Option<&str>) -> Option<&'a Self> {
        models
            .iter()
            .find(|m| id.map_or(m.standard, |id| m.id == id))
            .or_else(|| {
                let id = id?;
                let name = super::claude::model_name(id, id);
                models.iter().find(|m| name != id && m.name == name)
            })
    }
}
#[derive(Clone, PartialEq, Eq)]
pub struct Agent {
    pub known: SystemTime,
    pub provider: Provider,
    pub path: Option<String>,
    pub state: Availability,
    pub email: Option<String>,
}
#[derive(Clone, PartialEq, Eq)]
pub enum Availability {
    Unsupported,
    Unchecked,
    Missing,
    Old,
    NoLogin,
    Ready(String),
}
private_debug!(Head, NewChat, News, Msg, Model, Agent, Availability);
impl<T> std::fmt::Debug for View<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("View(..)")
    }
}

struct DesktopHost {
    guests: Arc<Guests>,
    places: RwLock<BTreeMap<String, Place>>,
    settings: Mutex<settings::Store>,
    rights: RwLock<Settings>,
}

impl Desk {
    pub fn desktop(
        settings: settings::Store,
        face: &str,
        guests: Arc<Guests>,
    ) -> Result<Self, Lack> {
        let path = settings.data_folder().ok_or(Lack::Invalid)?.to_owned();
        let host = DesktopHost {
            guests,
            places: RwLock::default(),
            rights: RwLock::new(settings.ai().clone()),
            settings: Mutex::new(settings),
        };
        Ok(Self::connect(Arc::new(host), path, face))
    }
}

impl DesktopHost {
    fn shell(&self) -> io::Result<Arc<Access>> {
        self.guests
            .access()
            .ok_or(io::ErrorKind::NotConnected.into())
    }
}

impl Host for DesktopHost {
    fn update(&self, snapshot: &Snapshot) {
        let shell = self.shell().ok();
        if let Ok(mut places) = self.places.write() {
            for vm in &snapshot.vms {
                let next = Place::from(vm);
                if next.on
                    && places.get(&vm.id).is_some_and(|old| !old.on)
                    && let Some(shell) = &shell
                {
                    shell.started(&next, Duration::ZERO);
                }
            }
            *places = snapshot
                .vms
                .iter()
                .map(|vm| (vm.id.clone(), Place::from(vm)))
                .collect();
        }
    }

    fn on(&self, vm: &str) -> bool {
        self.places
            .read()
            .is_ok_and(|places| places.get(vm).is_some_and(|p| p.on))
    }

    fn rights(&self, vm: &str) -> Rights {
        self.rights
            .read()
            .ok()
            .and_then(|s| s.rights.get(vm).copied())
            .unwrap_or_default()
    }

    fn refresh_rights(&self) -> Vec<(String, Rights)> {
        let Some(latest) = self.settings.lock().ok().and_then(|store| store.disk_ai()) else {
            return vec![];
        };
        let Ok(mut saved) = self.rights.write() else {
            return vec![];
        };
        let mut changes = vec![];
        for (vm, &rights) in &latest.rights {
            if saved.rights.get(vm) != Some(&rights) {
                changes.push((vm.clone(), rights));
            }
        }
        for vm in saved.rights.keys() {
            if !latest.rights.contains_key(vm) {
                changes.push((vm.clone(), Rights::default()));
            }
        }
        *saved = latest;
        changes
    }

    fn save_rights(&self, vm: &str, rights: Rights) {
        if let Ok(mut state) = self.rights.write() {
            state.rights.insert(vm.into(), rights);
        }
        if let Ok(mut settings) = self.settings.lock() {
            settings.set_ai_rights(vm, rights);
        }
    }

    fn save_endpoint(&self, vm: &str, p: Provider, address: Option<String>) {
        if let Ok(mut store) = self.settings.lock() {
            store.set_endpoint(format!("{vm}/{}", p.folder()), address)
        }
    }
    fn endpoint(&self, vm: &str, p: Provider) -> Option<String> {
        let store = self.settings.lock().ok()?;
        store
            .ai()
            .endpoints
            .get(&format!("{vm}/{}", p.folder()))
            .cloned()
    }
    fn open(&self, vm: &str, line: &str) -> io::Result<Child> {
        self.open_tunnel(vm, line, None)
    }
    fn open_tunnel(&self, vm: &str, line: &str, forward: Option<&str>) -> io::Result<Child> {
        let shell = self.shell()?;
        let place = self
            .places
            .read()
            .ok()
            .and_then(|places| places.get(vm).cloned())
            .filter(|p| p.on)
            .ok_or(io::ErrorKind::NotConnected)?;
        if place.address.is_empty() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // Own the transport so closing the chat cannot affect other shell users.
        let base = shell
            .command(&place, &[], true)
            .map_err(|lack| match lack {
                Lack::Starting => io::ErrorKind::WouldBlock,
                Lack::Timeout => io::ErrorKind::TimedOut,
                _ => io::ErrorKind::NotConnected,
            })?;
        ssh_with_forward(&base, line, forward).spawn()
    }
}

#[cfg(test)]
fn ssh(base: &Command, line: &str) -> Command {
    ssh_with_forward(base, line, None)
}
fn ssh_with_forward(base: &Command, line: &str, forward: Option<&str>) -> Command {
    let mut command = Command::new(base.get_program());
    for (name, value) in base.get_envs() {
        if let Some(value) = value {
            command.env(name, value);
        } else {
            command.env_remove(name);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    if let Some(target) = forward {
        command.args([
            "-oClearAllForwardings=no",
            "-oExitOnForwardFailure=yes",
            "-R",
            target,
        ]);
    }
    command.args(
        wire::SSH_OPTIONS
            .iter()
            .filter(|s| forward.is_none() || !s.contains("ClearAllForwardings")),
    );
    for arg in base.get_args() {
        if arg != "-tt" {
            command.arg(arg);
        }
    }
    command
        .arg(line)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

impl Note {
    pub fn words(&self, words: Words) -> String {
        let key = match self {
            Note::Exited(Some(code)) => {
                return words.fill("ai.lost.code", &[("code", &code.to_string())]);
            }
            Note::Exited(None) => "ai.lost.exited",
            Note::Lost => "ai.lost",
            Note::Off => "ai.lost.off",
            Note::StartFailed => "ai.wire.start",
            Note::RightsChanged => "ai.rights.changed",
            Note::Older(n) => return words.fill("ai.older", &[("count", &n.to_string())]),
            Note::Damaged(n) => return words.fill("ai.damaged", &[("count", &n.to_string())]),
            Note::Cut => "ai.cut",
            Note::LegacyControl => return String::new(),
            Note::UnknownRequest => "ai.unknown",
            Note::ProjectServers => "ai.project.servers",
            Note::AskingMode => "ai.asking_mode",
            Note::InvalidKey => "ai.bad_key",
            Note::Quota => "ai.quota",
            Note::RequestFailed => "ai.request_failed",
            Note::Forwarding => "ai.forwarding",
            Note::NoIsolation => "ai.isolation",
            Note::Program(message) => return message.clone(),
        };
        words.t(key).into()
    }
}
pub const RULES_SCOPE: &str = "ai.rules.scope";
pub const READ_ONLY: &str = "ai.rules.read";
pub const FILES_ONLY: &str = "ai.files.only";
pub const LOST: &str = "ai.lost";
pub const DELETED: &str = "ai.deleted";
pub const CUSTOM: &str = "ai.custom";
pub const DISCONNECTED: &str = "ai.disconnected";
pub const INSTALL_NOTICE: &str = "ai.install.notice";
pub const AGENT_OFF: &str = "scene.service.off";
pub const AGENT_RETRY: &str = "word.try_again";
pub const INSTALL_CHECK: &str = "ai.install.check";
pub const INSTALL_DOWNLOAD: &str = "ai.install.download";
pub const INSTALL_PROGRAM: &str = "ai.install.install";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_collapsed_group_of_three_hundred_models_keeps_the_current_choice_visible() {
        let mut models: Models = (0..300)
            .map(|n| Model {
                id: n.to_string(),
                name: n.to_string(),
                standard: n == 299,
                efforts: vec![],
            })
            .collect();
        Model::keep_selected(&mut models, None);
        assert_eq!(models[7].id, "299");
        Model::keep_selected(&mut models, Some("88"));
        assert_eq!(models[7].id, "88");
        assert_eq!(models[6].id, "6");
        assert_eq!(models.len(), 300);
    }

    #[test]
    fn the_desktop_uses_the_current_service_and_reports_a_missing_connection() {
        let dir = tempfile::tempdir().unwrap();
        let guests = crate::session::inside::Guests::at(dir.path().into(), "http://127.0.0.1:5523");
        let host = DesktopHost {
            guests: guests.clone(),
            places: RwLock::default(),
            rights: RwLock::default(),
            settings: Mutex::new(settings::Store::sample()),
        };
        let old = guests.access().unwrap();
        guests.destination(Some("http://127.0.0.1:5524"), None);
        let current = guests.access().unwrap();
        assert!(!Arc::ptr_eq(&old, &current));
        assert!(Arc::ptr_eq(&host.shell().unwrap(), &current));
        guests.destination(None, None);
        host.places.write().unwrap().insert(
            "dev".into(),
            Place {
                on: true,
                ..Place::default()
            },
        );
        assert_eq!(
            host.open("dev", "").unwrap_err().kind(),
            io::ErrorKind::NotConnected
        );
    }

    #[test]
    fn the_chat_keeps_the_pinned_transport_and_sends_one_remote_line() {
        let mut base = Command::new("ssh");
        base.env("LC_ALL", "C");
        base.args([
            "-F",
            "none",
            "-o",
            "StrictHostKeyChecking=yes",
            "-tt",
            "root@guest",
        ]);
        let line = wire::remote_line("/작업/' $", "codex app-server");
        let command = ssh(&base, &line);
        let args = command
            .get_args()
            .map(|s| s.to_str().unwrap())
            .collect::<Vec<_>>();
        assert!(
            command
                .get_envs()
                .any(|(name, value)| name == "LC_ALL" && value == Some("C".as_ref()))
        );
        assert_eq!(&args[..wire::SSH_OPTIONS.len()], wire::SSH_OPTIONS);
        assert!(args.contains(&"StrictHostKeyChecking=yes"));
        assert!(!args.contains(&"-tt"));
        assert_eq!(&args[args.len() - 2..], &["root@guest", line.as_str()]);
    }
}
