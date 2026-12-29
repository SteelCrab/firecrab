//! Image jobs are independent of the page or sandbox that started them.
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use super::{Jobs, Msg, Session, try_job};
use crate::download::{self, Rate, Reading, Remaining};
use crate::words::Words;

mod library;
pub use library::*;
#[cfg(test)]
mod tests;
#[cfg(test)]
use {crate::host::ImageRow, std::sync::Arc};

#[derive(Default, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    #[serde(skip)]
    pub pinned_ubuntu: bool,
    pub alias: String,
    pub reference: String,
    pub status: String,
    pub step: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub started_at_ms: Option<u64>,
    pub log: String,
}

pub struct Download {
    pub job: Job,
    pub source: String,
    since: Instant,
    rate: Rate,
    reading: Reading,
    fraction: f32,
    local: bool,
    lost: Option<Instant>,
}

#[derive(Clone, Serialize)]
pub struct Meter {
    pub text: String,
    pub fraction: Option<f32>,
    pub percent: String,
    pub working: bool,
}

pub fn size(w: Words, n: u64) -> String {
    download::size(n).replace('.', w.t("number.decimal"))
}

pub fn transfer(w: Words, done: u64, total: Option<u64>, reading: Reading) -> String {
    let decimal = w.t("number.decimal");
    let mut text = download::amount(done, total).replace('.', decimal);
    if let Some(rate) = reading.bytes_per_second {
        text.push_str(" · ");
        let speed = download::speed(rate).replace('.', decimal);
        text.push_str(&w.fill("simages.speed", &[("speed", &speed)]));
    }
    if let Some(left) = reading.remaining {
        let time = match left {
            Remaining::Minutes(n) => w.count("unit.minutes", n),
            Remaining::Seconds(n) => w.count("unit.seconds", n),
        };
        text.push_str(" · ");
        text.push_str(&w.fill("simages.left", &[("time", &time)]));
    }
    text
}

impl Download {
    pub fn failed(&self) -> bool {
        matches!(self.job.status.as_str(), "failed" | "idle")
    }
    fn update(&mut self, job: Job) {
        let kernel = job.step.as_deref() == Some("kernel");
        if self.job.step != job.step || self.job.total_bytes != job.total_bytes {
            self.rate = Rate::default();
            self.reading = Reading::default();
        }
        if let Some(done) = job.downloaded_bytes {
            self.reading = self
                .rate
                .sample(self.since.elapsed(), done, job.total_bytes);
            if let Some(total) = job.total_bytes.filter(|n| *n > 0)
                && !kernel
            {
                self.fraction = self.fraction.max(done.min(total) as f32 / total as f32);
            }
        }
        if matches!(
            job.step.as_deref(),
            Some("unpacking" | "building" | "finishing")
        ) {
            self.fraction = 1.;
        }
        self.job = job;
    }

    pub fn meter(&self, w: Words) -> Meter {
        let job = &self.job;
        let (step, working) = match job.step.as_deref() {
            Some("waiting") => ("scene.all.waiting", false),
            Some("unpacking") => ("simages.unpacking", true),
            Some("building") => ("simages.building", true),
            Some("kernel") => ("simages.kernel", self.fraction == 1.),
            Some("finishing") => ("simages.finishing", true),
            _ => ("guest.downloading", false),
        };
        let mut text = w.t(step).to_owned();
        let mut percent = String::new();
        if let Some(done) = job.downloaded_bytes {
            if let Some(total) = job.total_bytes.filter(|n| *n > 0) {
                percent = format!("{:.0}%", 100. * done.min(total) as f64 / total as f64);
            }
            let kernel = job.step.as_deref() == Some("kernel");
            if !working || kernel {
                let detail = transfer(w, done, job.total_bytes, self.reading);
                text = if kernel {
                    format!("{text} · {detail}")
                } else {
                    detail
                };
            }
        }
        if self.failed() {
            text = reason(w, &job.log);
            percent.clear();
        }
        Meter {
            text,
            percent,
            working,
            fraction: if working {
                Some(1.)
            } else if job.step.as_deref() == Some("kernel") {
                job.total_bytes.filter(|n| *n > 0).map(|total| {
                    job.downloaded_bytes.unwrap_or_default().min(total) as f32 / total as f32
                })
            } else {
                job.total_bytes.filter(|n| *n > 0).map(|_| self.fraction)
            },
        }
    }

