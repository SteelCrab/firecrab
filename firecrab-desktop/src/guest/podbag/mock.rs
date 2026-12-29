use std::collections::HashMap;
use std::process::Command;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use sha2::{Digest, Sha256};

use super::*;
use crate::guest::shell::{End, Lack, Part, Place, Step, Stop, nonce};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Switch {
    #[default]
    Normal,
    Never,
    Slow,
    Asleep,
    Missing,
    Old,
    Unhealthy,
    NoProcesses,
    Kernel,
    Changed,
}

#[derive(Default)]
struct Sandbox {
    rows: Snapshot,
    switch: Switch,
    revision: u64,
}

impl Sandbox {
    fn preview(&self, vm: &Place, act: &Act) -> Result<Plan, Error> {
        let mut plan = self.rows.plan(vm, act)?;
        if matches!(act, Act::Prepare | Act::Update) {
            plan.setup = Some(Box::new(Setup {
                from: self.rows.engine.version.clone(),
                version: "0.6.1",
                download: Some(super::prepare::ARM.len),
            }));
        }
        if let Act::Up(p) = act {
            if let Some(current) = self
                .rows
                .projects
                .iter()
                .find(|project| project.name == p.name)
            {
                plan.kept = current
                    .members
                    .iter()
                    .map(|m| Kept {
                        name: m.name.clone(),
                        rebuild: None,
                    })
                    .collect();
            } else {
                plan.comes = project(&p.name, &p.file)
                    .members
                    .into_iter()
                    .map(|m| m.service)
                    .collect();
            }
        }
        if let Act::Down(p) = act
            && let Some(project) = self
                .rows
                .projects
                .iter()
                .find(|project| project.name == p.name)
        {
            plan.goes.extend(project.members.iter().map(|m| Row {
                kind: What::Containers,
                id: format!("mock-{}", m.name),
                name: m.name.clone(),
                bytes: None,
            }));
            if !project.members.is_empty() {
                plan.bytes = None;
            }
        }
        if matches!(act, Act::Up(_) | Act::Down(_)) {
            let stamp = format!(
                "{} {:?} {:?} {:?}",
                plan.print, plan.goes, plan.comes, plan.kept
            );
            plan.print = format!("{:x}", Sha256::digest(stamp));
        }
        if self.revision > 0 {
            plan.print.push_str(&self.revision.to_string());
        }
        Ok(plan)
    }
}

pub struct Mock(Mutex<HashMap<String, Sandbox>>, Slots);

fn container(name: &str, image: &str, port: Option<Port>, cpu: u32, memory: u64) -> Container {
    Container {
        id: format!("mock-{name}"),
        name: name.into(),
        image: image.into(),
        image_id: image.into(),
        state: if port.is_some() {
            State::Running
        } else {
            State::Stopped { code: Some(0) }
        },
        health: (name == "db").then(|| "healthy".into()),
        since: match name {
            "web" => "3 hours 12 minutes",
            "db" => "3 hours",
            "cache" => "",
            _ => "22 minutes",
        }
        .into(),
        created: 0,
        ports: port.map(|p| vec![p]),
        project: None,
        service: None,
        volumes: vec![],
        networks: vec!["firecrab".into()],
        ours: true,
        owner: Some(name.into()),
        r#use: (memory > 0).then_some(Use {
            cpu,
            memory: memory * 1_000_000,
        }),
    }
}

fn volume(name: &str, owner: Option<&str>, mb: u64) -> Volume {
    Volume {
        name: name.into(),
        owner: owner.map(String::from),
        created: format!("mock-{name}"),
        bytes: Some(mb * 1_000_000),
        ..Volume::default()
    }
}

fn project(name: &str, file: &str) -> Project {
    Project {
        name: name.into(),
        file: Some(file.into()),
        members: ["front", "api", "db"]
            .iter()
            .map(|s| Member {
                name: format!("{name}-{s}-1"),
                service: s.to_string(),
                running: true,
                ports: (*s == "front").then(|| vec![Port::tcp(8090, 80)]),
                health: (*s == "db").then(|| "healthy".into()),
            })
            .collect(),
    }
}

