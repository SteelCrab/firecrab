//! An icon belongs to the desktop. A sandbox's name and a container's id can change.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, LazyLock};

use crate::distro::{Distro, Logo};
use crate::host::Vm;
use crate::images;
use crate::words::Words;
use resvg::{tiny_skia, usvg};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

mod picture;
pub(crate) mod program;
pub use picture::{MAX_BYTES, Picture};
#[cfg(test)]
mod tests;

pub const BAG: &str = include_str!("../assets/podbag.svg");
pub const PODBAG: &str = include_str!("../assets/podbag-color.svg");

// The same paths are used for the window, the page and terminal pictures.
pub const LINES: [(&str, &str); 7] = [
    (
        "globe",
        "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM4 12h16M12 4c2.4 2.3 3.4 5 3.4 8s-1 5.7-3.4 8c-2.4-2.3-3.4-5-3.4-8s1-5.7 3.4-8",
    ),
    (
        "plug",
        "M9 3v5M15 3v5M5 8h14M7 8v4a5 5 0 0 0 10 0V8M12 17v4",
    ),
    (
        "box",
        "M12 3.5 19.5 7.5v9L12 20.5 4.5 16.5v-9zM4.5 7.5 12 11.5l7.5-4M12 11.5v9",
    ),
    ("shield", "M12 3 4 6v6c0 4 3 7 8 9 5-2 8-5 8-9V6z"),
    ("prompt", "M5 7.5l5 4.5-5 4.5M12.5 17H19"),
    (
        "host",
        "M4 5h16v5.5H4zM4 13.5h16V19H4zM7.5 7.8h.01M7.5 16.2h.01",
    ),
    ("bolt", "M14 2 3 14h8l-1 8 11-12h-8z"),
];

