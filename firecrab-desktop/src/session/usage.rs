//! One read per visible session. Ordering belongs to the person reading the table.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use firecrab_api_types::{HostStatusResponse, UsageResponse, VmStats, VmUsageSample};
use serde::Serialize;

use super::{Msg, Session, Vm, VmState, Words, try_job};

pub(crate) const INTERVAL: Duration = Duration::from_secs(3);
const SAMPLES: usize = 60;

#[derive(Default)]
pub(crate) struct State {
    sent: Option<Instant>,
    reading: bool,
    paused: bool,
    discard: bool,
    last: Option<u64>,
    gaps: Vec<(u64, u64)>,
    host: HostStatusResponse,
    vms: HashMap<String, VmStats>,
    pub sort: Option<usize>,
    order: HashMap<String, usize>,
}

impl State {
    fn request(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            self.paused = true;
            self.discard = self.reading;
            return false;
        }
        if self.reading
            || self
                .sent
                .is_some_and(|at| now.saturating_duration_since(at) < INTERVAL)
        {
            return false;
        }
        self.reading = true;
        self.sent = Some(now);
        true
    }

    pub(super) fn receive(&mut self, usage: Option<UsageResponse>) {
        self.reading = false;
        if std::mem::take(&mut self.discard) {
            return;
        }
        self.vms.clear();
        let Some(data) = usage else {
            self.host = HostStatusResponse::default();
            self.paused = true;
            return;
        };
        let last = data
            .vms
            .iter()
            .filter_map(|vm| vm.usage_history.last())
            .chain(data.host.usage_history.last())
            .map(|point| point.at_ms)
            .max();
        if let Some(now) = last {
            self.gaps
                .retain(|&(_, end)| end <= now && now - end <= 180_000);
            if let Some(old) = self.last
                && (self.paused || now.saturating_sub(old) > 6500)
                && now.saturating_sub(old) > 4500
            {
                self.gaps.push((old, now));
            }
            self.last = last;
            self.paused = false;
        }
        self.host = data.host;
        for vm in data.vms {
            self.vms.insert(vm.id.clone(), vm);
        }
    }

    fn line(&self, samples: &[VmUsageSample]) -> Vec<Option<Point>> {
        let Some(last) = samples.last() else {
            return Vec::new();
        };
        let mut line = vec![None; SAMPLES];
        for sample in samples.iter().rev().take(SAMPLES) {
            let age = last.at_ms.saturating_sub(sample.at_ms);
            let offset = age.saturating_add(1500) / 3000;
            if offset >= SAMPLES as u64
                || self.gaps.iter().any(|&(start, end)| {
                    sample.at_ms > start && sample.at_ms.saturating_add(1500) < end
                })
            {
                continue;
            }
            if let Some(percent) = cpu(sample.cpu_usage_percent) {
                line[SAMPLES - 1 - offset as usize].get_or_insert(Point {
                    at: sample.at_ms,
                    percent,
                });
            }
        }
        line
    }
}

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Point {
    pub at: u64,
    pub percent: f32,
}

impl Point {
    pub fn label(self) -> String {
        let s = self.at / 1000;
        format!(
            "{:02}:{:02}:{:02} UTC · {:.0}%",
            s / 3600 % 24,
            s / 60 % 60,
            s % 60,
            self.percent
        )
    }
}

#[derive(Default, Serialize)]
pub(crate) struct Reading {
    pub now: String,
    pub size: String,
    pub ratio: Option<f32>,
    pub cache: f32,
    pub full: bool,
    pub line: Vec<Option<Point>>,
    pub amount: Option<f64>,
}

fn cpu(value: Option<f32>) -> Option<f32> {
    value.filter(|v| (0.0..=100.0).contains(v))
}

fn size(w: Words, mib: u64) -> String {
    if mib < 1024 {
        return w.count("unit.mb", mib);
    }
    if mib.is_multiple_of(1024) {
        return w.count("unit.gb", mib / 1024);
    }
    let value = format!("{:.1}", mib as f64 / 1024.).replace('.', w.t("number.decimal"));
    w.amount("unit.gb", &value)
}

impl Reading {
    fn processor(percent: Option<f32>, size: String, line: Vec<Option<Point>>) -> Self {
        let value = cpu(percent);
        Self {
            now: value.map(|n| format!("{n:.0}%")).unwrap_or_default(),
            size,
            ratio: value.map(|v| v / 100.),
            amount: value.map(f64::from),
            full: value.is_some_and(|v| v >= 90.),
            line,
            ..Default::default()
        }
    }

