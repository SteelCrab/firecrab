//! The three checks and the one installation shared by all faces.
const WSL_INSTALL: &str = "wsl --install --no-distribution";
const WSL_UPDATE: &str = "wsl --update";

mod check;
mod job;
#[cfg(test)]
mod tests;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use crate::commands::Stop;
use crate::host::{Trouble, short_path};
use crate::session::{Jobs, Msg, Session};
use crate::words::{Text, Words};
use serde::Serialize;

pub(crate) use check::folder;
#[cfg(target_os = "linux")]
pub(crate) use check::service_command;
use job::Job;
#[cfg(test)]
use job::diagnosis;
#[cfg(any(test, target_os = "linux"))]
use job::lock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plan {
    computer: String,
    blocked: Option<Text>,
    cli: PathBuf,
    dir: PathBuf,
    version: Option<String>,
    installed: bool,
    sample: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    row: usize,
    message: String,
    details: String,
    fix: Option<&'static str>,
}

#[derive(Serialize)]
pub struct Row {
    pub name: &'static str,
    pub state: &'static str,
    pub text: String,
}

#[derive(Serialize)]
pub struct View {
    pub title: &'static str,
    pub about: &'static str,
    pub rows: [Row; 3],
    pub button: Option<&'static str>,
    pub running: bool,
    pub note: &'static str,
    pub commands: String,
    pub details: String,
    pub fix: Option<&'static str>,
    pub show: &'static str,
    pub more: &'static str,
    pub copy: &'static str,
    pub plain: bool,
}

#[derive(Default)]
pub(crate) struct State {
    plan: Option<Plan>,
    run: Option<Stop>,
    started: Option<Instant>,
    step: usize,
    line: String,
    issue: Option<Issue>,
    terminal: bool,
    here: bool,
}

impl State {
    pub(crate) fn tick(&self) -> usize {
        self.started
            .map_or(0, |start| start.elapsed().as_millis() as usize / 200)
    }
}

impl Drop for State {
    fn drop(&mut self) {
        if let Some(stop) = &self.run {
            stop.ask();
        }
    }
}

pub enum Event {
    Step(usize, String),
    Installed(String),
    Finished(Result<bool, Issue>),
}

impl Plan {
    fn sample() -> Self {
        Self {
            computer: "macOS 27.3 · Apple silicon".into(),
            blocked: None,
            cli: "~/.local/bin/firecrab".into(),
            dir: "~/.config/firecrab/setup".into(),
            version: None,
            installed: false,
            sample: true,
        }
    }

    fn view(&self, w: Words, state: &State) -> View {
        let running = state.run.is_some();
        let folder = short_path(self.cli.parent().unwrap_or(Path::new("")));
        let mut rows = [
            Row {
                name: w.t("setup.computer"),
                state: "done",
                text: self.computer.replace("Apple silicon", w.t("setup.apple")),
            },
            Row {
                name: w.t("setup.command"),
                state: if self.version.is_some() {
                    "done"
                } else {
                    "waiting"
                },
                text: match &self.version {
                    Some(version) => version.clone(),
                    None => w.fill("setup.github", &[("folder", &folder)]),
                },
            },
            Row {
                name: w.t("setup.service"),
                state: if self.installed { "done" } else { "waiting" },
                text: w
                    .t(if cfg!(target_os = "linux") {
                        "setup.admin"
                    } else {
                        "setup.linux"
                    })
                    .into(),
            },
        ];
        let mut note = "";
        let mut fix = None;
        let mut lines = self.lines();
        let button = if let Some(reason) = self.blocked {
            rows[0].state = "failed";
            rows[0].text = w.t(reason).into();
            lines.clear();
            Some(w.t("word.try_again"))
        } else if running {
            let row = &mut rows[state.step];
            row.state = "running";
            let seconds = state.started.map_or(0, |t| t.elapsed().as_secs());
            row.text = format!("{} · {}", state.line, w.count("unit.seconds", seconds));
            note = w.t("setup.resume");
            Some(w.t("ai.stop"))
        } else if let Some(issue) = &state.issue {
            rows[issue.row].state = "failed";
            if let Some(command) = issue.fix {
                let (reason, action) = if command == WSL_INSTALL {
                    ("setup.wsl_none", "setup.wsl_install")
                } else {
                    ("setup.wsl_old", "setup.wsl_update")
                };
                rows[issue.row].text = w.t(reason).into();
                fix = Some(w.t(action));
                lines.insert(0, command.into());
            } else {
                rows[issue.row].text.clone_from(&issue.message);
            }
            Some(w.t("word.try_again"))
        } else if self.installed && self.version.is_some() {
            None
        } else if cfg!(target_os = "linux") && self.version.is_some() {
            if state.terminal {
                note = w.t("setup.terminal");
            }
            Some(w.t("open.terminal"))
        } else {
            Some(w.t("setup.start"))
        };
        for row in &mut rows {
            if row.state != "failed" {
                row.text = row.text.replace("· ", "·\u{a0}");
            }
        }
        View {
            title: w.t("setup.title"),
            about: w.t("setup.about"),
            rows,
            button,
            running,
            note,
            commands: lines.join("\n"),
            details: state
                .issue
                .as_ref()
                .map_or_else(String::new, |i| i.details.clone()),
            fix,
            show: w.t("setup.show"),
            more: w.t("setup.details"),
            copy: w.t("word.copy"),
            plain: running || fix.is_some() || self.blocked.is_some(),
        }
    }
}

