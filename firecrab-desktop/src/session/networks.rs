//! An address and the internet setting belong to a network ID. A name is
//! only for display, even while waiting for the sandbox to restart.
use std::{
    net::Ipv4Addr,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};

use super::{Msg, News, Session, Vm, VmState};
use crate::host::Purpose;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub network_id: String,
    pub ipv4: Option<String>,
    pub internet: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Lock {
    pub kind: String,
    pub name: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Network {
    pub id: String,
    pub name: String,
    pub subnet_cidr: String,
    pub internet_enabled: bool,
}

impl Network {
    fn contains(&self, ip: Ipv4Addr) -> bool {
        let Some((base, prefix)) = self.subnet_cidr.split_once('/') else {
            return false;
        };
        let (Ok(base), Ok(prefix)) = (base.parse::<Ipv4Addr>(), prefix.parse::<u8>()) else {
            return false;
        };
        if !(1..=30).contains(&prefix) {
            return false;
        }
        let first = u32::from(base);
        (first.saturating_add(2)..(first | (u32::MAX >> prefix))).contains(&u32::from(ip))
    }
}

#[derive(Clone, Default, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub(super) struct Plan {
    changes: Vec<Update>,
    removed: Vec<String>,
}

#[derive(Clone, PartialEq, Eq, Debug, Serialize, Deserialize)]
struct Update {
    id: String,
    address: Option<String>,
    internet: Option<bool>,
    added: bool,
}

impl Plan {
    pub fn empty(&self) -> bool {
        self.changes.is_empty() && self.removed.is_empty()
    }

    fn between(actual: &[Attachment], rows: &[Attachment]) -> Self {
        let mut plan = Self::default();
        for old in actual {
            if !rows.iter().any(|n| n.network_id == old.network_id) {
                plan.removed.push(old.network_id.clone());
            }
        }
        for row in rows {
            let old = actual.iter().find(|n| n.network_id == row.network_id);
            if old == Some(row) {
                continue;
            }
            plan.changes.push(Update {
                id: row.network_id.clone(),
                address: row
                    .ipv4
                    .clone()
                    .filter(|ip| old.and_then(|o| o.ipv4.as_ref()) != Some(ip)),
                internet: (old.map(|o| o.internet) != Some(row.internet)).then_some(row.internet),
                added: old.is_none(),
            });
        }
        plan
    }

    pub fn args(&self, args: &mut Vec<String>) {
        for id in &self.removed {
            args.extend(["--remove-network".into(), id.clone()]);
        }
        for n in &self.changes {
            let mut arg = n.id.clone();
            if let Some(ip) = &n.address {
                arg.push_str(",address=");
                arg.push_str(ip);
            }
            if let Some(on) = n.internet {
                arg.push_str(if on { ",internet=on" } else { ",internet=off" });
            }
            args.extend(["--network".into(), arg]);
        }
    }

    pub fn apply(&self, rows: &mut Vec<Attachment>) {
        rows.retain(|n| !self.removed.contains(&n.network_id));
        for n in &self.changes {
            if let Some(row) = rows.iter_mut().find(|r| r.network_id == n.id) {
                if let Some(ip) = &n.address {
                    row.ipv4 = Some(ip.clone());
                }
                if let Some(on) = n.internet {
                    row.internet = on;
                }
            } else if n.added {
                rows.push(Attachment {
                    network_id: n.id.clone(),
                    ipv4: n.address.clone(),
                    internet: n.internet.unwrap_or(false),
                });
            }
        }
    }
}

#[derive(Default)]
pub(super) struct Networks {
    list: Vec<Network>,
    last: Option<Instant>,
    reading: bool,
    error: Option<String>,
    pub(super) creating: Option<String>,
}

pub enum Reply {
    List(Result<Vec<Network>, String>),
    Created(String, Form, Result<Network, String>),
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Form {
    pub old: Option<String>,
    pub network: String,
    pub name: String,
    pub address: String,
    pub internet: bool,
}

#[derive(Clone, Serialize)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub address: String,
    pub internet: bool,
    pub offline: bool,
    pub pending: bool,
    pub current: Option<String>,
}

#[derive(Serialize)]
pub struct View {
    pub rows: Vec<Row>,
    pub choices: Vec<Network>,
    pub editable: bool,
    pub add: bool,
    pub reason: Option<String>,
    pub error: Option<String>,
    pub warning: Option<String>,
    pub inherit: bool,
}

impl View {
    pub fn choices<'a>(&'a self, old: Option<&'a str>) -> impl Iterator<Item = &'a Network> {
        self.choices
            .iter()
            .filter(move |n| Some(n.id.as_str()) == old || !self.rows.iter().any(|r| r.id == n.id))
    }
}

