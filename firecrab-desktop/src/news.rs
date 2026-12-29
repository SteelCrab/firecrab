//! Release history shared by the window, the browser and the terminal.
mod read;
#[cfg(test)]
mod tests;

use crate::lang::Lang;
use crate::scene::{Key, Scene, Texts};
use crate::words::Words;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub const LIMIT: usize = 3_000_000;
pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const LOG: &str = include_str!("../../CHANGELOG.md");

#[derive(Serialize)]
pub struct Edition {
    pub known: bool,
    pub version: String,
    pub date: String,
    pub features: Vec<Feature>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<Feature>,
}

#[derive(Serialize)]
pub struct Feature {
    pub title: String,
    pub sentence: String,
    pub place: Option<Key>,
    pub film: Option<Film>,
}

#[derive(Serialize)]
pub struct Film {
    pub scene: Scene,
    pub words: BTreeMap<Key, String>,
}

impl Texts for &Film {
    fn t(&self, key: Key) -> &str {
        self.words.get(key).map_or("", String::as_str)
    }
}

// The only destinations release data can request.
pub fn place(name: &str) -> Option<Key> {
    [
        "usage",
        "kernels",
        "images",
        "chat",
        "work",
        "overview",
        "ssh-keys",
        "terminal",
        "apps",
        "new",
        "containers",
        "ai",
        "accounts",
    ]
    .into_iter()
    .find(|known| *known == name)
}

pub fn number(version: &str) -> Option<[u32; 3]> {
    let mut fields = version.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        let field = fields.next()?;
        *n = field.parse().ok()?;
        if n.to_string() != field {
            return None;
        }
    }
    fields.next().is_none().then_some(result)
}

type Story = (Key, Key, Key, Key);
type Release = (Key, &'static [Story], Option<Story>);

fn history() -> [Release; 5] {
    [
        (
            "0.6.0",
            &[
                ("usage", "news.usage.title", "news.usage.sentence", "usage"),
                (
                    "kernels",
                    "news.kernels.title",
                    "news.kernels.sentence",
                    "kernels",
                ),
                (
                    "images",
                    "news.images.title",
                    "news.images.sentence",
                    "images",
                ),
                ("menu", "news.menu.title", "news.menu.sentence", "overview"),
                ("keys", "news.keys.title", "news.keys.sentence", "ssh-keys"),
            ],
            Some((
                "regular",
                "news.regular.title",
                "news.regular.sentence",
                "terminal",
            )),
        ),
        (
            "0.5.3",
            &[
                ("chat", "news.chat.title", "news.chat.sentence", "chat"),
                (
                    "providers",
                    "news.providers.title",
                    "news.providers.sentence",
                    "accounts",
                ),
                crate::scene::EDIT_FEATURE,
                (
                    "inside",
                    "news.inside.title",
                    "news.inside.sentence",
                    "terminal",
                ),
                ("ssh", "news.ssh.title", "news.ssh.sentence", "ssh-keys"),
            ],
            Some(("icon", "feature.icon", "scene.icon.step2", "overview")),
        ),
        (
            "0.5.2",
            &[
                (
                    "terminal",
                    "news.terminal.title",
                    "news.terminal.sentence",
                    "terminal",
                ),
                (
                    "account",
                    "news.account.title",
                    "news.account.sentence",
                    "apps",
                ),
            ],
            None,
        ),
        (
            "0.5.1",
            &[
                ("files", "news.files.title", "news.files.sentence", "apps"),
                ("details", "news.details.title", "news.details.sentence", ""),
            ],
            None,
        ),
        (
            "0.5.0",
            &[
                ("new", "news.new.title", "news.new.sentence", "new"),
                (
                    "windows",
                    "news.windows.title",
                    "news.windows.sentence",
                    "apps",
                ),
                (
                    "containers",
                    "news.containers.title",
                    "news.containers.sentence",
                    "containers",
                ),
                ("ai", "news.ai.title", "news.ai.sentence", "ai"),
            ],
            None,
        ),
    ]
}

pub fn changelog(version: &str) -> Option<&'static str> {
    let entry = LOG
        .split_once(&format!("\n## [{version}] - "))
        .or_else(|| {
            // The development build has the next edition before it has a release date.
            if number(CURRENT) < number(version) {
                LOG.split_once("\n## [Unreleased]")
            } else {
                None
            }
        })?;
    entry.1.split("\n## ").next()
}