    pub fn title(&self) -> (String, &'static str) {
        let alias = if self.job.alias.is_empty() {
            self.source.replace([':', '/'], "-")
        } else {
            self.job.alias.clone()
        };
        let (name, version, logo) = name(
            &alias,
            self.job.pinned_ubuntu
                || self.source == "ubuntu:latest" && alias.starts_with("ubuntu-sha256-"),
        );
        (format!("{name} {version}").trim().into(), logo)
    }
}

pub fn reason(w: Words, error: &str) -> String {
    let key = if error == "unavailable" {
        "sandbox.unavailable"
    } else if error.contains("in_use") {
        "simages.busy"
    } else if error.contains("import_in_progress") || error.contains("install_in_progress") {
        "simages.active"
    } else if error.contains("alias_collision") {
        "simages.collision"
    } else if error.contains("validation_failed")
        || error.contains("architecture")
        || error.contains("rootfs")
        || error.contains("manifest")
        || error.contains("404")
    {
        "simages.invalid"
    } else if error.contains("unreachable")
        || error.contains("connect")
        || error.contains("transport")
    {
        "simages.network"
    } else {
        "sandbox.download_stopped"
    };
    w.t(key).into()
}

#[derive(Default)]
pub struct State {
    pub downloads: Vec<Download>,
    pub library: Library,
    pub error: Option<String>,
    errors: HashMap<String, (String, Instant)>,
    pub deleting: HashSet<String>,
    pub opened: bool,
    pub loaded: bool,
    polling: bool,
    reading: bool,
    revision: u64,
}

pub enum Reply {
    Library(u64, Result<Library, String>),
    List(u64, Result<Vec<Job>, String>),
    Progress(Job, String),
    End(String, Result<String, String>),
    Deleted(Vec<(Vec<String>, Option<String>)>),
}

impl State {
    fn expire(&mut self, now: Instant) {
        self.errors
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < Duration::from_secs(30));
        self.downloads.retain(|d| {
            d.lost
                .is_none_or(|at| now.saturating_duration_since(at) < Duration::from_secs(600))
        });
    }

    pub fn get(&self, reference: &str) -> Option<&Download> {
        self.downloads.iter().find(|d| {
            d.source == reference
                || d.job.reference == reference
                || reference == "ubuntu:latest" && d.job.pinned_ubuntu
        })
    }
    fn observe(&mut self, job: Job, local: Option<String>) {
        let source = local
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&job.reference)
            .to_string();
        if !job.alias.is_empty() && local.is_some() {
            // The local placeholder may be joining a listed job under another spelling.
            self.downloads
                .retain(|d| !d.job.alias.is_empty() || d.source != source);
        }
        let index = self.downloads.iter().position(|d| {
            (!job.alias.is_empty() && d.job.alias == job.alias)
                || (!source.is_empty() && (d.source == source || d.job.reference == source))
        });
        if let Some(i) = index {
            let old = &self.downloads[i];
            if local.is_none() && old.local {
                return;
            }
            if old.job.started_at_ms == job.started_at_ms && !old.failed() {
                let entry = &mut self.downloads[i];
                if local.is_some() {
                    entry.source = source;
                    entry.local = true;
                }
                entry.lost = None;
                entry.update(job);
                return;
            }
            self.downloads.remove(i);
        }
        let mut item = Download {
            job: Job::default(),
            source,
            rate: Rate::default(),
            since: Instant::now(),
            reading: Reading::default(),
            fraction: 0.,
            local: local.is_some(),
            lost: None,
        };
        item.update(job);
        self.downloads.insert(0, item);
    }
}

