use std::process::Command;
use std::time::{Duration, Instant};

use super::*;
use crate::guest::shell::{
    End, Lack, Limit, Output, Place, Shell, Step, Stop, clean, nonce, quote,
};

pub(super) const WRITE: Limit = Limit {
    time: Duration::from_secs(600),
    bytes: 2 << 20,
};

pub(super) fn checked(output: Output, hidden: &[(String, String)]) -> Result<Vec<u8>, Error> {
    if output.code == 0 {
        return Ok(output.out);
    }
    let mut message = String::from_utf8_lossy(&output.err).into_owned();
    for (_, secret) in hidden {
        for piece in secret.lines().filter(|line| !line.is_empty()) {
            message = message.replace(piece, "…");
        }
    }
    let mut lines: Vec<_> = message
        .lines()
        .rev()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .take(3)
        .map(|s| {
            clean(
                s.trim_start_matches("podbag compose:")
                    .trim_start_matches("podbag:")
                    .trim_start(),
            )
        })
        .collect();
    lines.reverse();
    Err(Error::Program(lines))
}

/// The shell of a container, as a terminal opens it.
pub(crate) fn exec(name: &str) -> [&str; 5] {
    ["podbag", "exec", "-it", name, "/bin/sh"]
}

impl<S: Shell> Guest<S> {
    pub(super) fn run(&self, vm: &Place, script: &str, args: &[&str]) -> Result<Vec<u8>, Error> {
        checked(self.shell.run(vm, script, args, WRITE)?, &[])
    }

    fn read_page(&self, vm: &Place, page: Page, read: super::read::Read) -> Result<Snapshot, Lack> {
        if page == Page::Containers {
            self.requirements(vm)?;
        }
        let result = self.snapshot(vm, page, read);
        if page != Page::Containers && matches!(result, Err(Lack::Podbag { .. })) {
            self.requirements(vm)?;
        }
        result
    }

    fn preview(&self, vm: &Place, act: &Act) -> Result<(Snapshot, Plan), Error> {
        if !vm.on {
            return Err(Lack::Off.into());
        }
        plan::validate(act)?;
        if matches!(act, Act::Prepare | Act::Update | Act::Create(_)) {
            self.requirements(vm)?;
        }
        let started = Instant::now();
        let rows = if matches!(act, Act::Prepare | Act::Update) {
            let mut rows = Snapshot::default();
            rows.engine.version = self.installed_version(vm)?;
            rows
        } else if matches!(act, Act::StartWithSandbox(_)) {
            Snapshot::default()
        } else {
            self.snapshot(vm, Page::Overview, super::read::Read::Action)?
        };
        let mut preview = rows.plan(vm, act)?;
        if matches!(act, Act::Prepare | Act::Update) {
            preview.setup = Some(Box::new(self.setup(vm, rows.engine.version.clone())?));
        }
        if preview.goes.iter().any(|r| {
            r.kind == What::Volumes
                && !rows
                    .volumes
                    .iter()
                    .any(|v| v.name == r.name && !v.stamp.is_empty())
        }) {
            return Err(Error::Incomplete);
        }
        if let Act::Up(project) | Act::Down(project) = act {
            self.compose_plan(
                vm,
                project,
                &rows,
                &mut preview,
                matches!(act, Act::Down(_)),
                Limit {
                    time: Limit::READ
                        .time
                        .checked_sub(started.elapsed())
                        .ok_or(Lack::Timeout)?,
                    ..Limit::READ
                },
            )?;
        }
        Ok((rows, preview))
    }

