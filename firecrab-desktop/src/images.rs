//! The offline image index shared by all three search fields.

mod logos;
mod recipes;
mod search;

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::LazyLock;

use serde::Deserialize;

pub use logos::logo;
pub(crate) use logos::{brand, logo_key, logos};
pub use recipes::*;
use search::{Query, Rank};

#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Linux,
    Web,
    Database,
    Language,
    Tool,
    App,
}

#[derive(Debug, Deserialize)]
pub struct Known {
    pub key: &'static str,
    pub name: &'static str,
    pub reference: &'static str,
    pub kind: Kind,
    pub logo: &'static str,
    pub search: &'static str,
    pub tags: Vec<&'static str>,
    pub architectures: Vec<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Sandbox,
    Container,
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Suggestion {
    pub value: String,
    pub name: String,
    /// UTF-8 byte ranges in name. A match on an alias alone has none.
    pub ranges: Vec<Range<usize>>,
    pub logo: &'static str,
    pub about: String,
    pub installed: bool,
    pub fits: bool,
}

static IMAGES: LazyLock<Vec<Known>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("images/known.json")).expect("invalid image index")
});

// One column per Kind, in declaration order.
static KINDS: LazyLock<BTreeMap<&str, [&str; 6]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("images/kinds.json")).expect("invalid image search terms")
});

pub fn all() -> &'static [Known] {
    &IMAGES
}

fn repository(reference: &str) -> &str {
    let name = reference.split('@').next().unwrap_or_default();
    let name = match name.rsplit_once(':') {
        Some((repo, tag)) if !tag.contains('/') => repo,
        _ => name,
    };
    let name = name
        .strip_prefix("docker.io/")
        .or_else(|| name.strip_prefix("index.docker.io/"))
        .unwrap_or(name);
    name.strip_prefix("library/").unwrap_or(name)
}

pub fn known(reference: &str) -> Option<&'static Known> {
    let lower = reference.trim().to_ascii_lowercase();
    let repo = repository(&lower);
    all()
        .iter()
        .find(|image| image.key == repo || repository(image.reference) == repo)
}

impl Known {
    pub fn fits(&self, arch: &str) -> bool {
        let arch = match arch {
            "aarch64" => "arm64",
            "x86_64" => "amd64",
            "x86" => "386",
            _ => arch,
        };
        self.architectures.contains(&arch)
    }

    fn installed(&self, installed: &[String], tag: Option<&str>) -> bool {
        installed.iter().any(|item| {
            let name = item.split('@').next().unwrap_or_default();
            let repo = repository(name);
            if repo == self.key || repo == repository(self.reference) {
                return tag.is_none_or(|v| name.rsplit_once(':').is_some_and(|(_, t)| t == v));
            }
            // Local sandbox aliases look like ubuntu-26.04 or ubuntu-rootfs-26.04.
            self.kind == Kind::Linux
                && name
                    .strip_prefix(self.key)
                    .and_then(|tail| tail.strip_prefix('-'))
                    .is_some_and(|version| {
                        let version = version.strip_prefix("rootfs-").unwrap_or(version);
                        tag.map_or_else(
                            || {
                                self.tags.contains(&version)
                                    || version.starts_with(|c: char| c.is_ascii_digit())
                            },
                            |v| v == version,
                        )
                    })
        })
    }

    fn suggestion(&self, installed: &[String], arch: &str, tag: Option<&str>) -> Suggestion {
        let (value, name) = if let Some(tag) = tag {
            let repo = self
                .reference
                .rsplit_once(':')
                .map_or(self.reference, |(repo, _)| repo);
            (format!("{repo}:{tag}"), format!("{}:{tag}", self.name))
        } else {
            (self.reference.into(), self.name.into())
        };
        Suggestion {
            value,
            name,
            ranges: Vec::new(),
            logo: self.logo,
            about: format!("image.{}.about", self.key),
            installed: self.installed(installed, tag),
            fits: self.fits(arch),
        }
    }
}

fn kinds(query: &Query, languages: &[&str]) -> [Option<Rank>; 6] {
    std::array::from_fn(|i| {
        KINDS
            .iter()
            .filter(|(lang, _)| {
                languages.is_empty()
                    || matches!(**lang, "ko" | "ja" | "en" | "zh-Hans" | "zh-Hant")
                    || languages
                        .iter()
                        .any(|tag| tag.split(['-', '_']).next() == lang.split('-').next())
            })
            .filter_map(|(_, terms)| query.matches(terms[i]))
            .min()
    })
}

pub fn suggest(
    query: &str,
    place: Place,
    installed: &[String],
    languages: &[&str],
) -> Vec<Suggestion> {
    suggest_for(query, place, installed, languages, std::env::consts::ARCH)
}