fn sample(dev: bool) -> Snapshot {
    let mut rows = Snapshot::default();
    let mut db = container("db", "postgres:17.7", Some(Port::tcp(5432, 5432)), 120, 96);
    db.volumes.push(Mount {
        name: "db-data".into(),
        path: "/var/lib/postgresql/data".into(),
    });
    let mut blog = container("blog", "ghost:6", Some(Port::tcp(2368, 2368)), 20, 131);
    blog.volumes.push(Mount {
        name: "blog-data".into(),
        path: "/var/lib/ghost/content".into(),
    });
    let images = if dev {
        rows.containers = vec![
            container("web", "nginx:1.29", Some(Port::tcp(8080, 80)), 10, 14),
            db,
            container("cache", "redis:8.2", None, 0, 0),
        ];
        rows.volumes = vec![
            volume("db-data", Some("db"), 84),
            volume("old-data", None, 12),
        ];
        rows.projects = vec![project("shop", "/root/work/shop/compose.yaml")];
        vec![
            ("postgres:17.7", 158, 2),
            ("nginx:1.29", 61, 2),
            ("mysql:9.4", 241, 21),
            ("nginx:1.27", 72, 60),
        ]
    } else {
        rows.containers = vec![
            container("api", "node:24", Some(Port::tcp(3000, 3000)), 30, 48),
            blog,
        ];
        rows.volumes = vec![volume("blog-data", Some("blog"), 37)];
        vec![("node:24", 392, 1), ("ghost:6", 214, 1)]
    };
    let now = SystemTime::now();
    let seconds = now
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    rows.observed = Some(now);
    rows.images = images
        .into_iter()
        .map(|(name, mb, days)| Image {
            name: name.into(),
            id: name.into(),
            bytes: mb * 1_000_000,
            created: seconds.saturating_sub(days * 86400),
            ..Image::default()
        })
        .collect();
    rows.networks = vec![Network {
        name: "firecrab".into(),
        id: "mock-network".into(),
        subnet: "10.78.0.0/24".into(),
        ..Network::default()
    }];
    let (version, used, limit) = if dev {
        ("0.6.1", 3_100_000_000, 10_000_000_000)
    } else {
        ("0.6.0", 900_000_000, 6_000_000_000)
    };
    rows.engine = Engine {
        version: version.into(),
        disk_used: Some(used),
        limit: Some(limit),
        disk_free: Some(limit - used),
        starts_with_sandbox: dev,
    };
    rows.users();
    rows
}

impl Mock {
    pub fn sample() -> Self {
        let mut data = HashMap::new();
        for name in ["dev", "build", "web-test", "legacy"] {
            let rows = if matches!(name, "dev" | "build") {
                sample(name == "dev")
            } else {
                Snapshot::default()
            };
            data.insert(
                name.into(),
                Sandbox {
                    rows,
                    ..Sandbox::default()
                },
            );
        }
        Self(Mutex::new(data), Slots::default())
    }

    pub fn set(&self, vm: &Place, switch: Switch) {
        if let Ok(mut data) = self.0.lock() {
            data.entry(vm.name.clone()).or_default().switch = switch;
        }
    }

    fn check(vm: &Place, sandbox: &Sandbox, prepare: bool) -> Result<(), Lack> {
        if !vm.on {
            return Err(Lack::Off);
        }
        if sandbox.switch == Switch::Never {
            return Err(Lack::Timeout);
        }
        if !prepare && sandbox.switch == Switch::Old {
            return Err(Lack::Podbag {
                found: Some("0.6.0".into()),
            });
        }
        if !prepare && (sandbox.switch == Switch::Missing || sandbox.rows.engine.version.is_empty())
        {
            return Err(Lack::Podbag { found: None });
        }
        Ok(())
    }
}

