use super::{Act, Apps, Job, Package, Plan, Problem, shelf};
use crate::guest::shell::Stop;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

use crate::words::Words;

#[cfg(test)]
mod tests;

#[derive(Clone, serde::Serialize)]
pub struct Review {
    pub title: String,
    pub summary: String,
    pub more: String,
    pub extra: Vec<String>,
    pub removed: String,
    pub gone: Vec<String>,
    pub short: Option<String>,
    pub button: String,
}

fn unit(n: u64) -> (&'static str, u64) {
    match n {
        1_000_000_000.. => ("unit.gb", 1_000_000_000),
        1_000_000.. => ("unit.mb", 1_000_000),
        1_000.. => ("install.kb", 1_000),
        _ => ("install.bytes", 1),
    }
}

fn amount(n: u64, scale: u64) -> String {
    if n < 10 * scale && !n.is_multiple_of(scale) {
        format!("{:.1}", n as f64 / scale as f64)
    } else {
        n.div_ceil(scale).to_string()
    }
}

fn size(words: Words, n: u64) -> String {
    let (key, scale) = unit(n);
    words.amount(key, &amount(n, scale))
}

fn package(p: &Package) -> String {
    format!("{} {}", p.name, p.version).trim_end().into()
}

impl Plan {
    pub fn short(&self) -> u64 {
        if matches!(self.act, Act::Remove(_) | Act::Repair) {
            return 0;
        }
        let disk = self.changes.disk.unwrap_or_default().max(0) as u64;
        disk.saturating_add(self.changes.download.unwrap_or_default())
            .saturating_sub(self.free.unwrap_or(u64::MAX))
    }

    pub fn question(&self, vm: &str, desktop: Option<&str>, w: Words) -> Option<Review> {
        let choices = shelf().ok()?;
        let choice = choices.iter().find(|c| match &self.act {
            Act::Shelf { key, .. } => c.key == *key,
            Act::Install(p) | Act::Update(Some(p)) | Act::Remove(p) => {
                c.packages.values().any(|name| name == p)
            }
            _ => false,
        });
        let primary = match &self.act {
            Act::Install(p) | Act::Update(Some(p)) | Act::Remove(p) => Some(p),
            Act::Shelf { .. } => choice?
                .packages
                .values()
                .find(|p| self.changes.packages.iter().any(|row| row.name == **p)),
            Act::Update(None) | Act::PrepareWindows => None,
            _ => return None,
        };
        let many;
        let name = match self.act {
            Act::Update(None) => {
                many = w.count("install.updates", self.changes.packages.len() as u64);
                &many
            }
            Act::PrepareWindows => w.t("install.windows"),
            _ => desktop
                .filter(|s| !s.is_empty())
                .or_else(|| choice.map(|c| c.title(w)))
                .or_else(|| primary.map(String::as_str))?,
        };
        Some(self.review(vm, name, w, self.short(), primary.map(String::as_str)))
    }

    pub(crate) fn review(
        &self,
        vm: &str,
        name: &str,
        w: Words,
        short: u64,
        primary: Option<&str>,
    ) -> Review {
        let (ask, object, action) = match self.act {
            Act::Remove(_) => (
                "install.remove",
                "install.remove_object",
                "install.uninstall",
            ),
            Act::Update(_) => ("install.update", "install.update_object", "ai.update"),
            _ => ("install.ask", "install.ask_object", "ai.install"),
        };
        let button = w.t(action);
        let key = match name.chars().last() {
            Some(c @ '가'..='힣') if !(c as u32 - '가' as u32).is_multiple_of(28) => object,
            Some('가'..='힣') => ask,
            _ if w.lang.tag() == "ko" => "install.label",
            _ => ask,
        };
        let key = if matches!(self.act, Act::Update(None)) {
            "install.apply_updates"
        } else {
            key
        };
        let title = w.fill(key, &[("vm", vm), ("name", name), ("action", button)]);
        let amount = |key, n| w.fill(key, &[("size", &size(w, n))]);
        let mut line = Vec::new();
        if let Some(n) = self.changes.download {
            line.push(amount("install.download", n));
        }
        if let Some(n) = self.changes.disk {
            line.push(amount(
                if n < 0 {
                    "install.frees"
                } else {
                    "install.disk"
                },
                n.unsigned_abs(),
            ));
        }
        if let Some(n) = self.free {
            line.push(amount("install.free", n));
        }

        let extra: Vec<_> = self
            .changes
            .packages
            .iter()
            .filter(|p| Some(p.name.as_str()) != primary)
            .map(package)
            .collect();
        Review {
            title,
            summary: line.join(" · "),
            more: w.count(
                if matches!(self.act, Act::Update(_)) {
                    "install.more_updates"
                } else {
                    "install.more"
                },
                extra.len() as u64,
            ),
            extra,
            removed: w.count("install.gone", self.changes.goes.len() as u64),
            gone: self.changes.goes.iter().map(package).collect(),
            short: (short > 0).then(|| amount("install.short", short)),
            button: button.into(),
        }
    }
}