    fn space(w: Words, used: Option<u64>, total: u64) -> Self {
        let ratio = used
            .filter(|_| total > 0)
            .map(|n| (n as f32 / total as f32).min(1.));
        Self {
            now: used.map(|n| size(w, n)).unwrap_or_default(),
            size: if total > 0 {
                size(w, total)
            } else {
                String::new()
            },
            ratio,
            full: ratio.is_some_and(|r| r >= 0.9),
            amount: used.map(|n| n as f64),
            ..Default::default()
        }
    }

    pub fn detail(&self, w: Words) -> String {
        if self.ratio.is_none() {
            return String::new();
        }
        self.label(w, false)
    }

    pub fn label(&self, w: Words, with_size: bool) -> String {
        if self.now.is_empty() {
            return String::new();
        }
        let mut text = self.now.clone();
        if with_size && !self.size.is_empty() {
            text.push_str(" / ");
            text.push_str(&self.size);
        }
        if self.full {
            if w.lang.rtl() {
                // Keep the quantities together before the right-to-left warning.
                text.insert(0, '\u{200e}');
            }
            text.push(' ');
            text.push_str(w.t("usage.high"));
        }
        text
    }
}

impl Session {
    pub(crate) fn poll_usage(&mut self, now: Instant, visible: bool) -> Option<Instant> {
        if self
            .usage
            .request(now, visible && self.snapshot().is_some())
        {
            let _ = self.job(|host| Msg::Usage(Box::new(try_job(|| host.usage()).ok().flatten())));
        }
        self.usage
            .sent
            .filter(|_| visible && !self.usage.reading)
            .map(|at| at + INTERVAL)
    }

    pub(crate) fn usage_count(&self) -> String {
        let n = self.snapshot().map_or(0, |s| {
            s.vms.iter().filter(|v| v.state == VmState::Running).count()
        });
        self.words
            .fill("usage.running", &[("count", &n.to_string())])
    }

    pub(crate) fn host_usage(&self) -> [Reading; 3] {
        let h = &self.usage.host;
        let w = self.words;
        let total = h.memory_total_mib;
        let used = (total > 0)
            .then(|| total.checked_sub(h.memory_free_mib?))
            .flatten();
        let mut mem = Reading::space(w, used, total);
        if let (Some(free), Some(_)) = (h.memory_free_mib, used) {
            let available = h.memory_available_mib.clamp(free, total);
            mem.ratio = Some((total - available) as f32 / total as f32);
            mem.cache = (available - free) as f32 / total as f32;
        }
        [
            Reading::processor(
                h.cpu_usage_percent,
                h.cpu_count.map(|n| w.cpus(n)).unwrap_or_default(),
                self.usage.line(&h.usage_history),
            ),
            mem,
            Reading::space(w, h.disk_used_mib, h.disk_total_mib.unwrap_or_default()),
        ]
    }

    pub(crate) fn vm_usage(&self, vm: &Vm) -> [Reading; 3] {
        let w = self.words;
        let off = vm.state.can_start();
        let data = self.usage.vms.get(&vm.id);
        let live = data.filter(|_| !off);
        let mut processor = Reading::processor(
            live.and_then(|v| v.cpu_usage_percent),
            w.cpus(vm.cpu),
            live.map(|v| self.usage.line(&v.usage_history))
                .unwrap_or_default(),
        );
        if off {
            processor.now = w.t("state.off").into();
        }
        let capacity = u64::from(vm.disk_gb) * 1024;
        let (used, total) = live
            .map(VmStats::disk)
            .unwrap_or_else(|| (data.and_then(|v| v.disk_held_mib), capacity));
        [
            processor,
            Reading::space(w, live.and_then(|v| v.memory_used_mib), vm.ram.into()),
            Reading::space(w, used, total),
        ]
    }

    pub(crate) fn usage_rows(&self) -> Vec<&Vm> {
        let mut rows: Vec<_> = self.snapshot().into_iter().flat_map(|s| &s.vms).collect();
        if self.usage.sort.is_some() {
            rows.sort_by_key(|vm| self.usage.order.get(&vm.id).copied().unwrap_or(usize::MAX));
        }
        rows
    }

    pub(crate) fn sort_usage(&mut self, column: usize) {
        self.usage.order.clear();
        if column >= 3 || self.usage.sort == Some(column) {
            self.usage.sort = None;
            return;
        }
        self.usage.sort = Some(column);
        let mut rows: Vec<_> = self
            .usage_rows()
            .into_iter()
            .map(|vm| (vm.id.clone(), self.vm_usage(vm)[column].amount))
            .collect();
        rows.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        self.usage.order = rows
            .into_iter()
            .enumerate()
            .map(|(i, (id, _))| (id, i))
            .collect();
    }
}

#[cfg(test)]
mod tests;
