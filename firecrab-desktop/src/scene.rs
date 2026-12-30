use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

mod num;
mod parts;
use num::*;
pub use num::{Curve, Num, Point};
use parts::*;

pub type Key = &'static str;
pub trait Texts {
    fn t(&self, key: Key) -> &str;
}

#[derive(Serialize)]
pub struct Scene {
    pub key: Key,
    pub length: f64,
    pub steps: Vec<(f32, Key)>,
    pub parts: Vec<Part>,
}

pub type Part = Piece<Num>;
pub type Shape = Piece<f64>;

#[derive(Clone, Serialize)]
pub struct Piece<N> {
    pub x: N,
    pub y: N,
    pub opacity: N,
    pub scale: N,
    pub main: bool,
    #[serde(flatten)]
    pub kind: Kind<N>,
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Kind<N> {
    Rect {
        w: N,
        h: N,
        round: f64,
        fill: Key,
        edge: Key,
        width: N,
        dashed: Key,
    },
    Line {
        points: Vec<[N; 2]>,
        part: N,
        colour: Key,
        width: N,
        dashed: Key,
    },
    Dot {
        radius: N,
        fill: Key,
        edge: Key,
        width: N,
    },
    Text {
        value: Key,
        style: Key,
        align: Key,
        colour: Key,
        room: f64,
        number: Option<N>,
        format: Key,
        letters: Option<N>,
        caret: Option<N>,
    },
    Sign {
        name: Key,
        colour: Key,
        w: N,
        h: N,
        stroke: f64,
        fill: Key,
    },
    Logo {
        name: Key,
        colour: Key,
        size: f64,
        lit: N,
    },
    Crab {
        size: f64,
    },
    Group {
        parts: Vec<Piece<N>>,
    },
}

impl Scene {
    pub fn at(&self, t: f64) -> Vec<Shape> {
        let mut shapes = Vec::new();
        let t = if t.is_nan() {
            0.
        } else {
            t.clamp(0., self.length)
        };
        for part in &self.parts {
            part.draw(t, [0., 0.], 1., 1., &mut shapes)
        }
        shapes
    }
    pub fn json(&self) -> serde_json::Result<String> {
        serde_json::to_string(self)
    }
    pub fn step(&self, t: f64) -> usize {
        self.steps
            .partition_point(|&(s, _)| s as f64 <= t)
            .saturating_sub(1)
    }
    pub fn still(&self, step: usize) -> f64 {
        self.steps.get(step + 1).map_or(self.length, |s| s.0 as f64) - 0.03
    }
}

impl Part {
    fn draw(&self, t: f64, origin: Point, k: f64, o: f64, out: &mut Vec<Shape>) {
        let alpha = self.opacity.at(t).clamp(0., 1.);
        if alpha <= 0.003 {
            return;
        }
        let opacity = o * alpha;
        let x = origin[0] + k * self.x.at(t);
        let y = origin[1] + k * self.y.at(t);
        let scale = k * self.scale.at(t);
        let kind = match &self.kind {
            Kind::Group { parts } => {
                for part in parts {
                    part.draw(t, [x, y], scale, opacity, out)
                }
                return;
            }
            Kind::Rect {
                w,
                h,
                round,
                fill,
                edge,
                width,
                dashed,
            } => Kind::Rect {
                w: w.at(t).max(0.) * scale,
                h: h.at(t).max(0.) * scale,
                round: round * scale,
                fill,
                edge,
                width: width.at(t) * scale,
                dashed,
            },
            Kind::Line {
                points,
                part,
                colour,
                width,
                dashed,
            } => {
                let part = part.at(t).clamp(0., 1.);
                if part <= 0. {
                    return;
                }
                Kind::Line {
                    points: points
                        .iter()
                        .map(|[a, b]| [x + a.at(t) * scale, y + b.at(t) * scale])
                        .collect(),
                    part,
                    colour,
                    width: width.at(t) * scale,
                    dashed,
                }
            }
            Kind::Dot {
                radius,
                fill,
                edge,
                width,
            } => Kind::Dot {
                radius: radius.at(t) * scale,
                fill,
                edge,
                width: width.at(t) * scale,
            },
            Kind::Text {
                value,
                style,
                align,
                colour,
                room,
                number,
                format,
                letters,
                caret,
            } => {
                let read = |v: &Option<Num>| v.as_ref().map(|n| n.at(t));
                Kind::Text {
                    value,
                    style,
                    align,
                    colour,
                    room: room * scale,
                    number: read(number),
                    format,
                    letters: read(letters),
                    caret: read(caret),
                }
            }
            Kind::Sign {
                name,
                colour,
                w,
                h,
                stroke,
                fill,
            } => Kind::Sign {
                name,
                colour,
                w: w.at(t) * scale,
                h: h.at(t) * scale,
                stroke: *stroke,
                fill,
            },
            Kind::Logo {
                name,
                colour,
                size,
                lit,
            } => Kind::Logo {
                name,
                colour,
                size: size * scale,
                lit: lit.at(t).clamp(0., 1.),
            },
            Kind::Crab { size } => Kind::Crab { size: size * scale },
        };
        out.push(Shape {
            x,
            y,
            scale,
            opacity,
            main: self.main,
            kind,
        })
    }
}

impl Shape {
    pub fn label(&self, texts: &impl Texts) -> String {
        let Kind::Text {
            value,
            number,
            format,
            letters,
            caret,
            ..
        } = self.kind
        else {
            return String::new();
        };
        let raw = if is_text(value) {
            texts.t(value)
        } else {
            value
        };
        if let Some(n) = number {
            let n = match format {
                "clock" => {
                    let m = (n * 6.).floor() as u32 * 10;
                    format!("{:02}:{:02}", m / 60 % 24, m % 60)
                }
                "floor" => n.floor().to_string(),
                _ => n.round().to_string(),
            };
            return raw.replace("{count}", &n);
        }
        if let Some(count) = letters {
            let mut s = raw
                .graphemes(true)
                .take(count.floor() as usize)
                .collect::<String>();
            if caret.is_some_and(|v| v > 0.5) && s.len() < raw.len() {
                s.push('|')
            }
            return s;
        }
        raw.to_owned()
    }
}

pub fn fit(
    text: &str,
    size: f64,
    room: f64,
    mut width: impl FnMut(&str, f64) -> f64,
) -> (String, f64) {
    let size = size.max(9.5);
    let measured = width(text, size);
    if measured <= room {
        return (text.to_owned(), size);
    }
    let minimum = (size * 0.85).max(9.5);
    let mut size = (size * room / measured).max(minimum);
    if size > minimum && width(text, size) > room {
        size = minimum
    }
    if width(text, size) <= room {
        return (text.to_owned(), size);
    }
    let mut short = String::new();
    for ch in text.graphemes(true) {
        let len = short.len();
        short.push_str(ch);
        short.push('…');
        if width(&short, size) > room {
            short.truncate(len);
            break;
        }
        short.pop();
    }
    if width("…", size) <= room {
        short.push('…')
    }
    (short, size)
}

macro_rules! path {
    ($(($x:expr, $y:expr)),+ $(,)?) => { [$( [f64::from($x), f64::from($y)] ),+] };
}
mod ai;
mod ai_acct;
mod ai_all;
mod ai_auto;
mod ai_ctl;
mod ai_work;
mod app;
mod container;
mod edit;
mod host;
mod icon;
mod image;
mod kernel;
mod network;
pub(crate) mod news;
mod podbag;
mod schedule;
mod service;
mod ssh;
mod update;
mod use_acct;
mod use_all;
mod use_auto;
mod use_ctl;
mod use_work;
mod volume;

pub const EDIT_FEATURE: (Key, Key, Key, Key) =
    ("edit", "news.edit.title", "news.edit.sentence", "overview");

pub const KEYS: [&str; 25] = [
    "edit",
    "guide/ssh",
    "use/ssh",
    "image",
    "kernel",
    "network",
    "volume",
    "schedule",
    "host",
    "service",
    "update",
    "container",
    "podbag",
    "icon",
    "app",
    "ai/all",
    "ai/ctl",
    "ai/acct",
    "ai/auto",
    "ai/work",
    "use/all",
    "use/ctl",
    "use/acct",
    "use/auto",
    "use/work",
];

impl Scene {
    pub fn new(key: &str) -> Option<Self> {
        Some(match key {
            "edit" => edit::scene(12.),
            "image" => image::scene(),
            "kernel" => kernel::scene(),
            "network" => network::scene(),
            "volume" => volume::scene(),
            "schedule" => schedule::scene(),
            "host" => host::scene(),
            "service" => service::scene(),
            "update" => update::scene(),
            "container" => container::scene(),
            "podbag" => podbag::scene(),
            "icon" => icon::scene(),
            "app" => app::scene(),
            "guide/ssh" => ssh::guide(),
            "use/ssh" => ssh::usage(),
            "ai/all" => ai_all::scene(),
            "ai/ctl" => ai_ctl::scene(false),
            "ai/acct" => ai_acct::scene(true),
            "ai/auto" => ai_auto::scene(),
            "ai/work" => ai_work::scene(),
            "use/all" => use_all::scene(),
            "use/ctl" => use_ctl::scene(),
            "use/acct" => use_acct::scene(true),
            "use/auto" => use_auto::scene(),
            "use/work" => use_work::scene(),
            _ => return None,
        })
    }
}

mod player;
pub use player::Player;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Accounts {
    None,
    One,
    Several,
}

#[derive(Clone, Copy)]
pub(crate) struct Films {
    pub accounts: Accounts,
    pub folder: bool,
}

impl Films {
    pub fn scene(self, key: &str, screen: bool) -> Option<Scene> {
        if key == "ai/ctl" {
            return Some(ai_ctl::scene(self.folder));
        }
        Scene::with_accounts(key, self.accounts, screen)
    }
}

impl Scene {
    /// Only offer scenes backed by actions available on this computer.
    pub fn ready(key: &str) -> Option<Self> {
        match key {
            "feature.edit" => Self::new(EDIT_FEATURE.0),
            "edit" | "podbag" | "container" | "icon" | "app" | "image" | "kernel" | "network"
            | "volume" | "schedule" | "host" | "update" | "guide/ssh" | "use/ssh" => Self::new(key),
            // Linux runs the service directly. Its sandboxes survive a service stop.
            "service" if cfg!(any(target_os = "macos", windows)) => Self::new(key),
            _ => None,
        }
    }