    fn change(
        &self,
        vm: &Place,
        act: &Act,
        confirmed: &Plan,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Done, Error> {
        tell(Step::Checking);
        let (rows, plan) = self.preview(vm, act)?;
        if !plan.confirms(confirmed) {
            return Err(Error::Changed(Box::new(plan)));
        }
        match act {
            Act::Check => self.kernel(vm)?,
            Act::Prepare | Act::Update => self.prepare(vm, &rows.engine.version, stop, tell)?,
            Act::StartWithSandbox(value) => {
                let mode = if *value { "+x" } else { "-x" };
                self.run(
                    vm,
                    "chmod \"$1\" /etc/firecrab/services.d/firecrab-podbag\n",
                    &[mode],
                )?;
            }
            Act::Create(new) => {
                self.kernel(vm)?;
                tell(Step::Starting);
                return self.create(vm, &rows, new);
            }
            Act::Start(n) | Act::Stop(n) | Act::Restart(n) | Act::Rename { name: n, .. } => {
                let id = &rows.container(n)?.id;
                if matches!(act, Act::Start(_) | Act::Restart(_)) {
                    self.kernel(vm)?;
                    tell(Step::Starting);
                }
                let script = match act {
                    Act::Start(_) => "podbag start \"$1\" && remember \"$1\"",
                    Act::Restart(_) => "podbag restart -t 10 \"$1\" && remember \"$1\"",
                    Act::Stop(_) => "podbag stop -t 10 \"$1\" && forget \"$1\"",
                    _ => "podbag rename \"$1\" \"$2\"",
                };
                let to = if let Act::Rename { to, .. } = act {
                    to.as_str()
                } else {
                    ""
                };
                self.run(vm, &format!("{LEDGER}\n{script}\n"), &[id, to])?;
            }
            Act::Pull(n) => {
                tell(Step::Downloading { part: 0, of: None });
                self.pull(vm, n, stop, tell)?;
            }
            Act::CreateVolume(n) => {
                self.run(vm, "podbag volume create \"$1\"\n", &[n])?;
            }
            Act::Up(project) | Act::Down(project) => {
                let up = matches!(act, Act::Up(_));
                if up {
                    self.kernel(vm)?;
                    tell(Step::Starting);
                } else {
                    tell(Step::Removing);
                }
                self.compose(vm, project, up)?;
            }
            Act::StopProject(project) => {
                let mut script = LEDGER.to_owned();
                for c in rows.containers.iter().filter(|c| {
                    c.project.as_ref() == Some(project) && !matches!(c.state, State::Stopped { .. })
                }) {
                    let id = quote(&c.id);
                    script.push_str(&format!("podbag stop -t 10 {id}\nforget {id}\n"));
                }
                self.run(vm, &script, &[])?;
            }
            _ => {
                tell(Step::Removing);
                let mut script = LEDGER.to_owned();
                for row in &plan.goes {
                    let n = quote(&row.name);
                    let id = quote(&row.id);
                    let command = match row.kind {
                        What::Images => format!("podbag rmi {n}\n"),
                        What::Networks => format!("podbag network rm {n}\n"),
                        What::Volumes => format!("podbag volume rm {n}\n"),
                        What::Containers => {
                            let state = rows.container(&row.name)?.state;
                            if matches!(state, State::Running | State::Paused) {
                                script.push_str(&format!("podbag stop -t 10 {id}\n"));
                            }
                            format!(
                                "podbag rm {id}\nforget {id}\nrm -f \"$store/containers/\"{id}\n"
                            )
                        }
                    };
                    script.push_str(&command);
                }
                self.run(vm, &script, &[])?;
            }
        }
        Ok(Done::default())
    }

    fn pull(
        &self,
        vm: &Place,
        image: &str,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<(), Error> {
        let mut of = 0;
        let mut errors = std::collections::VecDeque::new();
        let end = self.shell.follow(
            vm,
            "exec podbag pull \"$1\"\n",
            &[image],
            &stop.with_idle(Duration::from_secs(120)),
            &mut |line| {
                if !line.stderr {
                    return;
                }
                let text = line.text.trim();
                if text.starts_with("Pulling ") {
                    of = text
                        .rsplit_once('(')
                        .and_then(|(_, s)| s.split_whitespace().next()?.parse().ok())
                        .unwrap_or(0);
                    tell(Step::Layer {
                        of,
                        done: 0,
                        size: 0,
                    });
                } else if let Some(layer) = text.strip_prefix("layer ") {
                    let done = layer
                        .split_whitespace()
                        .next()
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    let size = layer
                        .split_once('(')
                        .and_then(|(_, s)| read::size(s.trim_end_matches(')')))
                        .unwrap_or(0);
                    tell(Step::Layer { of, done, size });
                } else if !text.is_empty() {
                    if errors.len() == 3 {
                        errors.pop_front();
                    }
                    errors.push_back(text.trim_start_matches("podbag:").trim_start().to_owned());
                }
            },
        );
        match end {
            End::Code(0) => Ok(()),
            End::Code(_) => Err(Error::Program(errors.into())),
            End::Stopped => Err(Lack::Stopped.into()),
            End::Failed(e) => Err(e.into()),
        }
    }

    fn create(&self, vm: &Place, rows: &Snapshot, new: &NewContainer) -> Result<Done, Error> {
        let mut done = rows.choose(new)?;
        let name = done.name.as_deref().ok_or(Error::Invalid)?;
        let owner = nonce()?;
        let mut script = format!("{LEDGER}\n{}\n", include_str!("create.sh"));

        let mut options = String::new();
        if let Some(path) = &new.data_at {
            script.push_str("make_data\n");
            options.push_str(&format!(" -v {}", quote(&format!("{name}-data:{path}"))));
        }
        for mount in &new.volumes {
            options.push_str(&format!(
                " -v {}",
                quote(&format!("{}:{}", mount.name, mount.path))
            ));
        }
        for (i, port) in done.ports.iter().enumerate() {
            script.push_str(&format!(
                "port {} {} {}\nbind{i}=$binding\n",
                port.outside, port.inside, port.protocol
            ));
            options.push_str(&format!(" -p \"$bind{i}\""));
        }
        if let Some(memory) = new.memory {
            options.push_str(&format!(" -m {memory}"));
        }
        let mut env = String::new();
        for (key, value) in &new.environment {
            env.push_str(&format!("{key}={} ", quote(value)));
            options.push_str(&format!(" -e {key}"));
        }
        script.push_str(&format!(
            "id=$({env}podbag run -d --restart unless-stopped --name \"$name\"{options} \"$@\" </dev/null)\nfinish\n"
        ));
        let mut args = vec![name, owner.as_str(), new.image.as_str()];
        args.extend(new.args.iter().map(String::as_str));
        let result = self.shell.run(vm, &script, &args, WRITE)?;
        let output = checked(result, &new.environment)?;
        let text = std::str::from_utf8(&output).map_err(|_| Error::Incomplete)?;
        let mut ports = text.lines().filter_map(|line| line.strip_prefix("port "));
        for p in &mut done.ports {
            p.outside = ports
                .next()
                .and_then(|s| s.parse().ok())
                .ok_or(Error::Incomplete)?;
        }
        Ok(done)
    }
}

pub(super) const LEDGER: &str = r#"set -eu
umask 077
unset DOCKER_HOST DOCKER_CONTEXT
store=/var/lib/firecrab/podbag
remember() {
    mkdir -p "$store/running"
    : >"$store/running/$1"
}
forget() {
    rm -f "$store/running/$1"
}
"#;

impl<S: Shell> Podbag for Guest<S> {
    fn requirements(&self, vm: &Place) -> Result<(), Lack> {
        if !vm.on {
            return Err(Lack::Off);
        }
        let result = self
            .shell
            .run(vm, include_str!("features.sh"), &[], Limit::READ)?;
        if result.code != 0 {
            return Err(Lack::NoAnswer(clean(&String::from_utf8_lossy(&result.err))));
        }
        Self::parts(&result.out)
    }

    fn read(&self, vm: &Place, page: Page) -> Result<Snapshot, Lack> {
        self.read_page(vm, page, super::read::Read::Observe)
    }
    fn open(&self, vm: &Place, page: Page) -> Result<Snapshot, Lack> {
        self.read_page(vm, page, super::read::Read::Open)
    }
    fn plan(&self, vm: &Place, act: &Act) -> Result<Plan, Error> {
        self.preview(vm, act).map(|(_, plan)| plan)
    }
    fn apply(
        &self,
        vm: &Place,
        act: &Act,
        confirmed: &Plan,
        stop: &Stop,
        tell: &mut dyn FnMut(Step),
    ) -> Result<Done, Error> {
        let _active = self.slots.enter(vm, act.slot())?;
        self.change(vm, act, confirmed, stop, tell)
    }

    fn logs(&self, vm: &Place, name: &str, stop: &Stop, line: &mut dyn FnMut(String)) -> End {
        if !plan::name(name) {
            return End::Failed(Lack::Invalid);
        }
        self.shell.follow(
            vm,
            "exec podbag engine --target podbag logs --follow --tail 200 \"$1\"\n",
            &[name],
            stop,
            &mut |l| line(l.text),
        )
    }

    fn processes(&self, vm: &Place, name: &str) -> Result<Vec<String>, Error> {
        if !plan::name(name) {
            return Err(Error::Invalid);
        }
        let output = checked(
            self.shell
                .run(vm, "podbag top \"$1\"\n", &[name], Limit::READ)?,
            &[],
        )?;
        Ok(String::from_utf8_lossy(&output)
            .lines()
            .map(clean)
            .collect())
    }

    fn terminal(&self, vm: &Place, name: &str) -> Result<Command, Error> {
        if !plan::name(name) {
            return Err(Error::Invalid);
        }
        Ok(self.shell.command(vm, &exec(name), true)?)
    }
}
