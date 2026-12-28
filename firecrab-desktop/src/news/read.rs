//! Decode a small subset of the scene language. Never intern strings from a release.
use super::*;
use crate::scene::{Curve, Kind, Num, Part};
use std::sync::OnceLock;

const COLOURS: &[Key] = &[
    "none",
    "page",
    "sunken",
    "edge",
    "soft",
    "line",
    "wire",
    "ink",
    "ink2",
    "muted",
    "faint",
    "amber",
    "amberbg",
    "hold",
    "on",
    "ontint",
    "night",
    "term",
    "terminalTitle",
    "terminalText",
    "terminalInfo",
    "white",
    "ubuntu",
    "debian",
    "fedora",
    "alpine",
    "nginx",
    "postgres",
    "claude",
    "close",
    "minimize",
    "expand",
];

fn key(v: &Value, allowed: &[Key]) -> Option<Key> {
    let name = v.as_str()?;
    allowed.iter().copied().find(|s| *s == name)
}
fn bounded(v: &Value, lo: f64, hi: f64) -> Option<f64> {
    let n = v.as_f64()?;
    (lo..=hi).contains(&n).then_some(n)
}

fn number(value: &Value, lo: f64, hi: f64) -> Option<Num> {
    if value.is_number() {
        return Some(bounded(value, lo, hi)?.into());
    }
    let keys = value["keys"].as_array()?;
    if !(1..=64).contains(&keys.len()) || value.as_object()?.len() != 1 {
        return None;
    }
    let mut last = 0.;
    let mut frames = vec![];
    for frame in keys {
        let [time, n, curve] = frame.as_array()?.as_slice() else {
            return None;
        };
        let curve = match curve.as_str()? {
            "io" => Curve::Io,
            "out" => Curve::Out,
            "linear" => Curve::Linear,
            _ => return None,
        };
        last = bounded(time, last, 20.)?;
        frames.push((last, bounded(n, lo, hi)?, curve));
    }
    Some(Num::Keys(frames))
}

struct Reader<'a> {
    labels: &'a serde_json::Map<String, Value>,
    words: BTreeMap<Key, String>,
    count: usize,
}

