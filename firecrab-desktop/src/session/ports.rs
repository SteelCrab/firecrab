//! A listener found in a sandbox is a suggestion. Only the explicit action
//! changes a published rule. Local-only listeners use the existing SSH tunnel.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::time::{Duration, Instant};

use super::{Msg, News, Session, Vm, VmState};
use crate::guest::podbag;
use crate::identity::Target;
use crate::words::Words;
mod scan;
use scan::{Server, free_port, probe};

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Tcp,
    Udp,
}

impl Protocol {
    pub fn text(self) -> &'static str {
        match self {
            Self::Tcp => "tcp",
            Self::Udp => "udp",
        }
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    #[serde(rename = "hostPort")]
    pub host: u16,
    #[serde(rename = "guestPort")]
    pub guest: u16,
    #[serde(default)]
    pub protocol: Protocol,
}

impl Rule {
    pub fn tcp(host: u16, guest: u16) -> Self {
        Self {
            host,
            guest,
            protocol: Protocol::Tcp,
        }
    }
    pub fn key(self) -> (u16, Protocol) {
        (self.host, self.protocol)
    }
    pub fn address(self) -> String {
        format!("127.0.0.1:{}", self.host)
    }
    pub fn label(self) -> String {
        let suffix = if self.protocol == Protocol::Udp {
            " UDP"
        } else {
            ""
        };
        format!("{}  →  {}{suffix}", self.host, self.guest)
    }
}

#[derive(Clone, Serialize)]
pub struct Row {
    pub rule: Option<Rule>,
    pub guest: u16,
    pub found: bool,
    pub program: String,
    pub logo: Option<String>,
    #[serde(
        skip_serializing_if = "Option::is_none",
        serialize_with = "container_mark"
    )]
    pub container: Option<Target>,
    pub local: Option<&'static str>,
    pub free: Option<u16>,
    pub http: bool,
    pub waiting: bool,
    pub error: Option<String>,
    pub retry: Option<Rule>,
}

fn container_mark<S: serde::Serializer>(
    target: &Option<Target>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    target
        .as_ref()
        .map(|t| (&t.key, t.default.value()))
        .serialize(serializer)
}

#[derive(Default)]
pub struct Scan {
    servers: BTreeMap<u16, Server>,
    // None means the relay closed on HEAD. Keep that result too, but do
    // not treat a closed relay as an answer from the service.
    http: HashMap<Rule, Option<bool>>,
}

#[derive(Default)]
pub(super) struct Page {
    last: Option<Instant>,
    reading: bool,
    found: Scan,
    working: Option<Rule>,
    timeout: Option<Rule>,
    error: Option<(Rule, String, Option<Rule>)>,
}

impl Page {
    pub(super) fn reset_scan(&mut self) {
        self.last = None;
        self.reading = false;
        self.found = Scan::default();
        self.timeout = None;
    }
}

pub enum Reply {
    Found(String, Instant, Option<Scan>),
    Saved(
        String,
        Rule,
        Option<Rule>,
        Result<(), (String, Option<Rule>)>,
    ),
    Checked(String, Rule, Option<bool>),
}

fn logo(program: &str) -> Option<String> {
    let key = match program {
        "nodejs" => "node",
        "postgresql" => "postgres",
        "redis-server" => "redis",
        "mysqld" => "mysql",
        "mariadbd" => "mariadb",
        "mongod" => "mongo",
        "httpd" | "apache2" => "apache",
        p if p.starts_with("python") => "python",
        p => p,
    };
    let key = crate::images::known(key).map_or(key, |image| image.logo);
    crate::images::logo(key).map(|_| key.to_owned())
}

impl Session {
    pub fn ports_here(&self) -> bool {
        let guests = self.host.guests();
        guests.sample_podbag().is_some() || guests.access().is_some()
    }

    pub fn port_busy(&self, id: &str) -> bool {
        self.ports.get(id).is_some_and(|p| p.working.is_some())
    }

    pub(super) fn sync_ports(&mut self, vms: &[Vm]) {
        self.ports.retain(|id, page| {
            let Some(vm) = vms.iter().find(|vm| vm.id == *id) else {
                return false;
            };
            if vm.state != VmState::Running {
                page.reset_scan();
                return page.working.is_some() || page.error.is_some();
            }
            page.found
                .http
                .retain(|rule, _| vm.port_forwards.contains(rule));
            if page
                .timeout
                .is_some_and(|rule| !vm.port_forwards.contains(&rule))
            {
                page.timeout = None;
            }
            true
        });
    }

