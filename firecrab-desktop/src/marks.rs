//! Provider names, model families and artwork shared with the browser.

use crate::ai::Provider;
use resvg::{tiny_skia, usvg};
use std::sync::{LazyLock, OnceLock};

#[derive(Debug)]
pub struct Mark {
    pub key: &'static str,
    #[cfg(feature = "window")]
    pub(crate) models: &'static str,
    pub(crate) index: u8,
    pub(crate) layers: Vec<Layer>,
    body: &'static str,
    trees: [OnceLock<Option<usvg::Tree>>; 2],
}

impl PartialEq for Mark {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index
    }
}

impl Eq for Mark {}

impl std::hash::Hash for Mark {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.index.hash(state);
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
pub(crate) struct Layer {
    pub path: &'static str,
    pub outline: bool,
    pub tint: Option<[u32; 2]>,
    pub opacity: u8,
}

// Flat paths stay masks, so currentColor follows the ink of each particular row.
fn layers(body: &'static str) -> Vec<Layer> {
    if body.contains("<defs>") {
        return Vec::new();
    }
    body.split("<path d=\"")
        .skip(1)
        .filter_map(|path| {
            let (path, attrs) = path.split_once('"')?;
            let tint = attrs.split_once("light-dark(#").and_then(|(_, s)| {
                let (day, night) = s.split_once(')')?.0.split_once(",#")?;
                Some([
                    u32::from_str_radix(day, 16).ok()?,
                    u32::from_str_radix(night, 16).ok()?,
                ])
            });
            let opacity = attrs
                .split_once("fill-opacity=\"")
                .and_then(|(_, s)| s.split_once('"')?.0.parse::<f32>().ok())
                .unwrap_or(1.);
            Some(Layer {
                path,
                outline: attrs.contains("fill=\"none\""),
                tint,
                opacity: (opacity * 255.).round() as u8,
            })
        })
        .collect()
}

pub static MARKS: LazyLock<Vec<Mark>> = LazyLock::new(|| {
    let mut index = 0;
    include_str!("../assets/web/scene.svg")
        .split("<symbol id=\"film-")
        .filter_map(|symbol| {
            let (key, rest) = symbol.split_once('"')?;
            let (attrs, rest) = rest.split_once('>')?;
            let _models = attrs.split_once("data-models=\"")?.1.split_once('"')?.0;
            let body = rest.split_once("</symbol>")?.0;
            let layers = layers(body);
            let mark = Mark {
                key,
                #[cfg(feature = "window")]
                models: _models,
                index,
                layers,
                body,
                trees: Default::default(),
            };
            // Each gradient needs one glyph per theme. Flat marks use one per layer.
            index += if mark.layers.is_empty() {
                2
            } else {
                mark.layers.len() as u8
            };
            Some(mark)
        })
        .collect()
});

fn tone(pair: &str, dark: bool) -> Option<&str> {
    let (light, night) = pair.split_once(',')?;
    Some(if dark { night } else { light })
}

impl Mark {
    pub fn named(key: &str) -> Option<&'static Self> {
        MARKS.iter().find(|m| m.key.eq_ignore_ascii_case(key))
    }

    pub fn provider(provider: Provider) -> &'static Self {
        // The first symbol is the plug for a custom provider.
        Self::named(provider.entry().mark).unwrap_or(&MARKS[0])
    }

    // Resolve CSS colours before passing the embedded paths to the SVG renderer.
    fn parse(&self, dark: bool) -> Option<usvg::Tree> {
        let ink = if dark { "#f1efe8" } else { "#26251e" };
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" color="{ink}" fill="currentColor">"#
        );
        let mut body = self.body;
        while let Some((prefix, rest)) = body.split_once("light-dark(") {
            let (pair, rest) = rest.split_once(')')?;
            svg.push_str(prefix);
            svg.push_str(tone(pair, dark)?);
            body = rest;
        }
        svg.push_str(body);
        svg.push_str("</svg>");
        usvg::Tree::from_str(&svg, &usvg::Options::default(), &usvg::Resolvers::default()).ok()
    }

    fn tree(&self, dark: bool) -> Option<&usvg::Tree> {
        self.trees[usize::from(dark)]
            .get_or_init(|| self.parse(dark))
            .as_ref()
    }

    pub(crate) fn draw(&self, dark: bool, w: u32, h: u32) -> Option<tiny_skia::Pixmap> {
        let tree = self.tree(dark)?;
        let transform = tiny_skia::Transform::from_scale(w as f32 / 24., h as f32 / 24.);
        let mut image = tiny_skia::Pixmap::new(w, h)?;
        resvg::render(tree, transform, &mut image.as_mut());
        Some(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_lock_and_computer_keep_their_open_outlines() {
        for key in ["lock", "laptop", "custom"] {
            assert!(Mark::named(key).unwrap().layers[0].outline);
        }
        assert!(!Mark::named("opencode").unwrap().layers[0].outline);
    }

    #[test]
    fn a_gradient_reuses_one_tree_per_tone_across_sizes_and_fades() {
        let mark = MARKS.iter().find(|m| m.layers.is_empty()).unwrap();
        let first = mark.tree(false).unwrap();
        let _ = mark.draw(false, 12, 24).unwrap();
        let second = mark.tree(false).unwrap();
        let night = mark.tree(true).unwrap();
        assert!(std::ptr::eq(first.root(), second.root()));
        assert!(!std::ptr::eq(first.root(), night.root()));
    }
}
