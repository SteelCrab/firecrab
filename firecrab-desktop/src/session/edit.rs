//! Each face keeps its own unfinished form. Only the fields to apply at the next
//! stop are shared. The rest may have changed since this view was opened.
use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use super::{Msg, News, Session, Vm, VmState};
use crate::host::{Choices, Host};
use crate::plans::Resources;
use crate::words::Words;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Cpu,
    Ram,
    Disk,
}

impl Field {
    pub const ALL: [Self; 3] = [Self::Cpu, Self::Ram, Self::Disk];

    pub fn get(self, vm: &Vm) -> u32 {
        match self {
            Self::Cpu => vm.cpu,
            Self::Ram => vm.ram,
            Self::Disk => vm.disk_gb,
        }
    }

    pub fn text(self, value: u32, words: Words) -> String {
        match self {
            Self::Cpu => words.cpus(value),
            Self::Ram => words.memory(value),
            Self::Disk => words.gb(value),
        }
    }
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Wish {
    #[serde(default, skip_serializing_if = "super::networks::Plan::empty")]
    pub(super) networks: super::networks::Plan,
    #[serde(skip_serializing_if = "Option::is_none")]
    cpu: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    ram: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    disk_gb: Option<u32>,
}

impl Wish {
    pub(crate) fn apply(&self, vm: &mut Vm) {
        vm.cpu = self.cpu.unwrap_or(vm.cpu);
        vm.ram = self.ram.unwrap_or(vm.ram);
        vm.disk_gb = self.disk_gb.unwrap_or(vm.disk_gb);
        if let Some(rows) = &mut vm.networks
            && !self.networks.empty()
        {
            self.networks.apply(rows);
            if let Some(primary) = rows.iter().find(|n| n.internet).or_else(|| rows.first()) {
                vm.micro_network_id.clone_from(&primary.network_id);
                vm.ipv4.clone_from(&primary.ipv4);
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct Opened {
    name: String,
    cpu: u32,
    ram: u32,
    disk_gb: u32,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    pub id: String,
    opened: Opened,
    pub name: String,
    pub cpu: u32,
    pub ram: u32,
    pub disk_gb: u32,
}

impl Draft {
    fn changed(&self, field: Field) -> bool {
        match field {
            Field::Cpu => self.cpu != self.opened.cpu,
            Field::Ram => self.ram != self.opened.ram,
            Field::Disk => self.disk_gb != self.opened.disk_gb,
        }
    }

    pub(crate) fn untouched(&self) -> bool {
        self.name == self.opened.name && !Field::ALL.into_iter().any(|f| self.changed(f))
    }

    fn merge(&self, vm: &Vm, wish: &mut Wish) {
        for (field, slot) in [
            (Field::Cpu, &mut wish.cpu),
            (Field::Ram, &mut wish.ram),
            (Field::Disk, &mut wish.disk_gb),
        ] {
            if self.changed(field) {
                let value = self.get(field);
                *slot = (value != field.get(vm)).then_some(value);
            }
        }
    }

    pub fn get(&self, field: Field) -> u32 {
        match field {
            Field::Cpu => self.cpu,
            Field::Ram => self.ram,
            Field::Disk => self.disk_gb,
        }
    }

    pub fn set(&mut self, field: Field, value: u32) {
        match field {
            Field::Cpu => self.cpu = value,
            Field::Ram => self.ram = value,
            Field::Disk => self.disk_gb = value,
        }
    }
}

#[derive(Default)]
pub struct Change {
    pub(crate) remove: Option<super::ports::Rule>,
    pub(crate) publish: Option<super::ports::Rule>,
    pub(crate) name: Option<String>,
    pub(crate) wish: Wish,
    pub(crate) restart: bool,
}

impl Change {
    pub(crate) fn args(&self, id: &str) -> Vec<String> {
        let mut args = vec!["vm".into(), "update".into(), id.into()];
        if let Some(name) = &self.name {
            args.extend(["--name".into(), name.clone()]);
        }
        for (flag, n) in [
            ("--cpu", self.wish.cpu),
            ("--ram", self.wish.ram),
            ("--disk-gb", self.wish.disk_gb),
        ] {
            if let Some(n) = n {
                args.extend([flag.into(), n.to_string()]);
            }
        }
        self.wish.networks.args(&mut args);
        if let Some(old) = self.remove {
            args.extend([
                "--unpublish".into(),
                format!("{}/{}", old.host, old.protocol.text()),
            ]);
        }
        if let Some(rule) = self.publish {
            args.extend([
                "-p".into(),
                format!("{}:{}/{}", rule.host, rule.guest, rule.protocol.text()),
            ]);
        }
        if self.restart {
            args.push("--restart".into());
        }
        args
    }
}

#[derive(Default)]
pub(super) struct Edits {
    pub(super) pending: HashMap<String, Wish>,
    pub(super) working: HashMap<String, Instant>,
    pub(super) errors: HashMap<String, String>,
    pub(super) warnings: HashMap<String, VecDeque<String>>,
    limits: Option<Resources>,
    reading: bool,
    rejected: Option<String>,
}

pub enum Reply {
    New(usize, Result<Choices, String>, Option<Resources>),
    Limits(Option<Resources>),
    Saved {
        id: String,
        claim: Option<crate::settings::Claim>,
        written: bool,
        restart: bool,
        result: Result<Vec<String>, String>,
    },
}

fn mentions_memory(text: &str) -> bool {
    let line = text.to_ascii_lowercase();
    line.split(|c: char| !c.is_ascii_alphabetic())
        .any(|word| matches!(word, "memory" | "ram" | "mib"))
        || line.contains("power of two")
}

fn limits(host: &dyn Host) -> Option<Resources> {
    let mut json = host.resources()?;
    serde_json::from_value(if json["current"].is_object() {
        json["current"].take()
    } else {
        json["settings"].take()
    })
    .ok()
}

impl Session {
    pub fn load_limits(&mut self) -> Vec<News> {
        if self.edits.reading {
            return Vec::new();
        }
        self.edits.reading = true;
        self.job(|host| Msg::Edit(Reply::Limits(limits(host))))
    }

    // A new form needs both answers before it can offer a valid size.
    pub(crate) fn new_sandbox_choices(&mut self) -> Vec<News> {
        self.choices_request += 1;
        let request = self.choices_request;
        self.job(move |host| {
            let choices = super::try_job(|| host.choices()).flatten();
            Msg::Edit(Reply::New(request, choices, limits(host)))
        })
    }

    pub fn sandbox_rules(&self, minimum: u32) -> crate::sizes::Rules {
        crate::sizes::sandbox(self.edits.limits.as_ref(), minimum)
    }

    pub fn edit_rules(&self, vm: &Vm) -> crate::sizes::Rules {
        let mut rules = self.sandbox_rules(vm.disk_gb);
        let draft = self.draft(vm);
        for (rule, field) in rules.iter_mut().zip(Field::ALL) {
            *rule = rule.with_original(draft.get(field));
        }
        rules
    }

    pub fn memory_error(&self, id: &str) -> Option<&str> {
        self.edits.pending.get(id)?.ram?;
        self.edit_error(id).filter(|s| mentions_memory(s))
    }

    pub(crate) fn take_memory_rejection(&mut self, id: &str) -> bool {
        if self.edits.rejected.as_deref() != Some(id) {
            return false;
        }
        self.edits.rejected = None;
        self.memory_error(id).is_some()
    }

    pub fn draft(&self, vm: &Vm) -> Draft {
        let wish = self.edits.pending.get(&vm.id).cloned().unwrap_or_default();
        let opened = Opened {
            name: vm.name.clone(),
            cpu: wish.cpu.unwrap_or(vm.cpu),
            ram: wish.ram.unwrap_or(vm.ram),
            disk_gb: wish.disk_gb.unwrap_or(vm.disk_gb),
        };
        Draft {
            id: vm.id.clone(),
            name: opened.name.clone(),
            cpu: opened.cpu,
            ram: opened.ram,
            disk_gb: opened.disk_gb,
            opened,
        }
    }

    pub fn pending_edit(&self, id: &str) -> bool {
        self.edits.pending.contains_key(id)
    }

    pub(crate) fn edit_name_problem(&self, draft: &Draft, name: &str) -> Option<&'static str> {
        if name == draft.opened.name {
            return None;
        }
        let taken = self.vm(&draft.id)?.name != name && self.is_taken(name);
        self.words.name_problem(name, taken)
    }

    pub fn edit_problem(&self, draft: &Draft) -> Option<&'static str> {
        let vm = self.vm(&draft.id)?;
        if let Some(problem) = self.edit_name_problem(draft, &draft.name) {
            return Some(problem);
        }
        for (field, rule) in Field::ALL.into_iter().zip(self.edit_rules(vm)) {
            if draft.changed(field) && !rule.accepts(draft.get(field)) {
                return Some(
                    self.words
                        .t(if field == Field::Disk && draft.disk_gb < vm.disk_gb {
                            "edit.shrink"
                        } else {
                            "edit.limit"
                        }),
                );
            }
        }
        None
    }

    pub fn can_save_edit(&self, draft: &Draft) -> bool {
        self.vm(&draft.id).is_some_and(|vm| {
            !self.is_busy(&draft.id)
                && !vm.state.moving()
                && vm.state != VmState::Unknown
                && !draft.untouched()
                && !(vm.stack_managed()
                    && (draft.name != draft.opened.name || draft.changed(Field::Disk)))
                && self.edit_problem(draft).is_none()
        })
    }

    pub(super) fn remember_edit(&mut self, id: &str, wish: Wish) -> bool {
        self.edits.warnings.remove(id);
        let value = (wish != Wish::default()).then_some(wish);
        if self.edits.pending.get(id) == value.as_ref() {
            return true;
        }
        if let Some(store) = &mut self.settings {
            match store.remember_edit(id, value.clone()) {
                Ok(true) => {}
                Ok(false) => {
                    self.read_edits();
                    return false;
                }
                Err(_) => {
                    self.edits
                        .errors
                        .insert(id.into(), self.words.t("settings.save_failed").into());
                    return false;
                }
            }
        }
        if let Some(wish) = value {
            self.edits.pending.insert(id.into(), wish);
        } else {
            self.edits.pending.remove(id);
        }
        true
    }

    pub fn undo_edit(&mut self, id: &str) {
        if self.is_busy(id) {
            return;
        }
        self.edits.errors.remove(id);
        self.remember_edit(id, Wish::default());
    }

    pub(crate) fn rename(&mut self, draft: &Draft) -> Vec<News> {
        let Some(vm) = self.vm(&draft.id) else {
            return Vec::new();
        };
        if vm.name != draft.opened.name || vm.name == draft.name {
            return Vec::new();
        }
        if self.is_busy(&vm.id) || self.opening(&vm.id) || vm.state.moving() {
            return vec![News::Said(self.words.t("web.busy").into(), true)];
        }
        let mut name = self.draft(vm);
        name.name.clone_from(&draft.name);
        if !self.can_save_edit(&name) {
            return Vec::new();
        }
        self.write_edit(
            &draft.id,
            Change {
                name: Some(name.name),
                ..Default::default()
            },
        )
    }

    pub fn save_edit(&mut self, draft: Draft) -> Vec<News> {
        if !self.can_save_edit(&draft) {
            return Vec::new();
        }
        self.read_edits();
        let Some(vm) = self.vm(&draft.id) else {
            return Vec::new();
        };
        let mut wish = self
            .edits
            .pending
            .get(&draft.id)
            .cloned()
            .unwrap_or_default();
        draft.merge(vm, &mut wish);
        let off = vm.state.can_start();
        let name = (draft.opened.name != draft.name && vm.name != draft.name).then_some(draft.name);
        self.edits.errors.remove(&draft.id);
        if !self.remember_edit(&draft.id, wish.clone()) {
            return Vec::new();
        }
        let change = Change {
            name,
            wish: if off { wish } else { Wish::default() },
            restart: false,
            ..Default::default()
        };
        if change.name.is_none() && change.wish == Wish::default() {
            return Vec::new();
        }
        self.write_edit(&draft.id, change)
    }

    pub fn restart_question(&self, id: &str) -> Option<String> {
        use crate::guest::podbag::State;
        let containers = self
            .inside
            .containers(id)
            .known()
            .unwrap_or_default()
            .iter()
            .filter(|c| matches!(c.state, State::Running | State::Starting | State::Paused))
            .count();
        let chats = self.ai.as_ref().map_or(0, |desk| {
            desk.chats(id).iter().filter(|h| h.phase.running()).count()
        });
        (containers + chats > 0).then(|| {
            self.words.fill(
                "edit.confirm",
                &[
                    ("chats", &chats.to_string()),
                    ("containers", &containers.to_string()),
                ],
            )
        })
    }

    pub fn restart_edit(&mut self, id: &str) -> Vec<News> {
        let Some(wish) = self.edits.pending.get(id).cloned() else {
            return Vec::new();
        };
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        if vm.state.moving() || self.is_busy(id) || self.network_missing(vm) {
            return Vec::new();
        }
        if vm.state.can_start() {
            return self.apply_edit(id, wish, false);
        }
        self.check_stop(vec![vm.clone()], super::stopping::After::Restart(wish))
            .unwrap_or_else(|text| vec![News::Said(text.into(), true)])
    }

    pub(super) fn apply_edit(&mut self, id: &str, wish: Wish, restart: bool) -> Vec<News> {
        if restart && wish == Wish::default() {
            self.read_edits();
            let Some(vm) = self.vm(id) else {
                return Vec::new();
            };
            // An answer to the earlier question cannot approve a new edit.
            if self.pending_edit(id) {
                return vec![News::Said(
                    self.words.fill("stop.changed", &[("sandbox", &vm.name)]),
                    true,
                )];
            }
            let power = self.power(vm);
            if power.enabled && power.on {
                return self.restart_unchanged(vm.clone());
            }
            return Vec::new();
        }
        if self.edits.pending.get(id) != Some(&wish)
            || self.is_busy(id)
            || self.vm(id).is_none_or(|vm| self.network_missing(vm))
        {
            return Vec::new();
        }
        self.write_edit(
            id,
            Change {
                wish,
                restart,
                ..Default::default()
            },
        )
    }

    fn write_edit(&mut self, id: &str, change: Change) -> Vec<News> {
        self.edits.errors.remove(id);
        let claim = if change.wish != Wish::default()
            && let Some(store) = &mut self.settings
        {
            match store.claim_edit(id, &change.wish) {
                Ok(Some(claim)) => Some(claim),
                Ok(None) => {
                    self.read_edits();
                    return Vec::new();
                }
                Err(_) => {
                    self.edits
                        .errors
                        .insert(id.into(), self.words.t("settings.save_failed").into());
                    return Vec::new();
                }
            }
        } else {
            None
        };
        self.edits.working.insert(id.into(), Instant::now());
        let id = id.to_owned();
        self.job(move |host| {
            let result = super::try_job(|| host.update_vm(&id, &change)).flatten();
            Msg::Edit(Reply::Saved {
                id,
                claim,
                written: change.wish != Wish::default(),
                restart: change.restart,
                result,
            })
        })
    }

    pub fn edit_error(&self, id: &str) -> Option<&str> {
        self.edits.errors.get(id).map(String::as_str)
    }

    pub fn editing_status(&self, vm: &Vm) -> Option<String> {
        let Some(since) = self.edits.working.get(&vm.id) else {
            return self
                .settings
                .as_ref()
                .is_some_and(|s| s.applying(&vm.id))
                .then(|| self.words.t("edit.saving").into());
        };
        let state = if vm.state.moving() {
            self.words.vm_state(vm.state)
        } else {
            self.words.t("edit.saving")
        };
        Some(format!(
            "{state} · {}",
            self.words.count("unit.seconds", since.elapsed().as_secs())
        ))
    }

    pub(super) fn edited(&mut self, reply: Reply) -> Vec<News> {
        match reply {
            Reply::New(request, choices, limits) => {
                if self.choices_request != request {
                    return Vec::new();
                }
                self.edits.limits = limits;
                vec![News::Choices(choices)]
            }
            Reply::Limits(limits) => {
                self.edits.limits = limits;
                self.edits.reading = false;
                Vec::new()
            }
            Reply::Saved {
                id,
                claim,
                written,
                restart,
                result,
            } => {
                self.edits.working.remove(&id);
                if let (Some(claim), Some(store)) = (claim, &mut self.settings) {
                    match store.finish_edit(&id, claim, result.is_err()) {
                        Ok(true) => self.read_edits(),
                        Ok(false) => {
                            self.read_edits();
                            return self.refresh();
                        }
                        Err(_) => {
                            self.edits
                                .errors
                                .insert(id, self.words.t("settings.save_failed").into());
                            return self.refresh();
                        }
                    }
                } else if written && self.settings.is_none() && result.is_ok() {
                    self.edits.pending.remove(&id);
                }
                match result {
                    Ok(warnings) => {
                        // The stop can fall between two snapshots.
                        if restart && let Some(page) = self.ports.get_mut(&id) {
                            page.reset_scan();
                        }
                        if !warnings.is_empty() {
                            self.edits.warnings.insert(id, warnings.into());
                        }
                    }
                    Err(e) => {
                        let line = e
                            .lines()
                            .find(|line| mentions_memory(line))
                            .or_else(|| e.lines().next())
                            .unwrap_or_default();
                        self.edits.errors.insert(id.clone(), line.to_owned());
                        if self.memory_error(&id).is_some() {
                            self.edits.rejected = Some(id);
                        }
                    }
                }
                self.refresh()
            }
        }
    }

    pub(super) fn read_edits(&mut self) {
        if let Some(store) = &mut self.settings {
            store.refresh();
            let previous = std::mem::take(&mut self.edits.pending);
            for (id, entry) in store.edits() {
                self.edits.pending.insert(id.clone(), entry.wish.clone());
                if entry.failed {
                    self.edits
                        .errors
                        .entry(id.clone())
                        .or_insert_with(|| self.words.t("guest.failed_details").into());
                } else if !self.edits.working.contains_key(id)
                    && (previous.get(id) != Some(&entry.wish) || store.applying(id))
                {
                    self.edits.errors.remove(id);
                }
            }
        }
    }

    pub(super) fn sync_edits(&mut self) -> Vec<News> {
        self.read_edits();
        self.edits.errors.retain(|id, _| {
            self.edits.pending.contains_key(id) || self.edits.working.contains_key(id)
        });
        let mut news = Vec::new();
        for id in self.edits.pending.keys().cloned().collect::<Vec<_>>() {
            if self.is_busy(&id) || self.edit_error(&id).is_some() {
                continue;
            }
            let Some(vm) = self.vm(&id) else {
                continue;
            };
            let draft = self.draft(vm);
            if self.edits.pending[&id].networks.empty()
                && Field::ALL
                    .into_iter()
                    .all(|field| draft.get(field) == field.get(vm))
            {
                self.undo_edit(&id);
            } else if matches!(vm.state, VmState::Created | VmState::Stopped) {
                news.extend(self.restart_edit(&id));
            }
        }
        news
    }
}

#[cfg(test)]
mod tests;
