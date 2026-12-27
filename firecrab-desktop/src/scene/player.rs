use super::Scene;
use std::time::{Duration, Instant};

pub struct Player {
    pub scene: Scene,
    pub time: f64,
    last: Option<Instant>,
    reduced: bool,
    listed: bool,
    held: bool,
}

impl Player {
    pub fn new(scene: Scene) -> Self {
        Self {
            scene,
            time: 0.,
            last: None,
            reduced: false,
            listed: false,
            held: false,
        }
    }

    pub fn seek(&mut self, step: usize) {
        let Some(&(start, _)) = self.scene.steps.get(step) else {
            return;
        };
        self.held = false;
        self.time = if self.reduced {
            self.scene.still(step)
        } else {
            start as f64
        };
        self.last = None;
    }

    pub fn pause(&mut self) {
        self.last = None
    }

    pub fn hold(&mut self, held: bool) {
        self.held = held;
        self.pause();
    }

    pub fn held(&self) -> bool {
        self.held
    }

    pub fn finished(&self) -> bool {
        self.time >= self.scene.length
    }

    pub fn watched(&self) -> bool {
        self.finished()
            || self.listed
            || self.reduced && self.scene.step(self.time) + 1 == self.scene.steps.len()
    }

    pub fn frame(&mut self, now: Instant, visible: bool, reduced: bool, listed: bool) -> bool {
        self.listed |= visible && listed;
        self.reduced = reduced && visible;
        if !visible || listed || self.finished() {
            self.pause();
            return false;
        }
        if reduced {
            self.time = self.scene.still(self.scene.step(self.time));
            self.pause();
            return false;
        }
        if self.held {
            return false;
        }
        if let Some(last) = self.last.replace(now) {
            let elapsed = now.saturating_duration_since(last);
            // A covered window or a sleeping computer can miss an entire step.
            if elapsed <= Duration::from_secs(1) {
                let elapsed = elapsed.min(Duration::from_millis(250));
                self.time = (self.time + elapsed.as_secs_f64()).min(self.scene.length)
            }
        }
        !self.finished()
    }

    pub fn progress(&self, step: usize) -> f64 {
        let Some(&(start, _)) = self.scene.steps.get(step) else {
            return 0.;
        };
        if self.reduced {
            return f64::from(self.scene.step(self.time) >= step);
        }
        let end = self
            .scene
            .steps
            .get(step + 1)
            .map_or(self.scene.length, |s| s.0 as f64);
        ((self.time - start as f64) / (end - start as f64)).clamp(0., 1.)
    }
}