impl Session {
    fn first_plan(&self) -> Option<Plan> {
        if let Some(plan) = &self.setup.plan {
            return Some(plan.clone());
        }
        match self.state()? {
            Err(Trouble::Setup(plan)) => Some(*plan.clone()),
            Err(Trouble::NoCommand) => Some(Plan::sample()),
            _ => None,
        }
    }

    pub fn setup(&self) -> Option<View> {
        self.first_plan().map(|p| p.view(self.words, &self.setup))
    }

    pub fn start_setup(&mut self, here: bool, fix: bool) {
        let Some(plan) = self.first_plan() else {
            return;
        };
        if plan.blocked.is_some() {
            let _ = self.refresh();
            return;
        }
        if self.setup.run.is_some() || plan.sample {
            return;
        }
        let Jobs::Threads { send, .. } = &self.jobs else {
            return;
        };
        let fix = if fix {
            let Some(cmd) = self.setup.issue.as_ref().and_then(|i| i.fix) else {
                return;
            };
            Some(cmd)
        } else {
            None
        };
        let words = self.words;
        let stop = Stop::default();
        let step = if plan.version.is_none() { 1 } else { 2 };
        self.setup = State {
            plan: Some(plan.clone()),
            run: Some(stop.clone()),
            started: Some(Instant::now()),
            step,
            here,
            line: words
                .t(if step == 1 {
                    "setup.download"
                } else {
                    "setup.check"
                })
                .into(),
            terminal: false,
            issue: None,
        };
        let send = send.clone();
        self.shutdown_handle().spawn_setup(stop.clone(), move || {
            let emit = |event| send(Msg::Setup(event));
            let result =
                crate::session::try_job(|| Job::new(plan, words, stop, &emit).run(fix, here))
                    .unwrap_or_else(|message| Err(Issue::new(step, &message)));
            emit(Event::Finished(result));
        });
    }

    pub fn stop_setup(&self) {
        if let Some(stop) = &self.setup.run {
            stop.ask()
        }
    }

    pub(crate) fn setup_event(&mut self, event: Event) {
        match event {
            Event::Step(step, line) => {
                self.setup.step = step;
                self.setup.line = line;
            }
            Event::Installed(version) => {
                if let Some(plan) = &mut self.setup.plan {
                    plan.version = Some(version);
                }
            }
            Event::Finished(result) => {
                self.setup.started = None;
                let stopped = self.setup.run.take().is_some_and(|s| s.asked());
                match result {
                    Ok(true) if !stopped => self.setup.terminal = true,
                    Err(issue) if !stopped => self.setup.issue = Some(issue),
                    _ => self.setup = State::default(),
                }
                let _ = self.refresh();
            }
        }
    }

    pub(crate) fn setup_snapshot(&mut self, state: &Result<crate::host::Snapshot, Trouble>) {
        if self.setup.run.is_none() && !matches!(state, Err(Trouble::NoCommand | Trouble::Setup(_)))
        {
            self.setup = State::default();
        }
    }

    pub(crate) fn setup_terminal(&mut self) -> Option<(String, Command)> {
        if !self.setup.here || !self.setup.terminal {
            return None;
        }
        self.setup.here = false;
        let p = self.setup.plan.as_ref()?;
        Some((p.lines().last()?.clone(), p.helper().ok()?))
    }
}

/// The Linux CLI asks sudo for the privileged steps on its controlling terminal.
#[cfg(target_os = "linux")]
pub fn in_terminal() -> Option<std::process::ExitCode> {
    use std::process::ExitCode;
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.len() != 2 || args[0] != "--setup-service" {
        return None;
    }
    let words = Words::of_system();
    let run = || -> Result<bool, String> {
        let dir = check::directory().ok_or(words.t("setup.folder"))?;
        let _guard = lock(&dir, words)?;
        if check::installed() {
            return Ok(true);
        }
        Command::new(&args[1])
            .args(["service", "install"])
            .status()
            .map(|s| s.success())
            .map_err(|e| e.to_string())
    };
    Some(match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("{}", crate::ai::mask(&error));
            ExitCode::FAILURE
        }
    })
}