fn change(rows: &mut Snapshot, act: &Act, plan: &Plan) -> Result<Done, Error> {
    let mut done = Done::default();
    match act {
        Act::Prepare | Act::Update => {
            rows.engine.version = "0.6.1".into();
            if matches!(act, Act::Prepare) {
                rows.engine.starts_with_sandbox = true;
            }
        }
        Act::StartWithSandbox(value) => rows.engine.starts_with_sandbox = *value,
        Act::Create(new) => {
            done = rows.choose(new)?;
            let n = done.name.as_deref().ok_or(Error::Invalid)?;
            let mut c = container(n, &new.image, None, 0, 0);
            c.id = nonce()?;
            c.owner = Some(c.id.clone());
            c.ports = Some(done.ports.clone());
            c.state = State::Running;
            c.volumes = new.volumes.clone();
            if let Some(path) = &new.data_at {
                let name = format!("{n}-data");
                rows.volumes.push(volume(&name, Some(&c.id), 0));
                c.volumes.push(Mount {
                    name,
                    path: path.clone(),
                });
            }
            rows.containers.push(c);
            if !rows.images.iter().any(|i| i.name == new.image) {
                rows.images.push(Image {
                    name: new.image.clone(),
                    id: new.image.clone(),
                    ..Image::default()
                });
            }
        }
        Act::Start(n) | Act::Stop(n) | Act::Restart(n) | Act::Rename { name: n, .. } => {
            let c = rows
                .containers
                .iter_mut()
                .find(|c| c.name == *n)
                .ok_or(Error::NotFound)?;
            match act {
                Act::Rename { to, .. } => c.name = to.clone(),
                Act::Stop(_) => {
                    c.state = State::Stopped { code: Some(0) };
                    c.r#use = None;
                }
                _ => c.state = State::Running,
            }
        }
        Act::Pull(n) => {
            if !rows.images.iter().any(|i| i.name == *n) {
                rows.images.push(Image {
                    name: n.clone(),
                    id: n.clone(),
                    ..Image::default()
                });
            }
        }
        Act::CreateVolume(n) => {
            if rows.volumes.iter().any(|v| v.name == *n) {
                return Err(Error::Invalid);
            }
            let mut v = volume(n, None, 0);
            v.created = nonce()?;
            rows.volumes.push(v);
        }
        Act::Up(c) => {
            if let Some(p) = rows.projects.iter_mut().find(|p| p.name == c.name) {
                p.file = Some(c.file.clone());
                for member in &mut p.members {
                    member.running = true;
                }
            } else {
                rows.projects.push(project(&c.name, &c.file));
            }
        }
        Act::StopProject(n) => {
            let p = rows
                .projects
                .iter_mut()
                .find(|p| p.name == *n)
                .ok_or(Error::NotFound)?;
            for member in &mut p.members {
                member.running = false;
            }
        }
        _ => {
            if let Act::Down(c) = act {
                rows.projects.retain(|p| p.name != c.name);
            }
            for r in &plan.goes {
                match r.kind {
                    What::Containers => rows.containers.retain(|c| c.name != r.name),
                    What::Images => rows.images.retain(|i| i.name != r.name),
                    What::Volumes => rows.volumes.retain(|v| v.name != r.name),
                    What::Networks => rows.networks.retain(|n| n.name != r.name),
                }
            }
        }
    }
    rows.users();
    rows.observed = Some(SystemTime::now());
    Ok(done)
}

impl Podbag for Mock {
    fn requirements(&self, vm: &Place) -> Result<(), Lack> {
        let data = self.0.lock().map_err(|_| Lack::Busy)?;
        if data
            .get(&vm.name)
            .is_some_and(|s| s.switch == Switch::Kernel)
        {
            return Err(Lack::Kernel(vec![
                Part::Overlay,
                Part::Bridge,
                Part::Veth,
                Part::Nftables,
            ]));
        }
        Ok(())
    }

    fn read(&self, vm: &Place, page: Page) -> Result<Snapshot, Lack> {
        if page == Page::Containers {
            self.requirements(vm)?;
        }
        let _read = self.1.enter(vm, Slot::Page(page))?;
        let slow = {
            let mut data = self.0.lock().map_err(|_| Lack::Busy)?;
            let sandbox = data.entry(vm.name.clone()).or_default();
            Self::check(vm, sandbox, false)?;
            sandbox.switch == Switch::Slow
        };
        if slow {
            std::thread::sleep(Duration::from_secs(5));
        }
        let data = self.0.lock().map_err(|_| Lack::Busy)?;
        let sandbox = data.get(&vm.name).ok_or(Lack::Invalid)?;
        let mut rows = sandbox.rows.clone();
        if sandbox.switch == Switch::Unhealthy
            && let Some(db) = rows.containers.get_mut(1)
        {
            db.health = Some("unhealthy".into());
        }
        rows.asleep = sandbox.switch == Switch::Asleep;
        Ok(rows)
    }