/// An image for a remote sandbox may run on a different processor.
pub fn suggest_for(
    query: &str,
    place: Place,
    installed: &[String],
    languages: &[&str],
    arch: &str,
) -> Vec<Suggestion> {
    let text = query.trim();
    let accepts = |image: &&Known| place != Place::Sandbox || image.kind == Kind::Linux;
    let explicit = text.contains(['/', ':', '@']);
    let found = known(text).filter(accepts);
    if let Some((repo, prefix)) = text.rsplit_once(':')
        && !text.contains('@')
        && !prefix.contains('/')
        && let Some(image) = known(repo).filter(accepts)
    {
        let mut tags = Vec::new();
        for &tag in &image.tags {
            if tag.starts_with(prefix) {
                let mut row = image.suggestion(installed, arch, Some(tag));
                let start = image.name.len() + 1;
                row.ranges.push(0..image.name.len());
                if !prefix.is_empty() {
                    row.ranges.push(start..start + prefix.len());
                }
                tags.push(row);
            }
        }
        tags.sort_by_key(|s| (s.value != text, !s.installed));
        if !prefix.is_empty() && tags.first().is_none_or(|s| s.value != text) {
            tags.truncate(7);
            let mut row = image.suggestion(installed, arch, Some(prefix));
            row.value = text.into();
            row.name = text.into();
            tags.push(row);
        }
        tags.truncate(8);
        if !tags.is_empty() {
            return tags;
        }
    }

    // A full reference is a choice in its own right. Never silently replace a
    // digest, registry or an uncommon version with the catalog's default tag.
    if let Some(image) = found
        && text.contains([':', '@'])
    {
        let mut row = image.suggestion(installed, arch, None);
        row.value = text.into();
        row.name = text.into();
        row.installed = installed.iter().any(|v| v == text);
        return vec![row];
    }
    let query = Query::new(text);
    let kinds = kinds(&query, languages);
    let mut rows = Vec::new();
    for image in all().iter().filter(accepts) {
        let (rank, ranges) = if text.is_empty() {
            (Some(Rank::Name), Vec::new())
        } else {
            let (name, ranges) = query.name(image.name);
            let rank = [
                name,
                query.matches(image.key),
                query.matches(repository(image.reference)),
                query.matches(image.search),
                kinds[image.kind as usize],
                found
                    .filter(|hit| hit.key == image.key)
                    .map(|_| Rank::Search),
            ]
            .into_iter()
            .flatten()
            .min();
            (rank, ranges)
        };
        if let Some(rank) = rank {
            let mut row = image.suggestion(installed, arch, None);
            row.ranges = ranges;
            rows.push((rank, row));
        }
    }
    let raw = explicit && found.is_none();
    if !text.is_empty() {
        rows.sort_by_key(|(rank, row)| (*rank, !row.installed));
    }
    let count = if text.is_empty() {
        6
    } else if raw {
        7
    } else {
        8
    };
    let mut suggestions: Vec<_> = rows.into_iter().take(count).map(|(_, row)| row).collect();
    if raw {
        suggestions.push(Suggestion {
            name: text.into(),
            value: text.into(),
            ranges: Vec::new(),
            logo: if place == Place::Sandbox {
                "linux"
            } else {
                "app"
            },
            about: "image.custom.about".into(),
            installed: installed.iter().any(|r| r == text),
            fits: true,
        });
    }
    suggestions
}

pub(crate) fn luminance(color: u32) -> f32 {
    let linear = |shift: u32| {
        let c = ((color >> shift) & 255) as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0)
}

pub(crate) fn ink(dark: bool) -> u32 {
    if dark { 0xf1efe8 } else { 0x26251e }
}

/// Hue-free marks use text ink. Preserve the hue of other marks at 3:1 contrast.
pub fn color(key: &str, dark: bool) -> u32 {
    let brand = logos::brand(key).unwrap_or(0x686660);
    contrast(brand, if dark { 0x24231e } else { 0xf5f4f0 }, dark)
}

pub(crate) fn contrast(brand: u32, ground: u32, dark: bool) -> u32 {
    // Near-black marks can differ by a few units between channels.
    let [_, r, g, b] = brand.to_be_bytes();
    if r.max(g).max(b) - r.min(g).min(b) <= 10 {
        return ink(dark);
    }
    let bg = luminance(ground) + 0.05;
    let end = if dark { 255 } else { 0 };
    for step in 0..=16 {
        let mix =
            |shift: u32| ((((brand >> shift) & 255) * (16 - step) + end * step) / 16) << shift;
        let shade = mix(16) | mix(8) | mix(0);
        let fg = luminance(shade) + 0.05;
        if (if dark { fg / bg } else { bg / fg }) >= 3.0 {
            return shade;
        }
    }
    end * 0x010101
}

#[cfg(test)]
mod tests;
