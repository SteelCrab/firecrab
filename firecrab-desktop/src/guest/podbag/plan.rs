use sha2::{Digest, Sha256};

use super::*;
use crate::guest::shell::{Lack, Place, clean};

pub(crate) fn name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 1024
        && s.as_bytes()[0].is_ascii_alphanumeric()
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
}

pub(super) fn image(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 1024
        && !s.starts_with('-')
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._-:/@[]".contains(&c))
}

pub(crate) fn path(s: &str) -> bool {
    s.starts_with('/') && !s.contains(':') && clean(s) == s && !s.split('/').any(|p| p == "..")
}

fn reserved(key: &str) -> bool {
    const SHELL: &[&str] = &[
        "PATH",
        "IFS",
        "ENV",
        "SHELLOPTS",
        "PS4",
        "CDPATH",
        "HOME",
        "TMPDIR",
        "UID",
        "EUID",
        "PPID",
        "BASHOPTS",
        "BASH",
        "BASHPID",
        "GROUPS",
        "FUNCNAME",
        "DIRSTACK",
        "PIPESTATUS",
        "RANDOM",
        "SRANDOM",
        "SECONDS",
        "LINENO",
        "EPOCHSECONDS",
        "EPOCHREALTIME",
    ];
    const CLIENT: &[&str] = &[
        "DOCKER_HOST",
        "DOCKER_CONTEXT",
        "DOCKER_CONFIG",
        "COMPOSE_FILE",
        "COMPOSE_PROJECT_NAME",
        "XDG_DATA_HOME",
        "XDG_CACHE_HOME",
        "XDG_CONFIG_HOME",
        "XDG_RUNTIME_DIR",
        "LANG",
        "USER",
        "SHELL",
        "TERM",
        "TERMINAL",
        "TERM_PROGRAM",
        "TMUX",
        "STY",
        "NO_COLOR",
        "KUBECONFIG",
        "SSH_AUTH_SOCK",
        "LISTEN_PID",
        "LISTEN_FDS",
        "USERPROFILE",
        "SystemRoot",
        "APPDATA",
        "LOCALAPPDATA",
        "WSLENV",
        "BENCH_DIR",
    ];
    SHELL.contains(&key)
        || CLIENT.contains(&key)
        || ["LD_", "DYLD_", "PODBAG_", "BASH_", "LC_"]
            .iter()
            .any(|p| key.starts_with(p))
        || matches!(
            key.to_ascii_uppercase().as_str(),
            "ALL_PROXY" | "HTTP_PROXY" | "HTTPS_PROXY" | "NO_PROXY"
        )
}

pub(super) fn validate(act: &Act) -> Result<(), Error> {
    if let Act::Create(c) = act {
        for (key, value) in &c.environment {
            if key.is_empty()
                || key.len() > 128
                || key.as_bytes()[0].is_ascii_digit()
                || !key.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
                || value.contains('\0')
            {
                return Err(Error::Invalid);
            }
            if reserved(key) {
                return Err(Error::Environment(key.clone()));
            }
        }
    }
    let valid = match act {
        Act::Start(n)
        | Act::Stop(n)
        | Act::Restart(n)
        | Act::Remove { name: n, .. }
        | Act::CreateVolume(n)
        | Act::RemoveVolume(n)
        | Act::RemoveNetwork(n)
        | Act::StopProject(n)
        | Act::RemoveProjectData(n) => name(n),
        Act::Rename { name: n, to } => name(n) && name(to),
        Act::Pull(n) | Act::RemoveImage(n) => image(n),
        Act::Up(c) | Act::Down(c) => name(&c.name) && path(&c.file) && !c.file.ends_with('/'),
        Act::Create(c) => {
            name(&c.name)
                && image(&c.image)
                && c.ports.iter().all(|p| {
                    p.inside != 0 && p.outside != 0 && matches!(p.protocol.as_str(), "tcp" | "udp")
                })
                && c.volumes.iter().all(|m| name(&m.name) && path(&m.path))
                && c.data_at.as_deref().is_none_or(path)
                && c.args.iter().all(|s| !s.contains('\0'))
        }
        _ => true,
    };
    valid.then_some(()).ok_or(Error::Invalid)
}

