use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use serde::Deserialize;
use serde_json::Value;

use super::*;
use crate::guest::shell::{Lack, Limit, Place, Shell, clean, nonce, sections};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Read {
    Observe,
    Open,
    Action,
}

pub struct Guest<S> {
    pub(super) shell: S,
    pub(super) cache: PathBuf,
    pub(super) slots: Slots,
    last: Mutex<HashMap<String, Snapshot>>,
}

impl<S: Shell> Guest<S> {
    pub fn new(shell: S, cache: impl Into<PathBuf>) -> Self {
        Self {
            shell,
            cache: cache.into(),
            slots: Slots::default(),
            last: Mutex::default(),
        }
    }

    pub(super) fn snapshot(&self, vm: &Place, page: Page, read: Read) -> Result<Snapshot, Lack> {
        let act = read == Read::Action;
        if !vm.on {
            return Err(Lack::Off);
        }
        let _read = if act {
            None
        } else {
            Some(self.slots.enter(vm, Slot::Page(page))?)
        };
        let word = nonce()?;
        let mode = match page {
            _ if act => "act",
            Page::Containers => "stats",
            Page::Measure => "measure",
            _ => "look",
        };
        // Leave time to close and reap an unresponsive SSH client.
        let limit = Limit {
            time: Limit::READ.time - Duration::from_millis(100),
            ..Limit::READ
        };
        let wake = if read == Read::Open {
            "wake"
        } else {
            "observe"
        };
        let result = self
            .shell
            .run(vm, include_str!("read.sh"), &[&word, mode, wake], limit)?;
        match result.code {
            41 => return Err(Lack::Podbag { found: None }),
            44 => {
                return Err(Lack::Podbag {
                    found: String::from_utf8_lossy(&result.out)
                        .split_ascii_whitespace()
                        .nth(1)
                        .map(clean),
                });
            }
            42 if act => return Err(Lack::Asleep),
            42 => {
                let mut rows = self
                    .last
                    .lock()
                    .map_err(|_| Lack::Busy)?
                    .get(&vm.id)
                    .cloned()
                    .ok_or(Lack::Asleep)?;
                rows.asleep = true;
                return Ok(rows);
            }
            0 => (),
            _ => return Err(Lack::NoAnswer(clean(&String::from_utf8_lossy(&result.err)))),
        }
        let mut rows = parse(&String::from_utf8_lossy(&result.out), &word)?;
        rows.observed = Some(SystemTime::now());
        let mut last = self.last.lock().map_err(|_| Lack::Busy)?;
        if let Some(previous) = last.get(&vm.id) {
            for c in &mut rows.containers {
                if c.ports.is_none()
                    && let Some(old) = previous.containers.iter().find(|old| old.id == c.id)
                {
                    c.ports.clone_from(&old.ports);
                }
            }
            for v in &mut rows.volumes {
                if v.bytes.is_none()
                    && let Some(old) = previous.volumes.iter().find(|old| {
                        old.name == v.name
                            && old.created == v.created
                            && old.stamp == v.stamp
                            && !v.stamp.is_empty()
                    })
                {
                    v.bytes = old.bytes;
                }
            }
        }
        rows.projects = projects(&rows.containers, &rows.projects);
        if !act {
            last.insert(vm.id.clone(), rows.clone());
        }
        Ok(rows)
    }
}

fn value(s: &str) -> Option<Value> {
    serde_json::from_str(s).ok()
}
fn text(v: &Value) -> Option<String> {
    let s = v.as_str()?;
    (!s.is_empty() && !s.contains('\u{fffd}') && clean(s) == s).then(|| s.to_owned())
}

fn name(v: &Value) -> Option<String> {
    v.as_str().filter(|s| plan::name(s)).map(str::to_owned)
}
fn label(v: &Value, key: &str) -> Option<String> {
    name(&v["Labels"][key])
}
fn project(v: &Value) -> Option<String> {
    label(v, "io.podbag.compose.project").or_else(|| label(v, "com.docker.compose.project"))
}

#[derive(Deserialize)]
struct Binding {
    #[serde(rename = "PublicPort")]
    outside: u16,
    #[serde(rename = "PrivatePort")]
    inside: u16,
    #[serde(rename = "Type")]
    protocol: String,
}