    pub fn with_accounts(key: &str, accounts: Accounts, screen: bool) -> Option<Self> {
        match key {
            "ai/acct" if accounts != Accounts::None => {
                Some(ai_acct::scene(accounts == Accounts::Several))
            }
            "use/acct" if accounts != Accounts::None => {
                Some(use_acct::scene(accounts == Accounts::Several))
            }
            "guide/ssh" | "use/ssh" | "ai/all" | "use/all" | "ai/ctl" | "use/ctl" => Self::new(key),
            "ai/work" | "use/work" if screen => Self::new(key),
            _ => None,
        }
    }

    pub fn seen_key(&self) -> String {
        format!("scene.{}", self.key.rsplit('/').next().unwrap_or(self.key))
    }

    pub fn labels(&self) -> Vec<Key> {
        fn collect(parts: &[Part], labels: &mut Vec<Key>) {
            for part in parts {
                match &part.kind {
                    Kind::Group { parts } => collect(parts, labels),
                    Kind::Text { value, .. } if is_text(value) => labels.push(value),
                    _ => {}
                }
            }
        }
        let mut labels = self.steps.iter().map(|s| s.1).collect();
        collect(&self.parts, &mut labels);
        labels
    }
}

fn is_text(value: &str) -> bool {
    value.starts_with("scene.")
        || value.starts_with("ssh.")
        || matches!(value, "word.copy" | "ai.add")
        || matches!(
            value,
            "command.busy"
                | "terminal.open"
                | "feature.icon"
                | "state.starting"
                | "group.service.name"
                | "guide.browser"
                | "ai.gauge.week"
                | "ai.work"
                | "ai.model"
                | "usage.all"
                | "sidebar.linux_images"
                | "field.cpu"
                | "field.memory"
                | "field.disk"
                | "controls.rename"
                | "controls.resources"
                | "word.delete"
        )
}