pub(super) fn check_version(version: &str) -> Result<(), Error> {
    if version.is_empty() {
        return Ok(());
    }
    let core = version.split(['-', '+']).next().ok_or(Error::Incomplete)?;
    let mut numbers = core
        .split('.')
        .map(|s| s.parse::<u64>().map_err(|_| Error::Incomplete));
    let mut found = [0; 3];
    for part in &mut found {
        *part = numbers.next().ok_or(Error::Incomplete)??;
    }
    if numbers.next().is_some() {
        return Err(Error::Incomplete);
    }
    if found > [0, 6, 1] {
        return Err(Lack::Newer(version.to_owned()).into());
    }
    Ok(())
}

fn unused(users: &[String]) -> Result<(), Error> {
    if users.is_empty() {
        Ok(())
    } else {
        Err(Error::UsedBy(users.to_vec()))
    }
}

impl Container {
    pub(super) fn row(&self) -> Row {
        Row {
            kind: What::Containers,
            name: self.name.clone(),
            id: self.id.clone(),
            bytes: None,
        }
    }
}

impl Volume {
    fn row(&self) -> Row {
        Row {
            kind: What::Volumes,
            name: self.name.clone(),
            id: format!("{}:{}", self.created, self.stamp),
            bytes: self.bytes,
        }
    }
}

impl Network {
    pub(super) fn row(&self) -> Row {
        Row {
            kind: What::Networks,
            name: self.name.clone(),
            id: self.id.clone(),
            bytes: None,
        }
    }

    fn protected(&self) -> bool {
        matches!(self.name.as_str(), "bridge" | "none" | "host")
    }
}

impl Image {
    fn row(&self) -> Row {
        Row {
            kind: What::Images,
            name: self.name.clone(),
            id: self.id.clone(),
            bytes: Some(self.bytes),
        }
    }
}

pub(super) fn reference(s: &str) -> String {
    let s = s.strip_prefix("docker.io/").unwrap_or(s);
    let s = s.strip_prefix("library/").unwrap_or(s);
    if s.rsplit('/').next().is_some_and(|t| !t.contains(':')) {
        format!("{s}:latest")
    } else {
        s.into()
    }
}

impl Snapshot {
    pub(super) fn users(&mut self) {
        let containers = &self.containers;
        let names = |test: &dyn Fn(&Container) -> bool| {
            containers
                .iter()
                .filter(|c| test(c))
                .map(|c| c.name.clone())
                .collect::<Vec<_>>()
        };
        for v in &mut self.volumes {
            v.used_by = names(&|c| c.volumes.iter().any(|m| m.name == v.name));
        }
        for n in &mut self.networks {
            n.members = names(&|c| c.networks.contains(&n.name));
        }
        for i in &mut self.images {
            i.used_by = names(&|c| {
                [&c.image_id, &c.image].iter().any(|s| {
                    !s.is_empty()
                        && (s.trim_start_matches("sha256:") == i.id.trim_start_matches("sha256:")
                            || reference(s) == reference(&i.name))
                })
            });
        }
    }

    pub(super) fn container(&self, n: &str) -> Result<&Container, Error> {
        self.containers
            .iter()
            .find(|c| c.name == n)
            .ok_or(Error::NotFound)
    }

