use crate::ai::{SetupPhase, Step, What};
use crate::download::{Rate, Reading, Remaining};
use crate::guest::apps::install::Progress;
use crate::words::Words;
use serde_json::Value;
use std::time::Duration;

#[derive(Clone, PartialEq, Eq)]
pub struct Download {
    done: u64,
    total: u64,
    speed: Option<u64>,
    left: Option<Remaining>,
}

pub(super) fn sample(value: &Value, rate: &mut Rate, at: Duration) -> Option<Step> {
    let done = value.get("downloaded")?.as_u64()?;
    let total = value.get("total")?.as_u64()?;
    if total == 0 || done > total {
        return None;
    }
    let reading = rate.sample(at, done, Some(total));
    let mut step = Step::new("download", What::Setup(SetupPhase::Download));
    step.download = Some(Box::new(Download {
        done,
        total,
        speed: reading.bytes_per_second.map(|n| n.round() as u64),
        left: reading.remaining,
    }));
    Some(step)
}

impl Step {
    pub(crate) fn download_line(&self, w: Words) -> Option<Progress> {
        let data = self.download.as_ref().filter(|_| self.state.active())?;
        let reading = Reading {
            bytes_per_second: data.speed.map(|n| n as f64),
            remaining: data.left,
        };
        Some(Progress {
            text: crate::session::imports::transfer(w, data.done, Some(data.total), reading),
            fraction: Some(data.done as f32 / data.total as f32),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_byte_counts_from_the_program_installer_reach_the_live_meter() {
        let mut rate = Rate::default();
        let first = json!({"downloaded":0,"total":100_000_000});
        let next = json!({"downloaded":21_000_000,"total":100_000_000});
        let _ = sample(&first, &mut rate, Duration::ZERO).unwrap();
        let job = sample(&next, &mut rate, Duration::from_secs(1)).unwrap();
        let line = job.download_line(Words::EN).unwrap();
        assert_eq!(line.fraction, Some(0.21));
        assert_eq!(line.text, "21 / 100 MB · 21.0 MB/s");
        let stored = serde_json::to_value(&job).unwrap();
        assert!(stored.get("download").is_none());
        for bad in [
            json!({"downloaded":1,"total":0}),
            json!({"downloaded":2,"total":1}),
            json!({"downloaded":"?","total":5}),
        ] {
            assert!(sample(&bad, &mut rate, Duration::from_secs(2)).is_none());
        }
    }
}
