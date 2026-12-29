//! The window's icons, in a 24 x 24 box.

use podbag_ui::icons::{self, IconDef};
use podbag_ui::{Color, Paint, Rect, rgb};

use crate::distro::Logo;
use crate::marks::{MARKS, Mark};

#[repr(u16)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Plus,
    More,
    Left,
    Right,
    Folder,
    Warning,
    Minimize,
    Maximize,
    Restore,
    Close,
    Menu,
    Check,
    Prompt,
    Copy,
    Down,
    Side,
    Search,
    Box,
    Win,
    Image,
    Net,
    Disk,
    Clock,
    Host,
    Gear,
    Up,
    Play,
    Pause,
    Again,
    Ext,
    Doc,
    BulletList,
    Shield,
    Account,
    Monitor,
    Globe,
    Plug,
    Power,
    Eye,
    Hand,
    Bolt,
    Sliders,
    AgentPointer,
    Key,
    Tag,
    Chip,
    Kernel,
    Memory,
    Drive,
    Bag,
    Podbag,
    PodbagInk,
    Pencil,
    Chat,
    Trash,
    /// The first of `Logo::ALL`, which follow here.
    Logos,
}

impl Icon {
    pub fn id(self) -> u16 {
        self as u16
    }

    pub fn model(provider: crate::ai::Provider, name: &str) -> &'static Mark {
        for word in name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
        {
            if let Some(mark) = MARKS.iter().find(|m| {
                m.models.split_ascii_whitespace().any(|s| {
                    s.eq_ignore_ascii_case(word)
                        || s.eq_ignore_ascii_case(
                            word.trim_end_matches(|c: char| c.is_ascii_digit()),
                        )
                })
            }) {
                return mark;
            }
        }
        Mark::provider(provider)
    }

    pub fn logo(logo: Logo) -> u16 {
        Self::Logos as u16 + logo as u16
    }
}

impl Mark {
    fn rgba(&self, dark: bool, width: u32, height: u32) -> Option<Vec<u8>> {
        let image = self.draw(dark, width, height)?;
        let pixels = image.pixels().iter().flat_map(|pixel| {
            let c = pixel.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        });
        Some(pixels.collect())
    }

    pub fn paint(&self, p: &mut Paint, at: Rect, dark: bool, ink: Color) {
        let id = self.icon(dark);
        if self.layers.is_empty() {
            p.icon(id, at, ink);
            return;
        }
        for (i, layer) in self.layers.iter().enumerate() {
            let color = layer
                .tint
                .map_or(ink, |t| rgb(t[usize::from(dark)]).with_alpha(ink.a));
            p.icon(
                id + i as u16,
                at,
                color.with_alpha(f32::from(layer.opacity) / 255.),
            );
        }
    }
}

static IMAGE_BASE: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

pub fn image(key: &str) -> u16 {
    let Some(&base) = IMAGE_BASE.get() else {
        return Icon::Box.id();
    };
    crate::images::all()
        .iter()
        .position(|row| row.logo == key)
        .map_or(Icon::Box.id(), |i| base + i as u16)
}

static PERSONAL: std::sync::OnceLock<u16> = std::sync::OnceLock::new();

fn personal_icons() -> impl Iterator<Item = crate::identity::Art> {
    use crate::identity::{Art, LINES, LOGOS, program};
    LINES
        .iter()
        .map(|(key, _)| Art::Line(key))
        .chain(LOGOS.iter().map(|key| Art::Logo(key)))
        .chain(program::icons())
}

pub(crate) fn personal(art: &crate::identity::Art) -> u16 {
    if let crate::identity::Art::Logo(key) = art
        && let Some(logo) = crate::identity::distro(key)
    {
        return Icon::logo(logo);
    }
    personal_icons()
        .position(|candidate| candidate == *art)
        .map_or(Icon::Box.id(), |index| {
            PERSONAL.get().copied().unwrap_or_default() + index as u16
        })
}

