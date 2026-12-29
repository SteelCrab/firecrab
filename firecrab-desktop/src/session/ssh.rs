//! All three faces send the same requests and display the last explicit GitHub check.
use super::{Msg, Session, try_job};
use crate::words::{Text, Words};
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

mod edit;
pub use edit::{Change, Op, new_key_file};
pub const CONFIG_LINE: &str = "Include ~/.firecrab/ssh/config";
pub const ADD: &str = "https://github.com/settings/ssh/new";
pub const SETTINGS: &str = "https://github.com/settings/keys";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(
    tag = "op",
    content = "target",
    rename_all = "lowercase",
    deny_unknown_fields
)]
pub enum Act {
    List,
    Edit(Box<Change>),
    On(String),
    Off(String),
    Make(String),
    Check(String),
    Remove(String),
}

impl Act {
    pub fn id(&self) -> &str {
        match self {
            Self::List => "list",
            Self::Edit(change) => change.id(),
            Self::On(id) | Self::Off(id) | Self::Make(id) | Self::Check(id) | Self::Remove(id) => {
                id
            }
        }
    }
    pub fn word(&self) -> Text {
        match self {
            Self::List => "word.loading",
            Self::Edit(change) => match change.mode {
                Op::Create | Op::Generate => "sandbox.creating_short",
                Op::Rename | Op::Label | Op::Scope => "edit.saving",
                Op::Forget => "ssh.forgetting",
                Op::Inspect | Op::Suggest => "guest.checking",
                Op::Import | Op::Paste | Op::Connect => "word.loading",
            },
            Self::Make(_) => "sandbox.creating_short",
            Self::On(_) => "power.turning_on",
            Self::Off(_) => "power.turning_off",
            Self::Check(_) => "guest.checking",
            Self::Remove(_) => "ssh.removing",
        }
    }
    fn args(&self) -> Vec<String> {
        let mut args = vec!["ssh-key", "--json"];
        match self {
            Self::List => args.push("list"),
            Self::Edit(change) => return change.args(),
            Self::On(id) => args.extend(["on", "--", id]),
            Self::Off(id) => args.extend(["off", "--", id]),
            Self::Make(id) => args.extend(["github", id, "--new"]),
            Self::Check(id) => args.extend(["github", id, "--check"]),
            Self::Remove(id) => args.extend(["github", id, "--remove"]),
        }
        args.into_iter().map(str::to_owned).collect()
    }
}

#[derive(Default, Clone, Deserialize, Serialize)]
pub struct Key {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub file: String,
    pub identity: Option<String>,
    pub public: Option<String>,
    pub sandboxes: Option<Vec<String>>,
    pub path: String,
    pub name: String,
    pub kind: String,
    pub comment: String,
    pub fingerprint: String,
    pub on: bool,
    pub problem: Option<String>,
}