impl Reader<'_> {
    fn text(&mut self, v: &Value) -> Option<Key> {
        static NAMES: OnceLock<Vec<String>> = OnceLock::new();
        let names = NAMES.get_or_init(|| (0..400).map(|i| format!("scene.news.slot{i}")).collect());
        let name = names.get(self.words.len())?.as_str();
        let value = v.as_str()?;
        let text = self.labels.get(value).map_or(Some(value), Value::as_str)?;
        self.words.insert(name, clean(text)?);
        Some(name)
    }

    fn pieces(&mut self, v: &Value, depth: u8) -> Option<Vec<Part>> {
        let parts = v.as_array()?;
        self.count += parts.len();
        if depth > 4 || parts.is_empty() || self.count > 400 {
            return None;
        }
        parts.iter().map(|p| self.part(p, depth)).collect()
    }

    fn part(&mut self, p: &Value, depth: u8) -> Option<Part> {
        let coord = |v: &Value| number(v, -1200., 1200.);
        let unit = |name: &str| number(&p[name], 0., 1.);
        let size = |name: &str| number(&p[name], 0., 1200.);
        let colour = |name: &str| key(&p[name], COLOURS);
        let width = || number(&p["width"], 0., 12.);
        let kind = match p["type"].as_str()? {
            "group" => Kind::Group {
                parts: self.pieces(&p["parts"], depth + 1)?,
            },
            "rect" => Kind::Rect {
                w: size("w")?,
                h: size("h")?,
                round: bounded(&p["round"], 0., 300.)?,
                fill: colour("fill")?,
                edge: colour("edge")?,
                width: width()?,
                dashed: key(&p["dashed"], &["", "4 4", "3 5"])?,
            },
            "dot" => Kind::Dot {
                radius: size("radius")?,
                fill: colour("fill")?,
                edge: colour("edge")?,
                width: width()?,
            },
            "text" => {
                let optional = |field: &str, hi| {
                    if p[field].is_null() {
                        Some(None)
                    } else {
                        Some(Some(number(&p[field], 0., hi)?))
                    }
                };
                Kind::Text {
                    value: self.text(&p["value"])?,
                    style: key(
                        &p["style"],
                        &["b", "h", "m", "m2", "s", "t", "t2", "tiny", "n"],
                    )?,
                    align: key(&p["align"], &["middle", "end", "start"])?,
                    colour: colour("colour")?,
                    room: bounded(&p["room"], 1., 1200.)?,
                    number: optional("number", 10000.)?,
                    format: key(&p["format"], &["", "clock", "floor"])?,
                    letters: optional("letters", 300.)?,
                    caret: optional("caret", 1.)?,
                }
            }
            "line" => {
                let points = p["points"].as_array()?;
                if !(2..=64).contains(&points.len()) {
                    return None;
                }
                let points = points
                    .iter()
                    .map(|pt| {
                        let [x, y] = pt.as_array()?.as_slice() else {
                            return None;
                        };
                        Some([coord(x)?, coord(y)?])
                    })
                    .collect::<Option<Vec<_>>>()?;
                Kind::Line {
                    points,
                    part: unit("part")?,
                    colour: colour("colour")?,
                    width: width()?,
                    dashed: key(&p["dashed"], &["", "3 5", "4 4"])?,
                }
            }
            "logo" => Kind::Logo {
                name: key(
                    &p["name"],
                    &[
                        "ubuntu", "debian", "fedora", "alpine", "nginx", "postgres", "claude",
                        "codex", "grok",
                    ],
                )?,
                colour: colour("colour")?,
                size: bounded(&p["size"], 1., 300.)?,
                lit: unit("lit")?,
            },
            "sign" => Kind::Sign {
                name: key(
                    &p["name"],
                    &[
                        "pointer",
                        "arrow",
                        "tick",
                        "cross",
                        "verified",
                        "plus",
                        "doc",
                        "box",
                        "globe",
                        "shield-check",
                        "terminal",
                        "host",
                        "folder",
                        "lock",
                    ],
                )?,
                colour: colour("colour")?,
                fill: colour("fill")?,
                w: size("w")?,
                h: size("h")?,
                stroke: bounded(&p["stroke"], 0., 6.)?,
            },
            "crab" => Kind::Crab {
                size: bounded(&p["size"], 1., 300.)?,
            },
            _ => return None,
        };
        Some(Part {
            x: coord(&p["x"])?,
            y: coord(&p["y"])?,
            opacity: unit("opacity")?,
            scale: number(&p["scale"], 0.01, 1.5)?,
            main: p["main"].as_bool()?,
            kind,
        })
    }
}

pub fn film(scene: &Value, words: &Value, lang: Lang) -> Option<Film> {
    let length = bounded(&scene["length"], 0.1, 20.)?;
    let dictionaries = words.as_object()?;
    if dictionaries.len() > 60 {
        return None;
    }
    for dictionary in dictionaries.values() {
        let labels = dictionary.as_object()?;
        if labels.len() > 400
            || labels
                .iter()
                .any(|(k, v)| clean(k).is_none() || v.as_str().and_then(clean).is_none())
        {
            return None;
        }
    }
    let labels = words
        .get(lang.tag())
        .or_else(|| words.get("en"))?
        .as_object()?;
    let mut reader = Reader {
        labels,
        words: BTreeMap::new(),
        count: 0,
    };
    let parts = reader.pieces(&scene["parts"], 1)?;
    let steps = scene["steps"].as_array()?;
    if steps.len() > 32 {
        return None;
    }
    let mut last = 0.;
    for step in steps {
        let [t, name] = step.as_array()?.as_slice() else {
            return None;
        };
        last = bounded(t, last, length)?;
        clean(name.as_str()?)?;
    }
    Some(Film {
        scene: Scene {
            key: "news",
            length,
            parts,
            steps: vec![],
        },
        words: reader.words,
    })
}