pub static LOGOS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut keys = vec![
        "ubuntu",
        "debian",
        "fedora",
        "alpine",
        "archlinux",
        "rocky",
        "opensuse",
        "kalilinux",
        "almalinux",
        "amazonlinux",
        "oraclelinux",
        "linux",
    ];
    for key in images::all().iter().map(|i| i.logo).chain(images::logos()) {
        if !keys.contains(&key) && (images::logos().any(|k| k == key) || key == "linux") {
            keys.push(key);
        }
    }
    keys
});

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Art {
    Logo(&'static str),
    Line(&'static str),
    Png(Arc<Picture>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub key: String,
    pub default: Art,
}

pub(crate) fn container_logo(image: &str) -> Option<&'static str> {
    images::known(image).map(|row| images::logo_key(row.logo))
}

impl Target {
    pub fn sandbox(vm: &Vm) -> Self {
        Self {
            key: format!("vm:{}", vm.id),
            default: Art::Logo(Distro::of(&vm.template).logo.key()),
        }
    }

    pub fn network(id: &str) -> Self {
        Self {
            key: format!("net:{id}"),
            default: Art::Line("globe"),
        }
    }

    pub fn container(vm: &str, name: &str, image: &str) -> Self {
        Self {
            key: format!("container:{vm}/{name}"),
            default: container_logo(image)
                .and_then(Art::brand)
                .unwrap_or(Art::Line("box")),
        }
    }

    pub fn tiles(&self) -> (Vec<Art>, usize) {
        let mut tiles = vec![self.default.clone()];
        tiles.extend(
            LINES
                .iter()
                .map(|&(key, _)| Art::Line(key))
                .filter(|a| *a != self.default),
        );
        let divider = tiles.len();
        tiles.extend(
            LOGOS
                .iter()
                .map(|key| Art::Logo(key))
                .filter(|a| *a != self.default),
        );
        (tiles, divider)
    }
}

impl Art {
    fn brand(key: &str) -> Option<Self> {
        LOGOS.iter().find(|&&k| k == key).map(|s| Self::Logo(s))
    }

    pub fn named(value: &str) -> Option<Self> {
        if let Some(key) = value.strip_prefix("logo:") {
            return Self::brand(key);
        }
        let key = value.strip_prefix("line:")?;
        LINES
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(k, _)| Self::Line(k))
    }

    pub fn value(&self) -> String {
        match self {
            Self::Logo(k) => format!("logo:{k}"),
            Self::Line(k) => format!("line:{k}"),
            Self::Png(p) => format!("png:{}", p.hash),
        }
    }

    pub fn name(&self, w: Words) -> String {
        match self {
            Self::Logo(key) => {
                if let Some(logo) = distro(key) {
                    if logo == Logo::Linux {
                        return "Linux".into();
                    }
                    return Distro::of(key).name;
                }
                if let Some(row) = images::all().iter().find(|row| row.logo == *key) {
                    return row.name.into();
                }
                match *key {
                    "minio" => "MinIO",
                    "web" => w.t("icon.web"),
                    "app" => w.t("icon.app"),
                    "database" => w.t("icon.database"),
                    "language" => w.t("icon.language"),
                    _ => w.t("icon.tool"),
                }
                .into()
            }
            Self::Line(key) => w
                .t(match *key {
                    "globe" => "icon.globe",
                    "plug" => "icon.plug",
                    "box" => "icon.box",
                    "shield" => "icon.shield",
                    "prompt" => "icon.prompt",
                    "host" => "icon.host",
                    _ => "icon.bolt",
                })
                .into(),
            Self::Png(_) => w.t("icon.png").into(),
        }
    }

    pub fn color(&self, ground: u32) -> u32 {
        let dark = images::luminance(ground) < 0.18;
        let brand = match self {
            Self::Logo(key) if distro(key).is_some() => Distro::of(key).color(dark),
            Self::Logo(key) => images::brand(key)
                .or_else(|| program::brand(key).map(|mark| mark.0))
                .unwrap_or(0x686660),
            _ if dark => 0xe9e6dc,
            _ => 0x777367,
        };
        images::contrast(brand, ground, dark)
    }

    pub fn path(&self) -> Option<&'static str> {
        match self {
            Self::Logo(key) => distro(key)
                .map(Logo::outline)
                .or_else(|| images::logo(key))
                .or_else(|| program::brand(key).map(|mark| mark.1)),
            Self::Line(key) => LINES
                .iter()
                .chain(&program::LINES)
                .find(|(k, _)| k == key)
                .map(|(_, path)| *path),
            _ => None,
        }
    }

    pub fn draw(&self, dark: bool, side: u32) -> Option<tiny_skia::Pixmap> {
        if let Self::Png(p) = self {
            return tiny_skia::Pixmap::decode_png(&p.bytes).ok();
        }
        let ink = self.color(if dark { 0x3a382f } else { 0xe6e4dc });
        let paint = if matches!(self, Self::Line(_)) {
            format!(
                r##"fill="none" stroke="#{ink:06x}" stroke-width="1.5" stroke-linejoin="round" stroke-linecap="round""##
            )
        } else {
            format!(r##"fill="#{ink:06x}""##)
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path d="{}" {paint}/></svg>"#,
            self.path()?
        );
        raster(&svg, side)
    }
}

pub fn raster(svg: &str, side: u32) -> Option<tiny_skia::Pixmap> {
    let tree =
        usvg::Tree::from_str(svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixels = tiny_skia::Pixmap::new(side, side)?;
    let scale = side as f32 / tree.size().width();
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    Some(pixels)
}

pub(crate) fn distro(key: &str) -> Option<Logo> {
    Logo::ALL.into_iter().find(|logo| logo.key() == key)
}

#[derive(Clone, Default)]
pub struct Icons(BTreeMap<String, Art>);

impl Icons {
    pub fn get(&self, target: &Target) -> Art {
        self.chosen(&target.key).unwrap_or(&target.default).clone()
    }

    pub fn chosen(&self, key: &str) -> Option<&Art> {
        self.0.get(key)
    }

    pub fn values(&self) -> BTreeMap<&str, String> {
        self.0
            .iter()
            .map(|(k, v)| (k.as_str(), v.value()))
            .collect()
    }

    pub(crate) fn picture(&self, hash: &str) -> Option<&[u8]> {
        self.0.values().find_map(|art| match art {
            Art::Png(p) if p.hash == hash => Some(p.bytes.as_slice()),
            _ => None,
        })
    }

    pub(crate) fn read(value: &Value, folder: &Path) -> Self {
        let mut icons = Self::default();
        for (key, value) in value.as_object().into_iter().flatten() {
            if let Some(art) = value
                .as_str()
                .and_then(|s| Art::named(s).or_else(|| Picture::load(folder, s)))
            {
                icons.0.insert(key.clone(), art);
            }
        }
        icons
    }

    pub(crate) fn set(&mut self, key: &str, art: Option<Art>) {
        if let Some(art) = art {
            self.0.insert(key.to_owned(), art);
        } else {
            self.0.remove(key);
        }
    }

    pub(crate) fn forget(&mut self, vm: &str) {
        self.0.retain(|key, _| owner(key) != Some(vm));
    }
}

fn owner(key: &str) -> Option<&str> {
    key.strip_prefix("vm:").or_else(|| {
        key.strip_prefix("container:")?
            .split_once('/')
            .map(|(vm, _)| vm)
    })
}

#[derive(Clone)]
pub(crate) enum Edit {
    Set(String, Option<Art>),
    Forget(String),
}

impl Edit {
    pub(crate) fn apply(
        &self,
        folder: &Path,
        icons: &mut Map<String, Value>,
    ) -> io::Result<Vec<String>> {
        let mut unused = vec![];
        match self {
            Self::Set(key, art) => {
                if let Some(Value::String(old)) = icons.remove(key) {
                    unused.push(old);
                }
                if let Some(art) = art {
                    if let Art::Png(p) = art {
                        p.write(folder)?;
                    }
                    icons.insert(key.clone(), Value::String(art.value()));
                }
            }
            // Another window may have changed the file since our last read.
            Self::Forget(vm) => icons.retain(|key, value| {
                if owner(key) != Some(vm) {
                    return true;
                }
                if let Value::String(old) = value {
                    unused.push(std::mem::take(old));
                }
                false
            }),
        }
        unused.retain(|old| !icons.values().any(|v| v == old));
        Ok(unused)
    }
}

#[cfg(feature = "window")]
impl Art {
    pub fn paint(
        &self,
        ui: &mut podbag_ui::ui::Ui,
        at: podbag_ui::Rect,
        ground: podbag_ui::Color,
        on: bool,
    ) {
        let alpha = if on { 1. } else { 0.45 };
        if let Self::Png(p) = self {
            if let Some(image) = p.image(on) {
                ui.p.image(image, at);
            }
            return;
        }
        let [r, g, b, _] = ground.to_u8();
        let ink = podbag_ui::rgb(self.color(u32::from_be_bytes([0, r, g, b]))).with_alpha(alpha);
        let side = if matches!(self, Self::Line(_)) {
            at.w * if at.w > 40. { 0.8 } else { 0.92 }
        } else {
            at.w
        };
        ui.p.icon(crate::icons::personal(self), at.center(side, side), ink);
    }
}
