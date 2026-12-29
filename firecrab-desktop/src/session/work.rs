//! Each face publishes only what it owns. The terminal book is shared already.
use super::{Action, CREATE, Session};
use std::fs::File;
use std::sync::{Arc, Mutex, Weak};

#[derive(Default)]
pub(crate) struct Process {
    faces: Mutex<Vec<Weak<Mutex<Face>>>>,
    #[cfg(test)]
    pub(crate) test_cache: std::sync::OnceLock<std::path::PathBuf>,
}

#[derive(Default)]
pub(super) struct Face {
    counts: Counts,
    power: Option<File>,
}

#[derive(Default)]
pub(super) struct Counts {
    pub terminals: u64,
    pub power: bool,
    pub turns: u64,
    pub tasks: u64,
    pub lasting: u64,
    creating: Option<String>,
    command: Option<String>,
}

impl Counts {
    pub fn waiting(&self) -> bool {
        self.terminals + self.turns + self.tasks != 0
    }
}

impl Process {
    pub(super) fn join(&self) -> Arc<Mutex<Face>> {
        let face = Arc::new(Mutex::new(Face::default()));
        let mut faces = self.faces.lock().unwrap_or_else(|e| e.into_inner());
        faces.retain(|f| f.strong_count() > 0);
        faces.push(Arc::downgrade(&face));
        face
    }

    pub(super) fn counts(&self) -> Counts {
        let mut all = Counts::default();
        for face in self
            .faces
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
        {
            let face = face.lock().unwrap_or_else(|e| e.into_inner());
            let c = &face.counts;
            all.power |= c.power;
            all.turns += c.turns;
            all.tasks += c.tasks;
            all.lasting += c.lasting;
            if all.creating.is_none() {
                all.creating.clone_from(&c.creating);
            }
            if all.command.is_none() {
                all.command.clone_from(&c.command);
            }
        }
        all
    }

    // The installer checks this shared lock after verification, just before
    // restarting the service. A crashed process releases its locks as well.
    fn power_lock(&self) -> Option<File> {
        #[cfg(test)]
        let dir = self.test_cache.get()?;
        #[cfg(not(test))]
        let dir = super::updates::cache()?;
        let path = dir.join("power.lock");
        if path.is_symlink() {
            return None;
        }
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .ok()?;
        file.try_lock_shared().ok()?;
        Some(file)
    }
}

impl Session {
    pub(crate) fn publish_work(&self) {
        let (jobs, lasting) = self.inside.work_counts();
        let probes = self.stop_check.probing();
        let mut counts = Counts {
            lasting: lasting as u64,
            tasks: (jobs
                + probes
                + usize::from(self.kernels.working())
                + self.busy.len()
                + self.edits.working.len()
                + self.saving.len()
                + self.ports.keys().filter(|id| self.port_busy(id)).count()
                + usize::from(self.networks.creating.is_some())) as u64,
            ..Default::default()
        };
        if let Some(desk) = &self.ai {
            counts.turns = desk.quit().len() as u64;
            counts.tasks += desk.setup_count(&self.terminals) as u64;
        }
        if let Some(Action::Create(new)) = self.doing(CREATE) {
            counts.creating = Some(new.name.clone());
        }
        let mut power = self.kernels.working()
            || probes > 0
            || !self.edits.working.is_empty()
            || !self.saving.is_empty()
            || self.busy.values().any(|a| {
                matches!(
                    a,
                    Action::Start(_)
                        | Action::Stop(_)
                        | Action::Create(_)
                        | Action::Terminal { .. }
                )
            })
            || self.snapshot().is_some_and(|s| {
                s.vms
                    .iter()
                    .any(|v| v.state.turning_on() || v.state == super::VmState::Stopping)
            });
        for run in self.commands.runs.values().filter(|r| r.running()) {
            let line = &run.line;
            power |= line.stops_here()
                || matches!(line.path.as_str(), "vm start" | "vm run" | "vm create");
            if run.terminal.is_none() && line.kind != crate::commands::Kind::Read {
                counts.tasks += 1;
                if counts.command.is_none() {
                    counts.command = Some(line.path.clone());
                }
            }
        }
        let mut face = self.work.lock().unwrap_or_else(|e| e.into_inner());
        counts.power = power;
        if !power {
            face.power = None;
        } else if face.power.is_none() {
            face.power = self.host.guests().work.power_lock();
        }
        face.counts = counts;
    }

    pub(super) fn work_counts(&self) -> Counts {
        self.publish_work();
        let mut counts = self.host.guests().work.counts();
        counts.terminals = self.terminals.open_count() as u64;
        counts
    }

    pub fn unfinished(&self) -> Option<String> {
        let c = self.work_counts();
        let mut lines = Vec::new();
        let mut other = c.tasks + c.lasting;
        if let Some(name) = c.creating {
            lines.push(self.words.unfinished_sandbox(&name));
            other -= 1;
        } else if let Some(path) = c.command
            && other == 1
        {
            lines.push(self.words.unfinished(self.command_name(&path)));
            other -= 1;
        }
        if c.turns != 0 {
            lines.push(self.words.count("ai.all_quit", c.turns));
        }
        if c.terminals != 0 {
            lines.push(self.words.count("term.quit", c.terminals));
        }
        if other != 0 {
            lines.push(self.words.fill(
                "update.ends",
                &[("work", &self.words.count("update.other_tasks", other))],
            ));
        }
        (!lines.is_empty()).then(|| lines.join("\n"))
    }
}