    fn plan(&self, vm: &Place, act: &Act) -> Result<Plan, Error> {
        if matches!(act, Act::Prepare | Act::Update | Act::Create(_)) {
            self.requirements(vm)?;
        }
        let mut data = self.0.lock().map_err(|_| Lack::Busy)?;
        let sandbox = data.entry(vm.name.clone()).or_default();
        Self::check(vm, sandbox, matches!(act, Act::Prepare | Act::Update))?;
        sandbox.preview(vm, act)
    }

    fn apply(
        &self,
        vm: &Place,
        act: &Act,
        confirmed: &Plan,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Done, Error> {
        let _active = self.1.enter(vm, act.slot())?;
        tell(Step::Checking);
        if matches!(act, Act::Prepare | Act::Update | Act::Create(_)) {
            self.requirements(vm)?;
        }
        if matches!(act, Act::Prepare | Act::Update | Act::Pull(_)) {
            tell(Step::Downloading { part: 0, of: None });
            if stop.asked() {
                return Err(Lack::Stopped.into());
            }
        }
        let mut data = self.0.lock().map_err(|_| Lack::Busy)?;
        let sandbox = data.entry(vm.name.clone()).or_default();
        Self::check(vm, sandbox, matches!(act, Act::Prepare | Act::Update))?;
        if sandbox.switch == Switch::Kernel
            && matches!(
                act,
                Act::Check | Act::Start(_) | Act::Restart(_) | Act::Create(_) | Act::Up(_)
            )
        {
            return Err(Lack::Kernel(vec![
                Part::Overlay,
                Part::Bridge,
                Part::Veth,
                Part::Nftables,
            ])
            .into());
        }
        if sandbox.switch == Switch::Changed {
            sandbox.switch = Switch::Normal;
            sandbox.revision += 1;
            sandbox.rows.volumes.push(volume("new-data", None, 1));
            return Err(Error::Changed(Box::new(sandbox.preview(vm, act)?)));
        }
        let fresh = sandbox.preview(vm, act)?;
        if !fresh.confirms(confirmed) {
            return Err(Error::Changed(Box::new(fresh)));
        }
        if matches!(act, Act::Check) {
            return Ok(Done::default());
        }
        let done = change(&mut sandbox.rows, act, &fresh)?;
        sandbox.switch = Switch::Normal;
        Ok(done)
    }

    fn logs(&self, vm: &Place, name: &str, stop: &Stop, line: &mut dyn FnMut(String)) -> End {
        match self.read(vm, Page::Overview) {
            Err(e) => return End::Failed(e),
            Ok(rows) if rows.container(name).is_err() => return End::Failed(Lack::Invalid),
            Ok(_) => (),
        }
        for text in [
            "10:41:07  GET /            200  612",
            "10:41:07  GET /style.css   200  1840",
            "10:41:09  GET /favicon.ico 404  153",
        ] {
            if stop.asked() {
                return End::Stopped;
            }
            line(text.into());
        }
        End::Code(0)
    }

    fn processes(&self, vm: &Place, name: &str) -> Result<Vec<String>, Error> {
        self.read(vm, Page::Overview)?.container(name)?;
        let data = self.0.lock().map_err(|_| Lack::Busy)?;
        if data
            .get(&vm.name)
            .is_some_and(|s| s.switch == Switch::NoProcesses)
        {
            return Ok(Vec::new());
        }
        Ok(vec!["UID PID PPID CMD".into(), "root 1 0 nginx".into()])
    }

    fn terminal(&self, vm: &Place, name: &str) -> Result<Command, Error> {
        self.read(vm, Page::Overview)?.container(name)?;
        let mut cmd = Command::new(if cfg!(windows) { "cmd.exe" } else { "sh" });
        if cfg!(windows) {
            cmd.args(["/D", "/C", "exit", "0"]);
        } else {
            cmd.args(["-c", "exit 0"]);
        }
        Ok(cmd)
    }
}