impl Session {
    pub fn making_meter(&self) -> Option<Meter> {
        self.downloading?;
        let super::Action::Create(new) = self.doing(super::CREATE)? else {
            return None;
        };
        let Some(super::SandboxImage::Download(_, source)) = new.image else {
            return None;
        };
        let download = self.imports.get(source)?;
        (!download.failed()).then(|| download.meter(self.words))
    }

    pub fn image_rows(&self) -> Vec<Row> {
        let vms = self.snapshot().map_or(&[][..], |s| s.vms.as_slice());
        let mut rows = self.imports.library.rows(vms, self.words);
        for row in &mut rows {
            if let Some((error, _)) = row
                .aliases
                .iter()
                .find_map(|alias| self.imports.errors.get(alias))
            {
                row.error = Some(if error == "delete" {
                    self.words.t("simages.delete_failed").into()
                } else {
                    reason(self.words, error)
                });
            }
            if row
                .aliases
                .iter()
                .any(|a| self.imports.deleting.contains(a))
            {
                row.used = self.words.t("state.deleting").into();
                row.blocked = Some(row.used.clone());
            } else if self
                .imports
                .downloads
                .iter()
                .any(|d| !d.failed() && row.aliases.contains(&d.job.alias))
            {
                row.blocked = Some(self.words.t("simages.active").into());
            }
        }
        rows
    }

    pub fn open_images(&mut self) {
        self.imports.opened = true;
        self.sync_images();
    }

    pub(super) fn sync_images(&mut self) {
        if self.imports.opened {
            // The immediate read after a delete still has the previous sandbox list.
            if !self.imports.errors.is_empty()
                && let Some(snapshot) = self.snapshot()
            {
                let rows = self.imports.library.rows(&snapshot.vms, self.words);
                self.imports.errors.retain(|alias, (error, _)| {
                    rows.iter().any(|row| {
                        row.aliases.contains(alias) && (!error.contains("in_use") || !row.unused())
                    })
                });
            }
            self.read_images();
        }
        if !self.imports.polling && (self.imports.opened || self.host.follows_imports()) {
            self.poll_images(false);
        }
    }

    fn read_images(&mut self) {
        if self.imports.reading {
            return;
        }
        self.imports.reading = true;
        let revision = self.imports.revision;
        let _ = self.job(move |host| {
            Msg::Images(Box::new(Reply::Library(
                revision,
                try_job(|| host.image_library()).flatten(),
            )))
        });
    }

    fn poll_images(&mut self, delay: bool) {
        self.imports.polling = true;
        let revision = self.imports.revision;
        let _ = self.job(move |host| {
            if delay {
                std::thread::sleep(Duration::from_millis(300));
            }
            Msg::Images(Box::new(Reply::List(
                revision,
                try_job(|| host.image_imports()).flatten(),
            )))
        });
    }

    pub fn add_image(&mut self, input: &str) {
        let reference = reference(input).to_owned();
        if reference.is_empty() || self.imports.get(&reference).is_some_and(|d| !d.failed()) {
            return;
        }
        self.imports.revision += 1;
        self.imports.observe(
            Job {
                reference: reference.clone(),
                status: "running".into(),
                step: Some("waiting".into()),
                ..Default::default()
            },
            Some(reference.clone()),
        );
        if crate::images::known(&reference).is_some_and(|known| {
            known.kind != crate::images::Kind::Linux || !known.fits(std::env::consts::ARCH)
        }) {
            self.image_reply(Reply::End(reference, Err("unavailable".into())));
            return;
        }
        if reference.starts_with('-')
            || reference.contains(char::is_whitespace)
            || reference.contains("://")
        {
            self.image_reply(Reply::End(reference, Err("validation_failed".into())));
            return;
        }
        let send = match &self.jobs {
            Jobs::Threads { send, .. } => Some(send.clone()),
            Jobs::Inline => None,
        };
        let _ = self.job(move |host| {
            let result = try_job(|| {
                host.import_image(&reference, &mut |job| {
                    if let Some(job) = job
                        && let Some(send) = &send
                    {
                        send(Msg::Images(Box::new(Reply::Progress(
                            job,
                            reference.clone(),
                        ))));
                    }
                })
            })
            .flatten();
            Msg::Images(Box::new(Reply::End(reference, result)))
        });
    }