pub fn podbag(p: &mut Paint, at: Rect, alpha: f32) {
    p.icon(Icon::Podbag.id(), at, rgb(0x8b65bf).with_alpha(alpha));
    p.icon(Icon::PodbagInk.id(), at, rgb(0xffffff).with_alpha(alpha));
}

pub fn install() {
    let line = |stroke, width| IconDef {
        stroke,
        fill: "",
        width,
        gradient: None,
    };
    let solid = |fill| IconDef {
        stroke: "",
        fill,
        width: 0.,
        gradient: None,
    };
    let mut all = vec![
        line("M12 5.5v13M5.5 12h13", 1.6),
        solid(
            "M4.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0z\
             M10.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0z\
             M16.5 12a1.5 1.5 0 1 0 3 0a1.5 1.5 0 1 0-3 0z",
        ),
        line("M14.5 6.5 9 12l5.5 5.5", 1.6),
        line("M9.5 6.5 15 12l-5.5 5.5", 1.6),
        line(crate::identity::program::FOLDER, 1.6),
        line("M12 4 2.8 20h18.4zM12 10v4.5M12 17v.5", 1.8),
        line("M5 12h14", 1.5),
        line("M5.5 5.5h13v13h-13z", 1.5),
        line("M8.5 8.5v-3h10v10h-3M5.5 8.5h10v10h-10z", 1.5),
        line("M5.5 5.5l13 13M18.5 5.5l-13 13", 1.5),
        line("M4.5 7.5h15M4.5 12h15M4.5 16.5h15", 1.6),
        line("M5.5 12.5l4.2 4.2 8.8-9.4", 1.8),
        line("M5 7.5l5 4.5-5 4.5M12.5 17H19", 1.8),
        line(
            "M8.5 8.5V6.2c0-1 .7-1.7 1.7-1.7h7.6c1 0 1.7.7 1.7 1.7v7.6c0 1-.7 1.7-1.7 1.7h-2.3M6.2 8.5h7.6c1 0 1.7.7 1.7 1.7v7.6c0 1-.7 1.7-1.7 1.7H6.2c-1 0-1.7-.7-1.7-1.7v-7.6c0-1 .7-1.7 1.7-1.7z",
            1.6,
        ),
        line("M6.5 9.5 12 15l5.5-5.5", 1.6),
        line("M4 5.5h16v13H4zM9.5 5.5v13", 1.6),
        line(
            "M10.8 17a6.2 6.2 0 1 0 0-12.4 6.2 6.2 0 0 0 0 12.4zM15.5 15.5 20 20",
            1.6,
        ),
        line(
            "M12 3.500 19.500 7.500v9L12 20.500 4.500 16.500v-9zM4.500 7.500 12 11.500l7.500-4M12 11.500v9",
            1.6,
        ),
        line(crate::identity::program::WINDOW, 1.6),
        line(crate::identity::program::PICTURE, 1.6),
        line(
            "M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM4 12h16M12 4c2.4 2.3 3.4 5 3.4 8s-1 5.700-3.400 8c-2.4-2.300-3.400-5-3.400-8s1-5.700 3.400-8",
            1.6,
        ),
        line(
            "M5 7c0-1.400 3.100-2.500 7-2.500s7 1.100 7 2.500-3.100 2.500-7 2.500S5 8.400 5 7zM5 7v10c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500V7M5 12c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500",
            1.6,
        ),
        line("M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16zM12 7.500V12l3 2", 1.6),
        line(
            "M4 5h16v5.500H4zM4 13.500h16V19H4zM7.500 7.800h.010M7.500 16.200h.010",
            1.6,
        ),
        line(
            "M4.500 8h9M17.500 8h2M4.500 16h2M10.500 16h9M15.500 6v4M8.500 14v4",
            1.6,
        ),
        line("M12 19V6M6.500 11 12 5.500 17.500 11", 1.6),
        line("M8 5.500v13l10.500-6.500z", 1.6),
        line("M8.500 6v12M15.500 6v12", 1.6),
        line("M19 12a7 7 0 1 1-2.200-5.100M19 4v4h-4", 1.6),
        line("M9 6H6v12h12v-3M13 5h6v6M19 5l-8 8", 1.6),
        line(crate::identity::program::DOC, 1.6),
        line(
            "M4 5.5h.1M9 5.5h11M4 12h.1M9 12h11M4 18.5h.1M9 18.5h11",
            1.6,
        ),
        line("M12 3 4 6v6c0 4 3 7 8 9 5-2 8-5 8-9V6zM9 12l2 2 4-4", 1.6),
        line(
            "M16 20v-2a6 6 0 0 0-12 0v2M14 7a4 4 0 1 1-8 0 4 4 0 1 1 8 0M17 4a4 4 0 0 1 0 7M18 14c2 1 3 3 3 6",
            1.6,
        ),
        line("M3 4h18v12H3zM12 16v4M8 20h8", 1.6),
        line(
            "M3 12a9 9 0 1 1 18 0 9 9 0 0 1-18 0M3 12h18M12 3c-5 5-5 13 0 18 5-5 5-13 0-18z",
            1.6,
        ),
        line("M9 3v5M15 3v5M5 8h14M7 8v4a5 5 0 0 0 10 0V8M12 17v4", 1.6),
        line("M12 2v9M6.6 5.8a8.5 8.5 0 1 0 10.8 0", 1.7),
        line(
            "M2 12q10-15 20 0-10 15-20 0zM9 12a3 3 0 1 0 6 0 3 3 0 1 0-6 0",
            1.6,
        ),
        line(
            "M7 13V6a1.5 1.5 0 0 1 3 0v5-7a1.5 1.5 0 0 1 3 0v7-5a1.5 1.5 0 0 1 3 0v6-3a1.5 1.5 0 0 1 3 0v6a6 6 0 0 1-6 6h-1q-4 0-6-4l-3-5q-1-3 2-2z",
            1.6,
        ),
        line("M14 2 3 14h8l-1 8 11-12h-8z", 1.6),
        line(
            "M3 5h6m3 0h9M3 12h11m3 0h4M3 19h4m3 0h11M9 3v4h3V3zM14 10v4h3v-4zM7 17v4h3v-4z",
            1.6,
        ),
        solid("M2 1 21 15H13L9 23Z"),
        line(
            "M2.5 12a5 5 0 1 0 10 0 5 5 0 1 0-10 0M12.5 12h9m-1 0v4m-4-4v3",
            1.7,
        ),
        line("M4.5 5.5h7l8 8-6 6-9-9zM8.4 9.300h.01", 1.5),
        line(
            "M7 7h10v10H7zM10.500 10.500h3v3h-3zM9.500 7V4M14.500 7V4M9.500 20v-3M14.500 20v-3M7 9.500H4M7 14.500H4M20 9.500h-3M20 14.500h-3",
            1.5,
        ),
        line(
            "M12 2.5 3.75 7.25v9.5L12 21.5l8.25-4.75v-9.5ZM15 12a3 3 0 1 1-6 0 3 3 0 1 1 6 0Z",
            1.5,
        ),
        line(
            "M3.500 7.500h17V15h-17zM7.500 10v2.500M12 10v2.500M16.500 10v2.500M6 15v2.500M10 15v2.500M14 15v2.500M18 15v2.500",
            1.5,
        ),
        line(
            "M5 7c0-1.400 3.100-2.500 7-2.500s7 1.100 7 2.500-3.100 2.500-7 2.500S5 8.400 5 7zM5 7v10c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500V7M5 12c0 1.400 3.100 2.500 7 2.500s7-1.100 7-2.500",
            1.5,
        ),
    ];
    let path = |svg: &'static str, index| {
        svg.split(" d=\"")
            .nth(index)
            .and_then(|s| s.split_once('"'))
            .map_or("", |(d, _)| d)
    };
    all.push(solid(path(crate::identity::BAG, 1)));
    all.push(solid(path(crate::identity::PODBAG, 1)));
    all.push(solid(path(crate::identity::PODBAG, 2)));
    all.push(line("M5 19l.8-3.6L15.6 5.6l2.8 2.8L8.6 18.2z", 1.6));
    all.push(line(
        "M5 4h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-7l-5 4v-4H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z",
        1.8,
    ));
    all.push(line(
        "M5 7h14M10 7V4h4v3M7 7l1 13h8l1-13M10 11v5M14 11v5",
        1.8,
    ));
    all.extend(Logo::ALL.map(|logo| solid(logo.outline())));
    crate::app::scene::marks::install(&mut all);
    for mark in MARKS.iter() {
        for layer in &mark.layers {
            all.push(if layer.outline {
                line(layer.path, 1.6)
            } else {
                solid(layer.path)
            });
        }
        if mark.layers.is_empty() {
            for dark in [false, true] {
                all.push(IconDef {
                    gradient: Some(Box::new(move |w, h| mark.rgba(dark, w, h))),
                    ..solid("")
                });
            }
        }
    }
    crate::app::scene::install();
    let _ = IMAGE_BASE.set(all.len() as u16);
    for image in crate::images::all() {
        if let Some(path) = crate::images::logo(image.logo) {
            all.push(solid(path));
        } else {
            all.push(line("M12 4 20 8v8L12 20 4 16V8zM4 8l8 4 8-4M12 12v8", 1.6));
        }
    }
    let _ = PERSONAL.set(all.len() as u16);
    all.extend(personal_icons().map(|art| {
        let path = art.path().unwrap_or_default();
        if matches!(art, crate::identity::Art::Line(_)) {
            line(path, 1.5)
        } else {
            solid(path)
        }
    }));
    icons::register(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_keep_the_text_ink_and_opacity_in_dimmed_rows() {
        use podbag_ui::{Cx, Event, View, testing::Harness};

        struct Row;
        impl View for Row {
            type Message = ();
            fn event(&mut self, _: Event<()>, _: &mut Cx) {}
            fn paint(&mut self, p: &mut Paint) {
                for key in ["codex", "kimi", "lmstudio"] {
                    Mark::named(key).unwrap().paint(
                        p,
                        p.bounds(),
                        p.system_dark(),
                        rgb(0x915124).with_alpha(0.45),
                    );
                }
            }
        }
        let mut row = Harness::new(Row, 16., 16.);
        for dark in [false, true] {
            row.set_dark(dark);
            let icons = &row.scene().layers[0].icons;
            assert_eq!(icons.len(), 5);
            assert!(icons.iter().all(|i| i.color.a <= 0.45));
            assert_eq!(
                icons
                    .iter()
                    .filter(|i| i.color == rgb(0x915124).with_alpha(0.45))
                    .count(),
                3
            );
        }
    }

    #[test]
    fn a_named_model_keeps_its_maker_behind_a_provider_prefix() {
        use crate::ai::Provider;
        for model in ["qwen3-coder", "qwen2.5-coder:7b"] {
            assert_eq!(Icon::model(Provider::Codex, model).key, "qwen", "{model}");
        }
        for (provider, model, maker) in [
            (
                Provider::Codex,
                "openrouter/anthropic/SoNNeT-5",
                Provider::Claude,
            ),
            (Provider::Claude, "openai/gPt-5", Provider::Codex),
            (Provider::OpenCode, "o3-mini", Provider::OpenCode),
            (Provider::Cursor, "groking", Provider::Cursor),
            (Provider::Copilot, "gptish", Provider::Copilot),
            (Provider::Grok, "google/gemini-pro", Provider::Gemini),
        ] {
            assert_eq!(
                Icon::model(provider, model).key,
                Mark::provider(maker).key,
                "{model}"
            );
        }
    }

    #[test]
    fn the_logos_are_in_the_order_of_their_ids() {
        for (place, logo) in Logo::ALL.into_iter().enumerate() {
            assert_eq!(Icon::logo(logo), Icon::Logos.id() + place as u16);
        }
    }
}