impl Key {
    pub fn scope(&self, data: &Data, w: Words) -> String {
        if !self.on {
            return w.t("state.off").into();
        }
        match &self.sandboxes {
            None => w.t("containers.all").into(),
            Some(ids) if ids.len() > 2 => w.count("ssh.count", ids.len() as u64),
            Some(ids) => ids
                .iter()
                .map(|id| {
                    data.sandboxes
                        .iter()
                        .find(|v| v.id == *id)
                        .map_or(id.as_str(), |vm| vm.name.as_str())
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }
    pub fn tooltip(&self, w: Words) -> String {
        [
            self.name.clone(),
            self.detail(w),
            self.fingerprint.clone(),
            self.identity.clone().unwrap_or_default(),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
    }

    pub fn detail(&self, w: Words) -> String {
        match self.problem.as_deref() {
            Some("changed") => w.t("ssh.changed").into(),
            Some(_) => w.t("ssh.invalid").into(),
            None if self.comment.is_empty() => self.kind.clone(),
            None => format!("{} · {}", self.kind, self.comment),
        }
    }
    pub fn switch(&self) -> Act {
        if self.on || self.problem.as_deref() == Some("changed") {
            Act::Off(self.path.clone())
        } else {
            Act::On(self.path.clone())
        }
    }

    pub fn usable(&self) -> bool {
        self.problem.as_deref() != Some("invalid")
    }
}

#[derive(Default, Clone, Deserialize, Serialize)]
pub struct Github {
    pub label: Option<String>,
    #[serde(default)]
    pub encrypted: bool,
    #[serde(default)]
    pub imported: bool,
    pub public: String,
    pub name: Option<String>,
    pub checked: Option<u64>,
    pub result: Option<String>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

impl Github {
    pub fn connected(&self) -> bool {
        !self.encrypted && self.result.as_deref() == Some("connected") && self.name.is_some()
    }
    pub fn status(&self, w: Words) -> String {
        if self.encrypted {
            return w.t("ssh.encrypted").into();
        }
        if self.connected() {
            let seconds = now().saturating_sub(self.checked.unwrap_or_default());
            let (unit, size) = match seconds {
                86400.. => ("day", 86400),
                3600.. => ("hour", 3600),
                60.. => ("minute", 60),
                _ => ("second", 1),
            };
            let time = w.container_time(&format!("{} {unit}", seconds / size));
            return format!(
                "● {}",
                w.fill(
                    "ssh.connected",
                    &[
                        ("name", self.name.as_deref().unwrap_or_default()),
                        ("time", &time)
                    ]
                )
            );
        }
        w.t("ssh.unchecked").to_owned()
    }
    pub fn issue(&self) -> Option<Text> {
        match self.result.as_deref() {
            Some("denied") => Some("ssh.denied"),
            Some("network") => Some("ssh.network"),
            Some("hostkey") => Some("ssh.hostkey"),
            Some("auth") => Some("ssh.auth"),
            _ => None,
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Sandbox {
    pub id: String,
    pub name: String,
    pub state: String,
    pub github: Option<Github>,
}
impl Sandbox {
    pub fn running(&self) -> bool {
        self.state == "running"
    }
    pub fn status(&self, w: Words) -> String {
        if !self.running() {
            return w.t("state.off").into();
        }
        self.github
            .as_ref()
            .map(|k| k.status(w))
            .unwrap_or_default()
    }
}

#[derive(Default, Clone, Deserialize)]
pub struct Data {
    #[serde(default)]
    pub version: u8,
    pub id: Option<String>,
    pub inspected: Option<bool>,
    pub suggested: Option<String>,
    pub keys: Vec<Key>,
    pub sandboxes: Vec<Sandbox>,
    pub added: bool,
    #[serde(default)]
    pub already_listed: bool,
    #[serde(default)]
    pub pending: Vec<String>,
}

impl Data {
    pub fn intro(&self, w: Words) -> String {
        let name = self.sandboxes.first().map_or("dev", |v| v.name.as_str());
        w.fill(
            "ssh.purpose",
            &[("command", &format!("ssh {name}.firecrab"))],
        )
    }
}

#[derive(Default)]
pub struct State {
    pub revision: u64,
    pub data: Data,
    pub busy: Option<Act>,
    pub error: Option<(String, Text)>,
    pub notice: Option<Text>,
    snapshot_ids: Option<Vec<String>>,
}

impl State {
    fn refresh_needed(&mut self, vms: &[crate::host::Vm]) -> bool {
        if self.busy.is_some()
            || self
                .snapshot_ids
                .as_ref()
                .is_some_and(|ids| ids.iter().eq(vms.iter().map(|vm| &vm.id)))
        {
            return false;
        }
        self.snapshot_ids = Some(vms.iter().map(|vm| vm.id.clone()).collect());
        true
    }

    pub fn enabled(&self) -> bool {
        self.data.keys.iter().any(|k| k.on)
    }
    pub fn command(&self, id: &str) -> Option<String> {
        if !self.data.keys.iter().any(|k| {
            k.on && k
                .sandboxes
                .as_ref()
                .is_none_or(|ids| ids.iter().any(|s| s == id))
        }) {
            return None;
        }
        let vm = self.data.sandboxes.iter().find(|v| v.id == id)?;
        let unique = self
            .data
            .sandboxes
            .iter()
            .filter(|other| other.name.eq_ignore_ascii_case(&vm.name))
            .count()
            == 1;
        let host = if unique && crate::host::valid_name(&vm.name) {
            &vm.name
        } else {
            &vm.id
        };
        Some(format!("ssh {host}.firecrab"))
    }
    pub fn github(&self, id: &str) -> Option<&Github> {
        self.data
            .sandboxes
            .iter()
            .find(|s| s.id == id)?
            .github
            .as_ref()
    }
    pub fn notice_text(&self, w: Words) -> Option<String> {
        self.notice.map(|key| {
            if !self.data.pending.is_empty() {
                format!(
                    "{} {} · {}",
                    w.t(key),
                    w.t("ssh.revoke"),
                    self.data.pending.join(", ")
                )
            } else {
                w.t(key).to_owned()
            }
        })
    }

    pub fn issue(&self, id: &str) -> Option<Text> {
        self.error
            .as_ref()
            .filter(|(key, _)| key == id)
            .map(|(_, t)| *t)
    }
    fn validate(&self, act: &Act) -> Result<(), Text> {
        if self.busy.is_some() {
            return Err("web.changed");
        }
        let allowed = match act {
            Act::List => true,
            Act::Edit(change) => return change.validate(&self.data),
            Act::On(path) | Act::Off(path) => self
                .data
                .keys
                .iter()
                .any(|k| k.path == *path && k.usable() && k.switch() == *act),
            Act::Make(id) | Act::Check(id) | Act::Remove(id) => {
                self.data.sandboxes.iter().any(|v| {
                    v.id == *id
                        && v.running()
                        && !(matches!(act, Act::Check(_))
                            && v.github.as_ref().is_some_and(|k| k.encrypted))
                        && v.github.is_none() == matches!(act, Act::Make(_))
                })
            }
        };
        allowed.then_some(()).ok_or("web.changed")
    }

    pub(super) fn finish(&mut self, answer: Reply) {
        let Some(act) = self.busy.take() else { return };
        self.revision = self.revision.wrapping_add(1);
        match answer.0 {
            Ok(data) => {
                if data.suggested.is_some() {
                    self.data.suggested = data.suggested;
                    return;
                }
                if data.inspected.is_some() {
                    self.data.inspected = data.inspected;
                    return;
                }
                self.notice = if data.already_listed {
                    Some("ssh.already_listed")
                } else if matches!(&act, Act::Remove(id) if self.github(id).is_some_and(|key| key.imported))
                {
                    Some("ssh.sandbox_only")
                } else if data.added {
                    Some("ssh.added")
                } else if matches!(&act,Act::Edit(c) if c.mode==Op::Forget) {
                    Some("ssh.removed")
                } else if matches!(act, Act::Off(_)) || !data.pending.is_empty() {
                    Some("ssh.off")
                } else {
                    None
                };
                self.data = data;
            }
            Err(message) => self.error = Some((act.id().to_owned(), message)),
        }
    }

    fn example(&self, act: &Act) -> Data {
        let mut data = self.data.clone();
        let first = !self.enabled();
        data.added = false;
        data.already_listed = false;
        data.id = None;
        data.inspected = None;
        data.suggested = None;
        match act {
            Act::Edit(change) => change.example(&mut data),
            Act::On(path) | Act::Off(path) => {
                data.keys
                    .retain(|k| k.path != *path || k.problem.as_deref() != Some("changed"));
                for k in &mut data.keys {
                    if k.path == *path {
                        k.on = matches!(act, Act::On(_));
                        data.added = k.on && first;
                    }
                }
            }
            Act::List => {}
            _ => {
                if let Some(vm) = data.sandboxes.iter_mut().find(|v| v.id == act.id()) {
                    match act {
                        Act::Make(_) => {
                            vm.github = Some(Github {
                                public: format!(
                                    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIFirecrabExampleOnly0000000000000000000000k8Q9 Firecrab {}",
                                    vm.name
                                ),
                                ..Github::default()
                            })
                        }
                        Act::Check(_) => {
                            if let Some(key) = &mut vm.github {
                                key.name = Some("octo-dev".into());
                                key.result = Some("connected".into());
                                key.checked = Some(now().saturating_sub(2 * 86400));
                            }
                        }
                        Act::Remove(_) => vm.github = None,
                        _ => {}
                    }
                }
            }
        }
        data
    }
}

pub struct Reply(Result<Data, Text>);

fn problem(code: &str) -> Text {
    match code {
        "scope" => "ssh.scope_error",
        "duplicate" => "ssh.duplicate",
        "permissions" => "ssh.permissions",
        "putty" => "ssh.putty",
        "private" => "ssh.invalid_private",
        "no_public" => "ssh.no_public",
        "hardware" => "ssh.hardware",
        "passphrase" => "ssh.pass_limit",
        "encrypted" => "ssh.encrypted",
        "changed" => "ssh.changed",
        "invalid" => "ssh.invalid",
        "config" => "ssh.config",
        "exists" => "ssh.exists",
        "package" => "ssh.package",
        "keygen" => "ssh.keygen",
        "service" => "ssh.service",
        "missing" => "ssh.missing",
        "connect" => "apps_no_answer",
        "off" => "guest.off",
        "remote" => "guest.elsewhere",
        "no_key" => "ssh.no_key",
        "github" => "ssh.github_error",
        "account" => "ssh.account_error",
        "retry" => "ssh.retry",
        "ambiguous" => "ssh.ambiguous",
        "revoke" => "ssh.revoke",
        "disabled" => "ssh.enable",
        "name" => "ssh.name_error",
        _ => "ssh.failed",
    }
}

fn run(host: &dyn crate::host::Host, act: &Act) -> Result<Data, Text> {
    let call = |args: &[String]| {
        let input = match act {
            Act::Edit(c) if args.get(2).is_some_and(|v| v != "list") && c.mode == Op::Paste => {
                Some(c.public.as_str())
            }
            Act::Edit(c) if args.iter().any(|v| v == "--passphrase-stdin") => {
                Some(c.passphrase.as_str())
            }
            _ => None,
        };
        let output = host.ssh_key(args, input).ok_or("ssh.service")?;
        if let Some(code) = output["error"].as_str() {
            return Err(problem(code));
        }
        Ok(output)
    };
    let mut value = match (act, call(&act.args())) {
        // The guest already deleted the key. The command pruned its cache.
        (Act::Remove(_), Err("ssh.no_key")) => call(&Act::List.args())?,
        (Act::Make(id), Err("ssh.exists")) => {
            // Another window may have created the key since our last list.
            let args = [
                "ssh-key".into(),
                "--json".into(),
                "github".into(),
                id.clone(),
            ];
            match call(&args) {
                Err("ssh.no_key") => return Err("ssh.exists"),
                answer => answer?,
            }
        }
        (_, result) => result?,
    };
    if matches!(act,Act::Edit(c) if c.mode==Op::Suggest) {
        return Ok(Data {
            suggested: Some(value["suggested"].as_str().ok_or("ssh.failed")?.into()),
            ..Data::default()
        });
    }
    if matches!(act,Act::Edit(c) if c.mode==Op::Inspect) {
        return Ok(Data {
            inspected: Some(value["encrypted"].as_bool().ok_or("ssh.failed")?),
            ..Data::default()
        });
    }
    if value.get("keys").is_none() {
        let already_listed = value["already_listed"] == true;
        value = call(&Act::List.args())?;
        if already_listed {
            value["already_listed"] = true.into();
        }
    }
    serde_json::from_value(value).map_err(|_| "ssh.failed")
}

impl Session {
    pub fn ssh_act(&mut self, act: Act) -> bool {
        if let Err(issue) = self.ssh.validate(&act) {
            if let Act::Edit(change) = &act {
                self.ssh.error = Some((change.id().to_owned(), issue));
            }
            return false;
        }
        self.ssh.data.inspected = None;
        self.ssh.data.suggested = None;
        let mut busy = act.clone();
        if let Act::Edit(c) = &mut busy {
            use zeroize::Zeroize;
            c.passphrase.zeroize();
            c.public.clear();
        }
        self.ssh.busy = Some(busy);
        self.ssh.error = None;
        self.ssh.notice = None;
        if self.sample {
            let data = self.ssh.example(&act);
            self.ssh.finish(Reply(Ok(data)));
        } else {
            let _ = self.job(move |host| {
                Msg::Ssh(Box::new(Reply(
                    try_job(|| run(host, &act)).unwrap_or(Err("ssh.failed")),
                )))
            });
        }
        true
    }

    pub(super) fn sync_ssh(&mut self) {
        let first = self.ssh.snapshot_ids.is_none();
        let vms = self
            .state
            .as_ref()
            .and_then(|state| state.as_ref().ok())
            .map(|snapshot| snapshot.vms.as_slice())
            .unwrap_or_default();
        let changed = self.ssh.refresh_needed(vms);
        if self.sample && first {
            self.ssh.data.version = 2;
            self.ssh.data.keys = [("id_ed25519", "ED25519"), ("work", "RSA 4096")]
                .into_iter()
                .map(|(name, kind)| Key {
                    name: name.into(),
                    file: name.into(),
                    id: name.into(),
                    public: Some("ssh-ed25519 AAAA…".into()),
                    path: name.into(),
                    kind: kind.into(),
                    comment: "dev@example.org".into(),
                    fingerprint: "SHA256:sample".into(),
                    ..Key::default()
                })
                .collect();
        }
        // The main list may point to another host. Only ssh-key list knows local IDs.
        if self.sample {
            self.ssh
                .data
                .sandboxes
                .retain(|v| vms.iter().any(|vm| vm.id == v.id));
        }
        for vm in vms {
            let state = if vm.state == crate::host::VmState::Running {
                "running"
            } else {
                "off"
            };
            if let Some(v) = self.ssh.data.sandboxes.iter_mut().find(|v| v.id == vm.id) {
                v.name = vm.name.clone();
                v.state = state.into();
            } else if self.sample {
                self.ssh.data.sandboxes.push(Sandbox {
                    id: vm.id.clone(),
                    name: vm.name.clone(),
                    state: state.into(),
                    github: None,
                });
            }
        }
        if changed && !self.sample && self.host.ssh_available() {
            self.ssh_act(Act::List);
        }
    }
}

#[cfg(test)]
mod tests;