    pub fn delete_images(&mut self, aliases: &[String]) {
        let mut groups = Vec::new();
        for row in self.image_rows() {
            if row.unused() && aliases.contains(&row.alias) {
                for alias in &row.aliases {
                    self.imports.errors.remove(alias);
                    self.imports.deleting.insert(alias.clone());
                }
                groups.push(row.aliases);
            }
        }
        if groups.is_empty() {
            return;
        }
        self.imports.revision += 1;
        let _ = self.job(move |host| {
            let result = groups
                .into_iter()
                .map(|group| {
                    let mut failure = None;
                    for alias in &group {
                        if let Err(error) = try_job(|| host.delete_image(alias)).flatten() {
                            failure = Some(
                                if error.contains("in_use") || error.contains("_in_progress") {
                                    error
                                } else {
                                    "delete".into()
                                },
                            );
                        }
                    }
                    (group, failure)
                })
                .collect();
            Msg::Images(Box::new(Reply::Deleted(result)))
        });
    }

    pub(super) fn image_reply(&mut self, reply: Reply) {
        match reply {
            Reply::Progress(job, source) => {
                self.imports.observe(job, Some(source));
            }
            Reply::End(reference, result) => {
                self.imports.revision += 1;
                if let Some(d) = self
                    .imports
                    .downloads
                    .iter_mut()
                    .find(|d| d.source == reference)
                {
                    d.local = false;
                    d.lost = Some(Instant::now());
                    match result {
                        Ok(alias) => {
                            if !alias.is_empty() {
                                d.job.alias = alias;
                            }
                            d.job.step = Some("finishing".into());
                            d.job.log.clear();
                        }
                        Err(error) => {
                            d.job.status = "failed".into();
                            d.job.log = error;
                        }
                    }
                }
                self.read_images();
            }
            Reply::Library(revision, result) => {
                self.imports.reading = false;
                if revision != self.imports.revision {
                    self.read_images();
                    return;
                }
                self.imports.loaded = true;
                match result {
                    Ok(library) => {
                        self.imports.error = None;
                        self.imports.downloads.retain_mut(|d| {
                            if d.lost.is_none() {
                                return true;
                            }
                            if library
                                .images
                                .iter()
                                .any(|i| i.installed && i.alias == d.job.alias)
                            {
                                return false;
                            }
                            d.job.status = "failed".into();
                            true
                        });
                        self.imports.library = library;
                    }
                    Err(error) => self.imports.error = Some(error),
                }
            }
            Reply::List(revision, result) => {
                self.imports.polling = false;
                self.imports.expire(Instant::now());
                if let Ok(jobs) = result
                    && revision == self.imports.revision
                {
                    let mut disappeared = false;
                    self.imports.downloads.retain_mut(|d| {
                        if d.local
                            || d.lost.is_some()
                            || jobs.iter().any(|j| j.alias == d.job.alias)
                        {
                            return true;
                        }
                        if d.failed() {
                            return false;
                        }
                        // A completed import leaves the service list before the next library read.
                        disappeared = true;
                        d.lost = Some(Instant::now());
                        d.job.step = Some("finishing".into());
                        d.job.log.clear();
                        true
                    });
                    for job in jobs.into_iter().rev() {
                        self.imports.observe(job, None);
                    }
                    if disappeared {
                        self.imports.revision += 1;
                        self.read_images();
                    }
                }
                if matches!(self.jobs, Jobs::Threads { .. })
                    && self
                        .imports
                        .downloads
                        .iter()
                        .any(|d| !d.local && !d.failed())
                {
                    self.poll_images(true);
                }
            }
            Reply::Deleted(results) => {
                self.imports.revision += 1;
                for (aliases, error) in results {
                    for alias in aliases {
                        self.imports.deleting.remove(&alias);
                        self.imports.errors.remove(&alias);
                        if let Some(error) = &error {
                            self.imports
                                .errors
                                .insert(alias, (error.clone(), Instant::now()));
                        }
                    }
                }
                self.read_images();
            }
        }
    }
}