    pub fn watch_ports(&mut self, id: &str, now: Instant) -> Vec<News> {
        let Some(vm) = self.vm(id) else {
            return Vec::new();
        };
        if vm.state != VmState::Running
            || !self.ports_here()
            || self.is_busy(id)
            || self.host.sample_listeners() == Some("")
        {
            return Vec::new();
        }
        if self.ports.get(id).is_some_and(|p| {
            p.reading
                || p.last
                    .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_secs(5))
        }) {
            return Vec::new();
        }
        let vm = vm.clone();
        let reserved = self.reserved_ports();
        let mut skip = self.container_ports(&vm.id);
        if let Some(settings) = &self.settings {
            skip.extend(settings.ignored_ports(&vm.id));
        }
        let page = self.ports.entry(vm.id.clone()).or_default();
        page.reading = true;
        page.last = Some(now);
        let known = page.found.http.clone();
        self.job(move |host| {
            let found = scan::scan(host, &vm, &reserved, &skip, &known);
            Msg::Ports(Box::new(Reply::Found(vm.id, now, found)))
        })
    }

    fn container_ports(&self, id: &str) -> HashSet<u16> {
        self.inside
            .containers(id)
            .known()
            .unwrap_or_default()
            .iter()
            .flat_map(|c| c.ports.iter().flatten())
            .filter(|p| p.protocol == "tcp")
            .map(|p| p.outside)
            .collect()
    }

    fn reserved_ports(&self) -> HashSet<u16> {
        self.snapshot()
            .into_iter()
            .flat_map(|s| &s.vms)
            .flat_map(|vm| &vm.port_forwards)
            .filter(|rule| rule.protocol == Protocol::Tcp)
            .map(|rule| rule.host)
            .collect()
    }

    pub fn ignore_port(&mut self, id: &str, port: u16) {
        if self
            .ports
            .get(id)
            .is_some_and(|page| page.found.servers.contains_key(&port))
            && let Some(store) = &mut self.settings
        {
            store.ignore_port(id, port);
        }
        if let Some(page) = self.ports.get_mut(id)
            && page
                .error
                .as_ref()
                .is_some_and(|(rule, _, _)| rule.guest == port)
        {
            page.error = None;
        }
    }

    pub fn port_rows(&self, vm: &Vm) -> Vec<Row> {
        let blank = Page::default();
        let page = self.ports.get(&vm.id).unwrap_or(&blank);
        let containers = self.inside.containers(&vm.id).known().unwrap_or_default();
        let make = |rule: Option<Rule>, guest: u16| {
            let server = page.found.servers.get(&guest);
            let matches = |other: Rule| rule.map_or(other.guest == guest, |r| r == other);
            let error = page.error.as_ref().filter(|(r, _, _)| matches(*r));
            // A sandbox forward points at the published side of a container port.
            let protocol = rule.map_or(Protocol::Tcp, |r| r.protocol);
            let owner = containers.iter().find(|c| {
                vm.state == VmState::Running
                    && c.state == podbag::State::Running
                    && c.ports
                        .iter()
                        .flatten()
                        .any(|p| p.outside == guest && p.protocol == protocol.text())
            });
            let program = owner.map_or_else(
                || {
                    server
                        .filter(|s| protocol == Protocol::Tcp && s.program != "podbag-shim")
                        .map(|s| s.program.clone())
                        .unwrap_or_default()
                },
                |c| c.name.clone(),
            );
            Row {
                rule,
                guest,
                found: server.is_some(),
                logo: if owner.is_none() {
                    logo(&program)
                } else {
                    None
                },
                container: owner.map(|c| Target::container(&vm.id, &c.name, &c.image)),
                program,
                local: server.and_then(|s| s.local),
                free: server.and_then(|s| s.free),
                http: rule.is_some_and(|r| page.found.http.get(&r) == Some(&Some(true))),
                waiting: page.working.is_some_and(matches),
                error: error.map(|e| e.1.clone()).or_else(|| {
                    rule.filter(|_| rule == page.timeout)
                        .map(|_| self.words.t("ports.timeout").into())
                }),
                retry: error.and_then(|e| e.2),
            }
        };
        let mut rows: Vec<_> = vm
            .port_forwards
            .iter()
            .map(|&rule| make(Some(rule), rule.guest))
            .collect();
        if vm.state == VmState::Running {
            let used = self.container_ports(&vm.id);
            rows.extend(
                page.found
                    .servers
                    .keys()
                    .copied()
                    .filter(|&p| {
                        !vm.port_forwards
                            .iter()
                            .any(|r| r.guest == p && r.protocol == Protocol::Tcp)
                            && !used.contains(&p)
                            && !self
                                .settings
                                .as_ref()
                                .is_some_and(|s| s.ignored_port(&vm.id, p))
                    })
                    .take(3)
                    .map(|p| make(None, p)),
            );
        }
        if let Some(rule) = page.working.or_else(|| page.error.as_ref().map(|e| e.0))
            && !rows.iter().any(|r| r.waiting || r.error.is_some())
        {
            let mut row = make(Some(rule), rule.guest);
            row.rule = None;
            rows.insert(0, row);
        }
        rows
    }

    pub fn can_publish(&self, id: &str, old: Option<Rule>, new: Option<Rule>) -> bool {
        let Some(vm) = self.vm(id) else {
            return false;
        };
        self.ports_here()
            && !self.is_busy(id)
            && !vm.state.moving()
            && old != new
            && old.is_none_or(|r| vm.port_forwards.contains(&r))
            && new.is_none_or(|r| {
                r.host > 0
                    && r.guest > 0
                    && (r.protocol == Protocol::Tcp || cfg!(target_os = "linux"))
                    && !vm
                        .port_forwards
                        .iter()
                        .any(|item| item.key() == r.key() && Some(*item) != old)
            })
    }

    pub fn publish(&mut self, id: &str, old: Option<Rule>, new: Option<Rule>) -> Vec<News> {
        if !self.can_publish(id, old, new) {
            return Vec::new();
        }
        let Some(row) = old.or(new) else {
            return Vec::new();
        };
        let running = self.vm(id).is_some_and(|vm| vm.state == VmState::Running);
        let reserved = self.reserved_ports();
        self.edits.warnings.remove(id);
        let page = self.ports.entry(id.into()).or_default();
        page.working = Some(row);
        page.error = None;
        page.timeout = None;
        let id = id.to_owned();
        self.job(move |host| {
            let change = super::edit::Change {
                remove: old,
                publish: new,
                ..Default::default()
            };
            let result = host.update_vm(&id, &change).map(drop).map_err(|error| {
                let retry = new
                    .filter(|r| {
                        r.protocol == Protocol::Tcp && old.is_none_or(|o| o.key() != r.key())
                    })
                    .and_then(|r| {
                        free_port(r.host, &reserved)
                            .filter(|&n| n != r.host)
                            .map(|host| Rule { host, ..r })
                    });
                (error.lines().next().unwrap_or_default().into(), retry)
            });
            let check = new.filter(|r| running && r.protocol == Protocol::Tcp);
            Msg::Ports(Box::new(Reply::Saved(id, row, check, result)))
        })
    }

    pub(super) fn ports_read(&mut self, reply: Reply) -> Vec<News> {
        match reply {
            Reply::Found(id, started, found) => {
                if let Some(page) = self.ports.get_mut(&id)
                    && page.last == Some(started)
                {
                    page.reading = false;
                    if let Some(scan) = found {
                        if page.timeout.is_some_and(|rule| {
                            scan.http.get(&rule).is_some_and(Option::is_some)
                                || scan.servers.contains_key(&rule.guest)
                        }) {
                            page.timeout = None;
                        }
                        page.found = scan;
                    }
                }
            }
            Reply::Saved(id, row, check, result) => {
                let page = self.ports.entry(id.clone()).or_default();
                if let Err((error, retry)) = result {
                    page.working = None;
                    page.error = Some((row, error, retry));
                    return Vec::new();
                }
                page.working = check;
                page.reading = false;
                page.last = None;
                page.found.http.remove(&row);
                let mut news = self.refresh();
                if let Some(rule) = check {
                    news.extend(self.job(move |host| {
                        let up = if host.guests().sample_podbag().is_some() {
                            Some(matches!(rule.guest, 80 | 3000 | 8080))
                        } else {
                            wait(rule.host)
                        };
                        Msg::Ports(Box::new(Reply::Checked(id, rule, up)))
                    }));
                }
                return news;
            }
            Reply::Checked(id, rule, up) => {
                let running = self.vm(&id).is_some_and(|vm| vm.state == VmState::Running);
                let page = self.ports.entry(id).or_default();
                page.working = None;
                if running {
                    if let Some(http) = up {
                        page.found.http.insert(rule, Some(http));
                    } else {
                        page.timeout = Some(rule);
                    }
                }
            }
        }
        Vec::new()
    }
}

fn wait(port: u16) -> Option<bool> {
    let until = Instant::now() + Duration::from_secs(10);
    while Instant::now() < until {
        if let Some(http) = probe(port) {
            return Some(http);
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    None
}

pub fn number(text: &str) -> Option<u16> {
    if !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|&n| n != 0)
}

pub fn scope(words: Words) -> &'static str {
    words.t(if cfg!(target_os = "linux") {
        "ports.network"
    } else {
        "ports.local"
    })
}

#[cfg(test)]
use scan::parse;
#[cfg(test)]
mod tests;
