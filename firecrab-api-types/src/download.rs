//! Decimal sizes and a rolling rate. The caller supplies elapsed time.
use std::collections::VecDeque;
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_five_seconds_count_and_three_steady_seconds_allow_an_estimate() {
        let mut rate = Rate::default();
        let mut reading = Reading::default();
        for seconds in 0..=6 {
            reading = rate.sample(
                Duration::from_secs(seconds),
                100 * seconds + 1000 * seconds.min(1),
                Some(3600),
            );
            if seconds < 5 {
                assert!(reading.remaining.is_none());
            }
        }
        assert_eq!(reading.bytes_per_second, Some(100.));
        assert_eq!(reading.remaining, Some(Remaining::Seconds(20)));
        let uneven = rate.sample(Duration::from_secs(7), 1900, Some(3600));
        assert_eq!(uneven.bytes_per_second, Some(140.));
        assert!(uneven.remaining.is_none());
        assert!(
            rate.sample(Duration::from_secs(8), 1, None)
                .bytes_per_second
                .is_none()
        );
    }

    #[test]
    fn decimal_numbers_use_one_unit_and_minutes_round_to_the_nearest_minute() {
        assert_eq!(amount(121_000_000, Some(191_000_000)), "121 / 191 MB");
        assert_eq!(amount(2_500_000_000, Some(4_000_000_000)), "2.5 / 4.0 GB");
        assert_eq!(size(588_000_000), "588 MB");
        assert_eq!(speed(23_500_000.), "23.5 MB");
        assert_eq!(Remaining::rounded(117.), Remaining::Minutes(2));
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rate {
    samples: VecDeque<(Duration, u64)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    pub bytes_per_second: Option<f64>,
    pub remaining: Option<Remaining>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Remaining {
    Seconds(u64),
    Minutes(u64),
}

impl Remaining {
    fn rounded(seconds: f64) -> Self {
        if seconds >= 60. {
            Self::Minutes((seconds / 60.).round() as u64)
        } else {
            Self::Seconds(seconds.round().max(1.) as u64)
        }
    }
}

impl Rate {
    pub fn sample(&mut self, now: Duration, done: u64, total: Option<u64>) -> Reading {
        if let Some(&(at, bytes)) = self.samples.back() {
            if now < at || done < bytes {
                self.samples.clear();
            } else if now == at {
                self.samples.pop_back();
            }
        }
        self.samples.push_back((now, done));
        let start = now.saturating_sub(Duration::from_secs(5));
        while self.samples.get(1).is_some_and(|(at, _)| *at <= start) {
            self.samples.pop_front();
        }
        let start = start.max(self.samples[0].0);
        let elapsed = (now - start).as_secs_f64();
        if elapsed == 0. {
            return Reading::default();
        }
        let rate = (done as f64 - self.at(start)) / elapsed;
        let remaining = total
            .filter(|&n| n > done && elapsed >= 5. && rate > 0. && self.steady(now))
            .map(|n| Remaining::rounded((n - done) as f64 / rate));
        Reading {
            bytes_per_second: Some(rate),
            remaining,
        }
    }

    fn at(&self, time: Duration) -> f64 {
        let i = self.samples.partition_point(|(t, _)| *t < time);
        let (end, b) = self.samples[i];
        if time == end {
            return b as f64;
        }
        let (start, a) = self.samples[i - 1];
        a as f64 + (b - a) as f64 * (time - start).as_secs_f64() / (end - start).as_secs_f64()
    }

    fn steady(&self, now: Duration) -> bool {
        let last = now - Duration::from_secs(3);
        if self.samples.iter().filter(|(t, _)| *t >= last).count() < 3 {
            return false;
        }
        let samples = [0, 1, 2, 3].map(|s| self.at(last + Duration::from_secs(s)));
        let mean = (samples[3] - samples[0]) / 3.;
        mean > 0.
            && samples
                .windows(2)
                .all(|w| (w[1] - w[0] - mean).abs() <= mean / 3.)
    }
}

pub fn amount(done: u64, total: Option<u64>) -> String {
    let Some(total) = total.filter(|n| *n > 0) else {
        return size(done);
    };
    let done = done.min(total) as f64;
    if total >= 1_000_000_000 {
        format!("{:.1} / {:.1} GB", done / 1e9, total as f64 / 1e9)
    } else {
        format!("{:.0} / {:.0} MB", done / 1e6, total as f64 / 1e6)
    }
}

pub fn size(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("{:.1} GB", bytes as f64 / 1e9)
    } else if bytes > 0 && bytes < 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{:.0} MB", bytes as f64 / 1e6)
    }
}

pub fn speed(rate: f64) -> String {
    if rate >= 1e9 {
        format!("{:.1} GB", rate / 1e9)
    } else {
        format!("{:.1} MB", rate / 1e6)
    }
}