#[derive(serde::Serialize)]
pub struct Progress {
    pub text: String,
    pub fraction: Option<f32>,
}

pub struct Tracker {
    start: Instant,
    download: Option<u64>,
    count: u64,
    remove: u64,
    removing: bool,
    visible: AtomicBool,
    counts: Mutex<[u64; 4]>,
    rate: Mutex<(crate::download::Rate, crate::download::Reading)>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl Tracker {
    pub fn for_plan(plan: &Plan, wake: impl Fn() + Send + Sync + 'static) -> Option<Arc<Self>> {
        if !matches!(
            plan.act,
            Act::Install(_)
                | Act::Shelf { .. }
                | Act::Update(_)
                | Act::Remove(_)
                | Act::PrepareWindows
        ) {
            return None;
        }
        Some(Arc::new(Self {
            start: Instant::now(),
            download: plan.changes.download,
            count: plan.changes.packages.len() as u64,
            remove: plan.changes.goes.len() as u64,
            removing: matches!(plan.act, Act::Remove(_)),
            visible: AtomicBool::new(false),
            counts: Mutex::default(),
            rate: Mutex::default(),
            wake: Box::new(wake),
        }))
    }

    pub fn show(&self, on: bool) {
        self.visible.store(on, Ordering::Relaxed);
    }

    fn record(&self, line: &str) -> Result<(), Problem> {
        let mut parts = line.split_ascii_whitespace();
        let mut counts = [0; 4];
        for value in &mut counts {
            *value = parts
                .next()
                .and_then(|v| v.parse().ok())
                .ok_or(Problem::Invalid)?;
        }
        if parts.next().is_some() {
            return Err(Problem::Invalid);
        }
        let mut rate = self.rate.lock().map_err(|_| Problem::Invalid)?;
        rate.1 = rate
            .0
            .sample(self.start.elapsed(), counts[0], self.download);
        drop(rate);
        *self.counts.lock().map_err(|_| Problem::Invalid)? = counts;
        (self.wake)();
        Ok(())
    }

    pub fn line(&self, w: Words) -> Progress {
        let [bytes, unpacked, installed, removed] =
            self.counts.lock().map(|n| *n).unwrap_or_default();
        let (key, part, total) = if self.removing {
            ("install.removing", removed, self.remove)
        } else if installed > 0 || unpacked > 0 {
            ("guest.installing", installed, self.count)
        } else if removed > 0 {
            ("install.removing", removed, self.remove)
        } else if bytes > 0 {
            (
                "install.downloading",
                bytes,
                self.download.unwrap_or_default(),
            )
        } else {
            ("install.preparing", 0, 0)
        };
        let label = w.t(key);
        if total == 0 {
            let seconds = self.start.elapsed().as_secs();
            let time = w.count("unit.seconds", seconds);
            return Progress {
                text: if seconds == 0 {
                    label.into()
                } else {
                    format!("{label} · {time}")
                },
                fraction: None,
            };
        }
        let part = part.min(total);
        let text = if key == "install.downloading" {
            let (key, scale) = unit(total);
            let count = format!("{} / {}", amount(part, scale), amount(total, scale));
            let reading = self.rate.lock().map(|r| r.1).unwrap_or_default();
            if reading.bytes_per_second.is_some() {
                crate::session::imports::transfer(w, part, Some(total), reading)
            } else {
                format!("{label} {}", w.amount(key, &count))
            }
        } else {
            format!("{label} {part} / {total}")
        };
        Progress {
            text,
            fraction: Some(part as f32 / total as f32),
        }
    }
}

impl Apps<'_> {
    pub fn observe(&self, job: &Job, stop: &Stop, tracker: &Tracker) -> Result<(), Problem> {
        let script = [
            include_str!("life.sh"),
            r#"
export LC_ALL=C
cd "/var/lib/firecrab/jobs/$1" || exit 1
if [ -f result ] || ! alive .; then echo done
elif [ "$2" = yes ]; then awk '"#,
            include_str!("install/progress.awk"),
            r#"' log
else echo waiting; fi
"#,
        ]
        .concat();
        while !stop.asked() {
            let visible = if tracker.visible.load(Ordering::Relaxed) {
                "yes"
            } else {
                "no"
            };
            let answer = self.ask(&[("counts", &script)], &[&job.0, visible])?;
            match answer.get("counts")?.trim() {
                "done" => return Ok(()),
                "waiting" => {}
                line => tracker.record(line)?,
            }
            std::thread::sleep(Duration::from_millis(500));
        }
        Err(crate::guest::Lack::Stopped.into())
    }
}