fn container(v: &Value) -> Option<Container> {
    let status = clean(v["Status"].as_str()?);
    let state = match v["State"].as_str()? {
        "running" => State::Running,
        "paused" => State::Paused,
        "created" | "restarting" => State::Starting,
        "exited" | "stopped" => State::Stopped {
            code: status
                .strip_prefix("Exited (")
                .and_then(|s| s.split_once(')'))
                .and_then(|(code, _)| code.parse().ok()),
        },
        _ => State::Unknown,
    };
    let health = ["healthy", "unhealthy", "health: starting"]
        .into_iter()
        .find(|s| status.ends_with(&format!("({s})")))
        .map(|s| s.trim_start_matches("health: ").into());
    let since = if let Some(up) = status.strip_prefix("Up ") {
        up.split(" (").next().unwrap_or_default()
    } else if let Some(exit) = status.strip_prefix("Exited (") {
        exit.split_once(") ").map_or("", |(_, ago)| ago)
    } else {
        ""
    }
    .to_owned();
    let ports = if matches!(state, State::Running | State::Paused) {
        let entries: Vec<Binding> = serde_json::from_value(v["Ports"].clone()).ok()?;
        Some(
            entries
                .into_iter()
                .map(|p| Port {
                    inside: p.inside,
                    outside: p.outside,
                    protocol: clean(&p.protocol),
                })
                .collect(),
        )
    } else {
        None
    };
    let mut volumes = Vec::new();
    for mount in v["Mounts"].as_array()? {
        if mount["Type"].as_str()? == "volume" {
            volumes.push(Mount {
                name: name(&mount["Name"])?,
                path: clean(mount["Destination"].as_str()?),
            });
        }
    }
    let networks = v["NetworkSettings"]["Networks"]
        .as_object()?
        .keys()
        .map(|k| plan::name(k).then(|| k.clone()))
        .collect::<Option<_>>()?;
    let raw = v["Names"][0].as_str()?;
    let name = raw.strip_prefix('/').unwrap_or(raw).to_owned();
    if !plan::name(&name) {
        return None;
    }
    Some(Container {
        name,
        id: text(&v["Id"]).filter(|s| plan::name(s))?,
        image: v["Image"].as_str().filter(|s| plan::image(s))?.to_owned(),
        image_id: clean(v["ImageID"].as_str()?),
        created: v["Created"].as_u64()?,
        state,
        health,
        since,
        ports,
        volumes,
        networks,
        owner: None,
        ours: false,
        project: project(v),
        service: label(v, "io.podbag.compose.service")
            .or_else(|| label(v, "com.docker.compose.service")),
        r#use: None,
    })
}

fn images(value: &Value, pins: &HashSet<String>, rows: &mut Snapshot) {
    let Some(images) = value.as_array() else {
        rows.missing.push(Page::Images);
        return;
    };
    for image in images {
        let (Some(id), Some(bytes), Some(created)) = (
            text(&image["Id"]),
            image["Size"].as_u64(),
            image["Created"].as_u64(),
        ) else {
            rows.skipped += 1;
            continue;
        };
        let tags = image["RepoTags"].as_array().map_or(&[][..], Vec::as_slice);
        // RepoDigests also includes synthetic names for ordinary tags.
        let digests = image["RepoDigests"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|entry| {
                tags.is_empty()
                    || entry
                        .as_str()
                        .is_none_or(|name| pins.contains(&plan::reference(name)))
            });
        let mut names = tags.iter().chain(digests).peekable();
        if names.peek().is_none() {
            rows.skipped += 1;
        }
        for entry in names {
            let Some(name) = entry.as_str().filter(|n| plan::image(n)) else {
                rows.skipped += 1;
                continue;
            };
            rows.images.push(Image {
                name: name.into(),
                id: id.clone(),
                bytes,
                created,
                used_by: vec![],
            });
        }
    }
}

fn list<T>(
    value: &Value,
    parse: impl Fn(&Value) -> Option<T>,
    page: Page,
    rows: &mut Snapshot,
) -> Vec<T> {
    let Some(values) = value.as_array() else {
        rows.missing.push(page);
        return vec![];
    };
    let output = values.iter().filter_map(parse).collect::<Vec<_>>();
    rows.skipped += values.len() - output.len();
    output
}

fn volume(v: &Value) -> Option<Volume> {
    Some(Volume {
        name: name(&v["Name"])?,
        created: text(&v["CreatedAt"])?,
        owner: label(v, "io.firecrab.owner"),
        project: project(v),
        ..Volume::default()
    })
}

fn network(v: &Value) -> Option<Network> {
    Some(Network {
        name: name(&v["Name"])?,
        id: text(&v["Id"])?,
        subnet: clean(
            v["IPAM"]["Config"][0]["Subnet"]
                .as_str()
                .unwrap_or_default(),
        ),
        project: project(v),
        members: vec![],
    })
}

pub(super) fn size(s: &str) -> Option<u64> {
    let s = s.trim();
    let cut = s
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(s.len());
    let (n, unit) = s.split_at(cut);
    let scale = match unit.trim().to_ascii_lowercase().as_str() {
        "" | "b" => 1.,
        "k" | "kb" => 1e3,
        "m" | "mb" => 1e6,
        "g" | "gb" => 1e9,
        "t" | "tb" => 1e12,
        "kib" => 1024.,
        "mib" => 1048576.,
        "gib" => 1073741824.,
        "tib" => 1099511627776.,
        _ => return None,
    };
    Some((n.parse::<f64>().ok()? * scale).round() as u64)
}