    pub(super) fn choose(&self, c: &NewContainer) -> Result<Done, Error> {
        let mut next = c.name.clone();
        let mut suffix = 1;
        while self.container(&next).is_ok()
            || (c.data_at.is_some()
                && self
                    .volumes
                    .iter()
                    .any(|v| v.name == format!("{next}-data")))
        {
            suffix += 1;
            next = format!("{}-{suffix}", c.name);
        }
        if !name(&next) || (c.data_at.is_some() && !name(&format!("{next}-data"))) {
            return Err(Error::Invalid);
        }
        let mut ports: Vec<Port> = Vec::new();
        for mut p in c.ports.clone() {
            while self
                .containers
                .iter()
                .filter(|c| matches!(c.state, State::Running | State::Paused))
                .flat_map(|c| c.ports.iter().flatten())
                .chain(ports.iter())
                .any(|used| used.protocol == p.protocol && used.outside == p.outside)
            {
                p.outside = p.outside.checked_add(1).ok_or(Error::NoPort)?;
            }
            ports.push(p);
        }
        Ok(Done {
            name: Some(next),
            ports,
        })
    }

    pub(super) fn plan(&self, vm: &Place, act: &Act) -> Result<Plan, Error> {
        validate(act)?;
        if self.asleep {
            return Err(Lack::Asleep.into());
        }
        if !self.missing.is_empty()
            || self.skipped != 0
                && !matches!(
                    act,
                    Act::Check
                        | Act::Start(_)
                        | Act::Stop(_)
                        | Act::Restart(_)
                        | Act::Pull(_)
                        | Act::CreateVolume(_)
                )
        {
            return Err(Error::Incomplete);
        }
        let mut goes = Vec::new();
        let mut comes = Vec::new();
        let mut extra = String::new();
        match act {
            Act::Prepare | Act::Update => {
                check_version(&self.engine.version)?;
                extra = self.engine.version.clone();
            }
            Act::Check | Act::StartWithSandbox(_) | Act::Pull(_) | Act::CreateVolume(_) => (),
            Act::Create(c) => {
                if c.volumes
                    .iter()
                    .any(|m| !self.volumes.iter().any(|v| v.name == m.name))
                {
                    return Err(Error::NotFound);
                }
                comes.extend(self.choose(c)?.name);
            }
            Act::Start(n) | Act::Stop(n) | Act::Restart(n) | Act::Rename { name: n, .. } => {
                extra = self.container(n)?.id.clone();
                if let Act::Rename { to, .. } = act
                    && self.container(to).is_ok()
                {
                    return Err(Error::Invalid);
                }
            }
            Act::Remove { name, data } => {
                let c = self.container(name)?;
                goes.push(c.row());
                extra = format!("{:?}", c.state);
                if *data && c.ours && c.owner.is_some() {
                    for v in self.volumes.iter().filter(|v| {
                        v.owner == c.owner && c.volumes.iter().any(|m| m.name == v.name)
                    }) {
                        unused(
                            &v.used_by
                                .iter()
                                .filter(|n| *n != name)
                                .cloned()
                                .collect::<Vec<_>>(),
                        )?;
                        goes.push(v.row());
                    }
                }
            }
            Act::RemoveVolume(n) => {
                let v = self
                    .volumes
                    .iter()
                    .find(|v| v.name == *n)
                    .ok_or(Error::NotFound)?;
                unused(&v.used_by)?;
                goes.push(v.row());
            }
            Act::RemoveNetwork(n) => {
                let network = self
                    .networks
                    .iter()
                    .find(|v| v.name == *n)
                    .ok_or(Error::NotFound)?;
                unused(&network.members)?;
                if network.protected() {
                    return Err(Error::Protected);
                }
                goes.push(network.row());
            }
            Act::RemoveImage(n) => {
                let img = self
                    .images
                    .iter()
                    .find(|v| v.name == *n)
                    .ok_or(Error::NotFound)?;
                unused(&img.used_by)?;
                goes.push(img.row());
            }
            Act::Clean(what) => match what {
                What::Containers => goes.extend(
                    self.containers
                        .iter()
                        .filter(|c| matches!(c.state, State::Stopped { .. }))
                        .map(Container::row),
                ),
                What::Volumes => goes.extend(
                    self.volumes
                        .iter()
                        .filter(|v| v.used_by.is_empty())
                        .map(Volume::row),
                ),
                What::Networks => goes.extend(
                    self.networks
                        .iter()
                        .filter(|n| n.members.is_empty() && !n.protected())
                        .map(Network::row),
                ),
                What::Images => goes.extend(
                    self.images
                        .iter()
                        .filter(|i| i.used_by.is_empty())
                        .map(Image::row),
                ),
            },
            Act::StopProject(n) => {
                let mut ids: Vec<_> = self
                    .containers
                    .iter()
                    .filter(|c| c.project.as_ref() == Some(n))
                    .map(|c| &c.id)
                    .collect();
                ids.sort();
                extra = format!("{ids:?}");
            }
            Act::Up(project) => extra = project.file.clone(),
            Act::Down(project) => {
                extra = project.file.clone();
                let owned = Some(&project.name);
                goes.extend(
                    self.containers
                        .iter()
                        .filter(|c| c.project.as_ref() == owned)
                        .map(Container::row),
                );
                for net in self.networks.iter().filter(|n| n.project.as_ref() == owned) {
                    if net.members.iter().any(|n| {
                        goes.iter()
                            .any(|r| r.kind == What::Containers && r.name == *n)
                    }) {
                        unused(
                            &net.members
                                .iter()
                                .filter(|n| {
                                    !goes
                                        .iter()
                                        .any(|r| r.kind == What::Containers && r.name == **n)
                                })
                                .cloned()
                                .collect::<Vec<_>>(),
                        )?;
                        goes.push(net.row());
                    }
                }
            }
            Act::RemoveProjectData(n) => {
                for volume in self
                    .volumes
                    .iter()
                    .filter(|v| v.project.as_ref() == Some(n))
                {
                    unused(&volume.used_by)?;
                    goes.push(volume.row());
                }
            }
        }
        if goes.iter().any(|r| {
            if r.kind == What::Images {
                !image(&r.name)
            } else {
                !name(&r.name)
            }
        }) {
            return Err(Error::Incomplete);
        }
        goes.sort();
        let data = goes.iter().any(|r| r.kind == What::Volumes);
        // The store frees a single image only after its last name disappears.
        let mut remaining = std::collections::HashMap::<&str, usize>::new();
        if matches!(act, Act::RemoveImage(_) | Act::Clean(What::Images)) {
            for image in &self.images {
                *remaining.entry(&image.id).or_default() += 1;
            }
            for row in &mut goes {
                let count = remaining
                    .get_mut(row.id.as_str())
                    .ok_or(Error::Incomplete)?;
                *count -= 1;
                if *count > 0 {
                    row.bytes = Some(0);
                }
            }
        }
        let bytes = goes
            .iter()
            .try_fold(0u64, |sum, row| sum.checked_add(row.bytes?));
        let identity = goes.iter().map(Row::identity).collect::<Vec<_>>();
        let stamp = format!(
            "{:?} {:?} {extra:?} {comes:?} {identity:?}",
            vm.id,
            std::mem::discriminant(act)
        );
        Ok(Plan {
            comes,
            kept: vec![],
            goes,
            data,
            bytes,
            setup: None,
            print: format!("{:x}", Sha256::digest(stamp)),
        })
    }
}

impl Row {
    fn identity(&self) -> (What, &str, &str, Option<u64>) {
        let bytes = if self.kind == What::Volumes {
            None
        } else {
            self.bytes
        };
        (self.kind, &self.name, &self.id, bytes)
    }
}

impl Plan {
    pub(super) fn confirms(&self, other: &Self) -> bool {
        self.print == other.print
            && self.setup == other.setup
            && self.data == other.data
            && (self.data || self.bytes == other.bytes)
            && self.comes == other.comes
            && self.kept == other.kept
            && self
                .goes
                .iter()
                .map(Row::identity)
                .eq(other.goes.iter().map(Row::identity))
    }
}