impl Session {
    pub fn watch_networks(&mut self, id: &str, now: Instant) -> Vec<News> {
        let page = &mut self.networks;
        if page.reading
            || page.creating.is_some()
            || page
                .last
                .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(10))
        {
            return Vec::new();
        }
        if !self
            .vm(id)
            .is_some_and(|vm| !vm.micro_network_id.is_empty() || vm.networks.is_some())
        {
            return Vec::new();
        }
        self.networks.reading = true;
        self.networks.last = Some(now);
        if let Some(list) = self.host.cached_networks() {
            return self.networks_read(Reply::List(Ok(list)));
        }
        self.job(|host| Msg::Networks(Box::new(Reply::List(host.networks()))))
    }

    pub(super) fn networks_read(&mut self, reply: Reply) -> Vec<News> {
        match reply {
            Reply::List(result) => {
                self.networks.reading = false;
                match result {
                    Ok(list) => {
                        self.networks.list = list;
                        self.networks.error = None;
                    }
                    Err(e) => self.networks.error = Some(e),
                }
            }
            Reply::Created(id, mut form, result) => {
                self.networks.creating = None;
                match result {
                    Err(e) => {
                        self.edits.errors.insert(id, e);
                    }
                    Ok(network) => {
                        form.network = network.id.clone();
                        form.name.clear();
                        self.networks.list.push(network);
                        return self.save_network(&id, form);
                    }
                }
            }
        }
        Vec::new()
    }

    fn network_rows(&self, vm: &Vm) -> Vec<Attachment> {
        let mut rows = vm.networks.clone().unwrap_or_else(|| {
            vec![Attachment {
                network_id: vm.micro_network_id.clone(),
                ipv4: vm.ipv4.clone(),
                internet: vm.egress_policy.as_deref() == Some("internet"),
            }]
        });
        if let Some(wish) = self.edits.pending.get(&vm.id) {
            wish.networks.apply(&mut rows);
        }
        rows
    }

    pub(super) fn network_missing(&self, vm: &Vm) -> bool {
        let Some(wish) = self.edits.pending.get(&vm.id) else {
            return false;
        };
        wish.networks.changes.iter().any(|change| {
            !change.added
                && !vm
                    .networks
                    .iter()
                    .flatten()
                    .any(|a| a.network_id == change.id)
                || self.networks.last.is_some()
                    && !self.networks.reading
                    && self.networks.error.is_none()
                    && !self.networks.list.iter().any(|n| n.id == change.id)
        })
    }

    pub fn dismiss_network_warning(&mut self, id: &str) {
        if let Some(queue) = self.edits.warnings.get_mut(id) {
            queue.pop_front();
            if queue.is_empty() {
                self.edits.warnings.remove(id);
            }
        }
    }

    pub fn stack_reason(&self, vm: &Vm) -> Option<String> {
        vm.stack_managed().then(|| {
            self.words.fill(
                "net.stack",
                &[(
                    "name",
                    vm.network_lock
                        .as_ref()
                        .and_then(|lock| lock.name.as_deref())
                        .unwrap_or_default(),
                )],
            )
        })
    }

    pub(crate) fn knows_network(&self, id: &str) -> bool {
        self.networks.list.iter().any(|n| n.id == id)
            || self.snapshot().is_some_and(|s| {
                s.vms.iter().any(|vm| {
                    vm.micro_network_id == id
                        || vm
                            .networks
                            .iter()
                            .flatten()
                            .any(|card| card.network_id == id)
                })
            })
    }

    pub fn network_view(&self, vm: &Vm) -> View {
        let w = self.words;
        let lock = vm.network_lock.as_ref();
        let reason = match lock.map(|l| l.kind.as_str()) {
            Some("stack") => self.stack_reason(vm),
            Some("setup") => Some(w.t("net.setup").into()),
            Some("firecrab") => Some(w.t("net.managed").into()),
            None if vm.purpose != Purpose::Instance => Some(w.t("net.managed").into()),
            _ => None,
        };
        let mut inherit = false;
        let rows: Vec<_> = self
            .network_rows(vm)
            .into_iter()
            .map(|a| {
                let network = self.networks.list.iter().find(|n| n.id == a.network_id);
                let name = network.map(|n| n.name.clone()).unwrap_or_else(|| {
                    if a.network_id.is_empty() {
                        w.t("field.network").into()
                    } else {
                        a.network_id.clone()
                    }
                });
                let offline = network.is_some_and(|n| !n.internet_enabled);
                let original = vm
                    .networks
                    .iter()
                    .flatten()
                    .find(|n| n.network_id == a.network_id);
                if vm.micro_network_id == a.network_id {
                    inherit = a.internet && !offline;
                }
                let current = original
                    .and_then(|o| o.ipv4.clone())
                    .filter(|ip| a.ipv4.as_ref() != Some(ip));
                let pending = vm.networks.is_some() && original != Some(&a);
                Row {
                    id: a.network_id,
                    name,
                    address: a.ipv4.unwrap_or_default(),
                    internet: a.internet && !offline,
                    offline,
                    pending,
                    current,
                }
            })
            .collect();
        let max = vm.max_networks.unwrap_or_default().min(4);
        let editable = max > 0
            && vm.networks.is_some()
            && vm.purpose == Purpose::Instance
            && lock.is_none()
            && !self.networks.list.is_empty()
            && self.networks.error.is_none();
        let error = if self.network_missing(vm) {
            Some(w.t("net.missing").into())
        } else if let Some(ip) = &vm.guest_ipv4 {
            Some(w.fill("net.guest", &[("ip", ip)]))
        } else {
            self.networks.error.clone()
        };
        View {
            add: editable && rows.len() < max,
            rows,
            choices: self.networks.list.clone(),
            editable,
            reason,
            error,
            warning: self
                .edits
                .warnings
                .get(&vm.id)
                .and_then(|queue| queue.front())
                .cloned(),
            inherit,
        }
    }

    pub fn network_form(&self, id: &str, old: Option<&str>) -> Option<Form> {
        let vm = self.vm(id)?;
        let view = self.network_view(vm);
        if self.is_busy(id) || vm.state.moving() || vm.state == VmState::Unknown || !view.editable {
            return None;
        }
        if let Some(old) = old {
            let row = self
                .network_rows(vm)
                .into_iter()
                .find(|a| a.network_id == old)?;
            return Some(Form {
                old: Some(old.into()),
                network: old.into(),
                address: row.ipv4.unwrap_or_default(),
                internet: row.internet,
                ..Default::default()
            });
        }
        if !view.add {
            return None;
        }
        let network = view
            .choices(None)
            .next()
            .map(|n| n.id.clone())
            .unwrap_or_default();
        Some(Form {
            network,
            internet: view.inherit,
            ..Default::default()
        })
    }

    pub fn network_problem(&self, id: &str, f: &Form) -> Option<&'static str> {
        let w = self.words;
        if self.network_form(id, f.old.as_deref()).is_none() {
            return Some(w.t("guest.invalid"));
        }
        if f.network.is_empty() {
            if !f.address.is_empty() {
                return Some(w.t("net.address"));
            }
            return w.name_problem(&f.name, self.networks.list.iter().any(|n| n.name == f.name));
        }
        let Some(net) = self.networks.list.iter().find(|n| n.id == f.network) else {
            return Some(w.t("net.missing"));
        };
        if let Some(vm) = self.vm(id)
            && f.old.as_ref() != Some(&f.network)
            && self
                .network_rows(vm)
                .iter()
                .any(|n| n.network_id == f.network)
        {
            return Some(w.t("guest.invalid"));
        }
        if !f.address.is_empty() && !f.address.parse().is_ok_and(|ip| net.contains(ip)) {
            return Some(w.t("net.address"));
        }
        None
    }

    pub fn save_network(&mut self, id: &str, form: Form) -> Vec<News> {
        if self.network_problem(id, &form).is_some() {
            return Vec::new();
        }
        if form.network.is_empty() {
            if self.networks.creating.is_some() {
                return Vec::new();
            }
            self.networks.creating = Some(id.into());
            let id = id.to_owned();
            return self.job(move |host| {
                let result = host.create_network(&form.name);
                Msg::Networks(Box::new(Reply::Created(id, form, result)))
            });
        }
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        let mut rows = self.network_rows(vm);
        let old = rows.iter().find(|n| n.network_id == form.network);
        let online = self
            .networks
            .list
            .iter()
            .any(|n| n.id == form.network && n.internet_enabled);
        let internet = if online {
            form.internet
        } else {
            old.is_some_and(|n| n.internet)
        };
        let ipv4 = if form.address.is_empty() {
            old.and_then(|n| n.ipv4.clone())
        } else {
            Some(form.address)
        };
        let row = Attachment {
            network_id: form.network,
            ipv4,
            internet,
        };
        if let Some(pos) = rows
            .iter()
            .position(|r| Some(&r.network_id) == form.old.as_ref())
        {
            rows[pos] = row;
        } else {
            rows.push(row);
        }
        self.stage_networks(id, rows)
    }

    pub fn remove_network(&mut self, id: &str, network: &str) -> Vec<News> {
        if self.network_form(id, Some(network)).is_none() {
            return Vec::new();
        }
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        let mut rows = self.network_rows(vm);
        if rows.len() <= 1 {
            return Vec::new();
        }
        rows.retain(|r| r.network_id != network);
        self.stage_networks(id, rows)
    }

    fn stage_networks(&mut self, id: &str, rows: Vec<Attachment>) -> Vec<News> {
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        let off = vm.state.can_start();
        let mut wish = self.edits.pending.get(id).cloned().unwrap_or_default();
        wish.networks = Plan::between(vm.networks.as_deref().unwrap_or_default(), &rows);
        self.edits.errors.remove(id);
        self.remember_edit(id, wish);
        if off {
            self.restart_edit(id)
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests;