fn translations(key: Key) -> Value {
    Value::Object(
        Lang::available()
            .map(|lang| (lang.tag().into(), json!(lang.get(key))))
            .collect(),
    )
}

fn story(&(key, title, sentence, destination): &Story) -> Value {
    let scene = crate::scene::news::film(key);
    let keys = scene.labels();
    let words = Lang::available()
        .map(|lang| {
            let labels = keys
                .iter()
                .map(|&name| (name.to_owned(), json!(Words { lang }.t(name))))
                .collect();
            (lang.tag().to_owned(), Value::Object(labels))
        })
        .collect::<serde_json::Map<_, _>>();
    json!({"title":translations(title),"sentence":translations(sentence),
        "film":scene,"words":words,"place":(!destination.is_empty()).then_some(destination)})
}

pub fn export() -> Value {
    let versions = history()
        .into_iter()
        .map(|(version, entries, other)| {
            let features = entries.iter().map(story).collect::<Vec<_>>();
            let date = changelog(version)
                .and_then(|s| s.lines().next())
                .unwrap_or_default();
            let mut edition = json!({"version":version,"date":date,"features":features});
            if let Some(item) = other {
                edition["other"] = story(&item);
            }
            edition
        })
        .collect::<Vec<_>>();
    json!({"format":1,"versions":versions})
}

pub fn local(lang: Lang, through: &str) -> Vec<Edition> {
    static FILE: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let bytes = FILE.get_or_init(|| serde_json::to_vec(&export()).unwrap_or_default());
    read(bytes, lang)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| number(&e.version) <= number(through))
        .collect()
}

fn clean(text: &str) -> Option<String> {
    let value: String = text
        .chars()
        .filter(|c| !c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        .collect();
    let lower = value.to_ascii_lowercase();
    (value.chars().count() <= 300
        && !lower.contains(['<', '>'])
        && !["//", "www.", "javascript:", "mailto:", "data:", "]("]
            .iter()
            .any(|s| lower.contains(s)))
    .then_some(value)
}

pub fn read(bytes: &[u8], lang: Lang) -> Option<Vec<Edition>> {
    if bytes.len() > LIMIT {
        return None;
    }
    let doc: Value = serde_json::from_slice(bytes).ok()?;
    if doc["format"] != 1 {
        return None;
    }
    let versions = doc["versions"].as_array()?;
    if !(1..=60).contains(&versions.len()) {
        return None;
    }
    let mut previous = None;
    let mut editions = Vec::new();
    for v in versions {
        let version = v["version"].as_str()?;
        let n = number(version)?;
        if previous.is_some_and(|p| p <= n) || n < [0, 5, 0] {
            return None;
        }
        previous = Some(n);
        let date = v["date"].as_str()?;
        if !date.is_empty()
            && (date.len() != 10 || !date.bytes().all(|c| c.is_ascii_digit() || c == b'-'))
        {
            return None;
        }
        let items = v["features"].as_array()?;
        let other = v.get("other");
        if items.len() + usize::from(other.is_some()) > 8 {
            return None;
        }
        let feature = |item: &Value| {
            let local = |key: &str| {
                let entries = item[key].as_object()?;
                if entries.len() > 60
                    || entries
                        .values()
                        .any(|v| v.as_str().and_then(clean).is_none())
                {
                    return None;
                }
                clean(
                    entries
                        .get(lang.tag())
                        .or_else(|| entries.get("en"))?
                        .as_str()?,
                )
            };
            Some(Feature {
                title: local("title")?,
                sentence: local("sentence")?,
                place: item["place"].as_str().and_then(place),
                film: read::film(&item["film"], &item["words"], lang),
            })
        };
        editions.push(Edition {
            known: true,
            version: version.into(),
            date: date.into(),
            features: items.iter().map(feature).collect::<Option<_>>()?,
            other: match other {
                Some(item) => Some(feature(item)?),
                None => None,
            },
        });
    }
    Some(editions)
}
