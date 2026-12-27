//! Command demonstrations. Time and the caller's language determine every frame.

mod story;

use serde::Deserialize;
use unicode_segmentation::UnicodeSegmentation;

use crate::plans::Control;
pub use story::{film, film_for};

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub from: f32,
    pub caption: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub step: usize,
    pub stage: Stage,
    pub pointer: Option<Pointer>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Scene(Scene),
    Form { fields: Vec<Shown>, run: Press },
    Terminal { line: String, out: Vec<String> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Idle,
    Hover,
    Down,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub field: String,
    pub label: String,
    pub control: Control,
    pub value: String,
    pub choices: Vec<String>,
    pub selected: Option<usize>,
    pub active: bool,
    pub logo: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Start,
    Field(usize),
    Run,
}

/// Positions are relative to controls. A face only interpolates their centers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    pub from: Target,
    pub to: Target,
    pub progress: f32,
    pub pressed: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Scene {
    pub things: Vec<Thing>,
    pub links: Vec<Link>,
    /// Rows of the command's answer, split into cells when it prints a table.
    #[serde(skip)]
    pub table: Vec<Vec<String>>,
    /// Interpolate from the same key in the first scene.
    #[serde(skip)]
    pub progress: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Thing {
    pub key: String,
    pub kind: ThingKind,
    pub name: String,
    #[serde(default)]
    pub logo: String,
    pub state: State,
    #[serde(default)]
    pub note: String,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum ThingKind {
    Computer,
    Sandbox,
    Folder,
    Volume,
    Network,
    Image,
    Pool,
    Clock,
    Host,
    Service,
    Container,
    Terminal,
    Table,
    Internet,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    New,
    Gone,
    Busy,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Link {
    pub from: usize,
    pub to: usize,
    pub state: LinkState,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum LinkState {
    Dashed,
    Joined,
    Cut,
    Flow,
}

#[derive(Clone, Debug)]
pub struct Film {
    steps: Vec<Step>,
    before: Option<Scene>,
    fields: Vec<Shown>,
    line: String,
    out: Vec<String>,
    after: Option<Scene>,
    length: f32,
}

const MOVE: f32 = 0.35;
const CLICK: f32 = 0.15;
const ANSWER: f32 = 1.6;
const END: f32 = 2.4;

fn ease(fraction: f32) -> f32 {
    1.0 - (1.0 - fraction.clamp(0.0, 1.0)).powi(3)
}

impl Film {
    pub fn length(&self) -> f32 {
        self.length
    }

    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn at(&self, seconds: f32) -> Frame {
        let time = seconds.max(0.0).min(self.length);
        let step = self
            .steps
            .partition_point(|s| s.from <= time)
            .saturating_sub(1);
        let elapsed = time - self.steps[step].from;
        if step == 0
            && let Some(scene) = &self.before
        {
            return scene.frame(step, 1.0);
        }
        if step + 1 == self.steps.len()
            && let Some(scene) = &self.after
        {
            return scene.frame(step, ease(elapsed / 0.6));
        }
        let index = step - usize::from(self.before.is_some());
        if index == self.fields.len() {
            let hold = self.length
                - self.steps[step].from
                - ANSWER
                - if self.after.is_some() { END } else { 0.0 };
            if elapsed >= hold {
                let fraction = ((elapsed - hold) / (ANSWER * 0.8)).clamp(0.0, 1.0);
                let count = (fraction * self.out.len() as f32) as usize;
                return Frame {
                    step,
                    pointer: None,
                    stage: Stage::Terminal {
                        line: self.line.clone(),
                        out: self.out[..count].to_vec(),
                    },
                };
            }
            return self.form(step, index, (elapsed - (hold - MOVE - CLICK)).max(0.0));
        }
        self.form(step, index, elapsed)
    }

    fn form(&self, step: usize, index: usize, elapsed: f32) -> Frame {
        let mut fields = self.fields.clone();
        for (i, field) in fields.iter_mut().enumerate().skip(index) {
            field.active = i == index;
            if i != index || elapsed < MOVE {
                field.value.clear();
                field.selected = None;
                field.logo = None;
            } else if matches!(field.control, Control::Text | Control::Search) {
                let typed = elapsed - MOVE;
                let count = field.value.graphemes(true).count();
                let rate = 18.0_f32.max(count as f32 / 0.9);
                if typed < 0.9 {
                    field.value = field
                        .value
                        .graphemes(true)
                        .take((rate * typed) as usize)
                        .collect();
                }
            }
        }
        let button = index == fields.len();
        let pressed = (MOVE..MOVE + CLICK).contains(&elapsed);
        let run = if !button {
            Press::Idle
        } else if pressed {
            Press::Down
        } else {
            Press::Hover
        };
        let pointer = Pointer {
            from: index.checked_sub(1).map_or(Target::Start, Target::Field),
            to: if button {
                Target::Run
            } else {
                Target::Field(index)
            },
            progress: ease(elapsed / MOVE),
            pressed,
        };
        Frame {
            step,
            stage: Stage::Form { fields, run },
            pointer: Some(pointer),
        }
    }
}

impl Scene {
    fn frame(&self, step: usize, progress: f32) -> Frame {
        let mut scene = self.clone();
        scene.progress = progress;
        Frame {
            step,
            stage: Stage::Scene(scene),
            pointer: None,
        }
    }
}

#[cfg(test)]
mod tests;