fn stats(rows: &mut [Container], s: &str) {
    for line in s.lines().skip(1) {
        let mut cols = line.split_ascii_whitespace();
        let (Some(id), Some(name), Some(cpu), Some(mem)) =
            (cols.next(), cols.next(), cols.next(), cols.next())
        else {
            continue;
        };
        let Some(cpu) = cpu
            .strip_suffix('%')
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|c| c.is_finite() && *c >= 0.)
        else {
            continue;
        };
        if let Some(c) = rows
            .iter_mut()
            .find(|c| c.name == name && c.id.starts_with(id))
            && let Some(memory) = size(mem)
        {
            c.r#use = Some(Use {
                cpu: (cpu * 100.).round() as u32,
                memory,
            });
        }
    }
}

fn engine(s: &str) -> Option<Engine> {
    let mut lines = s.lines();
    let version = clean(lines.next()?.split_ascii_whitespace().nth(1)?);
    let mut engine = Engine {
        version,
        limit: Some(10 << 30),
        ..Engine::default()
    };
    for line in lines {
        if line == "boot" {
            engine.starts_with_sandbox = true;
        } else if let Some(limit) = line.strip_prefix("limit ") {
            let unit = limit
                .trim()
                .trim_start_matches(|c: char| c.is_ascii_digit() || c == '.')
                .trim();
            engine.limit = match unit {
                "" | "B" | "kB" | "KB" | "MB" | "GB" | "KiB" | "MiB" | "GiB" => size(limit),
                _ => None,
            };
        } else {
            let mut cols = line.split_ascii_whitespace().skip(2);
            engine.disk_used = cols
                .next()
                .and_then(|s| s.parse::<u64>().ok())?
                .checked_mul(1024);
            engine.disk_free = cols
                .next()
                .and_then(|s| s.parse::<u64>().ok())?
                .checked_mul(1024);
        }
    }
    Some(engine)
}

fn projects(rows: &[Container], files: &[Project]) -> Vec<Project> {
    let mut projects = files.to_vec();
    for c in rows {
        let Some(name) = &c.project else { continue };
        let member = Member {
            name: c.name.clone(),
            service: c.service.clone().unwrap_or_default(),
            running: c.state == State::Running,
            ports: c.ports.clone(),
            health: c.health.clone(),
        };
        if let Some(project) = projects.iter_mut().find(|p| p.name == *name) {
            project.members.push(member);
        } else {
            projects.push(Project {
                name: name.clone(),
                members: vec![member],
                file: None,
            });
        }
    }
    projects
}

fn parse(s: &str, word: &str) -> Result<Snapshot, Lack> {
    let parts = sections(s, word)?;
    let part = |name: &str| {
        parts
            .iter()
            .find(|p| p.name == name && p.code == 0)
            .map(|p| p.body)
    };
    let json = |name: &str| part(name).and_then(value);
    let mut rows = Snapshot::default();

    rows.containers = list(
        &json("containers").unwrap_or_default(),
        container,
        Page::Containers,
        &mut rows,
    );
    let pins = part("pins")
        .unwrap_or_default()
        .lines()
        .map(plan::reference)
        .collect();
    images(&json("images").unwrap_or_default(), &pins, &mut rows);
    if parts.iter().any(|p| p.name == "pins" && p.code != 0)
        && !rows.missing.contains(&Page::Images)
    {
        rows.missing.push(Page::Images);
    }
    rows.volumes = list(
        &json("volumes").unwrap_or_default()["Volumes"],
        volume,
        Page::Volumes,
        &mut rows,
    );
    rows.networks = list(
        &json("networks").unwrap_or_default(),
        network,
        Page::Networks,
        &mut rows,
    );
    rows.engine = part("engine").and_then(engine).unwrap_or_else(|| {
        rows.missing.push(Page::Engine);
        Engine::default()
    });
    if let Some(files) = part("files") {
        for line in files.lines() {
            if let Some((name, stamp)) = line
                .strip_prefix("volume\t")
                .and_then(|s| s.split_once('\t'))
                && let Some(v) = rows.volumes.iter_mut().find(|v| v.name == name)
            {
                v.stamp = stamp.into();
            }
            if let Some((id, owner)) = line.strip_prefix("id\t").and_then(|s| s.split_once('\t'))
                && plan::name(owner)
                && let Some(c) = rows.containers.iter_mut().find(|c| c.id == id)
            {
                c.ours = true;
                c.owner = Some(owner.into());
            }
            if let Some((name, path)) = line
                .strip_prefix("project\t")
                .and_then(|s| s.split_once('\t'))
                && plan::name(name)
                && path.starts_with('/')
                && clean(path) == path
            {
                rows.projects.push(Project {
                    name: name.into(),
                    file: Some(path.into()),
                    members: vec![],
                });
            }
        }
    }
    if let Some(stats_text) = part("stats") {
        stats(&mut rows.containers, stats_text);
    }
    if parts.iter().any(|p| p.name == "disk") {
        if let Some(disk) = json("disk")
            && let Some(sizes) = disk["Volumes"].as_array()
        {
            for v in &mut rows.volumes {
                v.bytes = sizes
                    .iter()
                    .find(|a| a["Name"] == v.name)
                    .and_then(|a| a["UsageData"]["Size"].as_u64());
            }
        } else {
            rows.missing.push(Page::Measure);
        }
    }
    rows.users();
    Ok(rows)
}
