//! A single clock per service, started on demand by host status readers.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use axum::{Json, extract::State};
use firecrab_api_types::{HostStatusResponse, VmUsageSample};
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::handlers::network::read_host_status;
use crate::process_metrics::{HISTORY_CAP, unix_ms_now};
use crate::state::AppState;

const INTERVAL: Duration = Duration::from_secs(3);
const IDLE: Duration = Duration::from_secs(120);
const BETWEEN: Duration = Duration::from_millis(300);

pub(crate) async fn status(State(state): State<AppState>) -> Json<HostStatusResponse> {
    Json(get(&state.host_usage, state.runtime.vms_dir.clone()).await)
}

/// The status with the CPU use, which needs two readings. A command that reads
/// once waits a moment for the second one.
pub(crate) async fn measured(state: &AppState) -> HostStatusResponse {
    let dir = state.runtime.vms_dir.clone();
    get(&state.host_usage, dir.clone()).await;
    second(&state.host_usage, dir).await
}

async fn second(cache: &Mutex<Option<Sampler>>, dir: PathBuf) -> HostStatusResponse {
    let mut slot = cache.lock().await;
    let Some(sampler) = slot.as_mut() else {
        return HostStatusResponse::default();
    };
    if sampler.status.cpu_usage_percent.is_none() && sampler.previous.is_some() {
        tokio::time::sleep(BETWEEN).await;
        sampler.sample(dir).await;
    }
    sampler.status.clone()
}

async fn get(cache: &Arc<Mutex<Option<Sampler>>>, dir: PathBuf) -> HostStatusResponse {
    let mut slot = cache.lock().await;
    if let Some(sampler) = slot.as_mut() {
        sampler.asked = Instant::now();
        return sampler.status.clone();
    }

    let mut sampler = Sampler::new();
    sampler.sample(dir.clone()).await;
    let result = sampler.status.clone();
    *slot = Some(sampler);

    let cache = Arc::downgrade(cache);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(INTERVAL);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        tick.tick().await;
        loop {
            tick.tick().await;
            let Some(cache) = cache.upgrade() else { break };
            let mut slot = cache.lock().await;
            let Some(sampler) = slot.as_mut() else { break };
            if !sampler.active(Instant::now()) {
                *slot = None;
                break;
            }
            sampler.sample(dir.clone()).await;
        }
    });
    result
}

#[derive(Debug)]
pub(crate) struct Sampler {
    asked: Instant,
    previous: Option<Cpu>,
    status: HostStatusResponse,
}

impl Sampler {
    fn new() -> Self {
        Self {
            asked: Instant::now(),
            previous: None,
            status: HostStatusResponse::default(),
        }
    }

    fn active(&self, now: Instant) -> bool {
        now.duration_since(self.asked) < IDLE
    }

    async fn sample(&mut self, dir: PathBuf) {
        if let Ok((status, cpu)) = tokio::task::spawn_blocking(move || {
            let cpu = std::fs::read_to_string("/proc/stat")
                .ok()
                .as_deref()
                .and_then(Cpu::parse);
            (read_host_status(&dir), cpu)
        })
        .await
        {
            self.record(unix_ms_now(), status, cpu);
        }
    }

    fn record(&mut self, at_ms: u64, mut status: HostStatusResponse, cpu: Option<Cpu>) {
        status.cpu_count = cpu.map(|sample| sample.count);
        status.cpu_usage_percent = cpu
            .zip(self.previous)
            .and_then(|(now, old)| now.percent(old));
        self.previous = cpu;
        let total = status.memory_total_mib;
        let used = (total > 0)
            .then(|| total.checked_sub(status.memory_available_mib))
            .flatten();
        let mut history = std::mem::take(&mut self.status.usage_history);
        if history.len() == HISTORY_CAP {
            history.remove(0);
        }
        history.push(VmUsageSample {
            at_ms,
            cpu_usage_percent: status.cpu_usage_percent,
            memory_used_mib: used,
            memory_total_mib: (total > 0).then_some(total),
            memory_used_percent: used.map(|n| 100.0 * n as f32 / total as f32),
        });
        status.usage_history = history;
        self.status = status;
    }
}

#[derive(Clone, Copy, Debug)]
struct Cpu {
    total: u64,
    idle: u64,
    count: u32,
}

impl Cpu {
    fn parse(stat: &str) -> Option<Self> {
        let mut lines = stat.lines();
        let mut fields = lines.next()?.strip_prefix("cpu ")?.split_whitespace();
        // The guest counters are already included in user and nice.
        let mut times = [0_u64; 8];
        for value in &mut times {
            *value = fields.next()?.parse().ok()?;
        }
        let count = lines.take_while(|s| s.starts_with("cpu")).count() as u32;
        (count > 0).then_some(Self {
            count,
            total: times.into_iter().try_fold(0_u64, u64::checked_add)?,
            idle: times[3].checked_add(times[4])?,
        })
    }

    fn percent(self, previous: Self) -> Option<f32> {
        let elapsed = self.total.checked_sub(previous.total)?;
        let idle = self.idle.checked_sub(previous.idle)?;
        let busy = elapsed.checked_sub(idle)?;
        (self.count == previous.count && elapsed > 0).then(|| 100.0 * busy as f32 / elapsed as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reset_or_a_new_processor_starts_a_fresh_interval() {
        let before = Cpu::parse("cpu  100 0 30 400 4 0 4 0 50 10\ncpu0 0 1\n").unwrap();
        let after = Cpu::parse("cpu  110 0 30 430 4 0 4 0 60 10\ncpu0 1 1\n").unwrap();
        assert_eq!(after.percent(before), Some(25.0));
        assert_eq!(after.percent(after), None);
        assert_eq!(before.percent(after), None);
        assert_eq!(Cpu { idle: 0, ..after }.percent(before), None);
        assert_eq!(Cpu { count: 2, ..after }.percent(before), None);
    }

    #[test]
    fn the_history_is_bounded_and_idle_readers_stop_sampling() {
        let mut usage = Sampler::new();
        for i in 1..=65 {
            usage.record(i, HostStatusResponse::default(), None);
        }
        let history = &usage.status.usage_history;
        assert_eq!(history.len(), 60);
        assert_eq!(history[0].at_ms, 6);
        assert!(usage.active(usage.asked + Duration::from_secs(119)));
        assert!(!usage.active(usage.asked + Duration::from_secs(120)));
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_clients_share_one_sample() {
        let cache = Arc::default();
        let (one, two) = tokio::join!(get(&cache, "/".into()), get(&cache, "/".into()));
        assert_eq!(one.usage_history.len(), 1);
        assert_eq!(one, two);
        assert!(one.cpu_count.is_some_and(|n| n > 0));
        assert!(one.memory_free_mib.is_some());
        assert!(one.disk_used_mib < one.disk_total_mib);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn a_command_that_reads_once_gets_the_processor_use() {
        let cache = Arc::default();
        assert_eq!(get(&cache, "/".into()).await.cpu_usage_percent, None);
        let status = second(&cache, "/".into()).await;
        assert!(status.cpu_usage_percent.is_some());
        // The next reader has it already and does not wait.
        assert_eq!(second(&cache, "/".into()).await, status);
    }
}
