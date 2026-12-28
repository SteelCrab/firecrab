//! Program marks live outside the user icon picker.
use super::Art;
use crate::guest::apps;

pub(crate) static SHELF: std::sync::LazyLock<Vec<apps::Choice>> =
    std::sync::LazyLock::new(|| apps::shelf().unwrap_or_default());

/// Only installed apps get a fallback from an exact package match. Search
/// results carry their catalog key separately.
pub(crate) fn fallback(app: &apps::App) -> &'static str {
    if let Some(package) = &app.package
        && let Some(item) = SHELF
            .iter()
            .find(|item| item.packages.values().any(|p| p == package))
    {
        &item.logo
    } else if app.id.contains("Editor") || app.id.contains("writer") {
        "doc"
    } else if app.categories.iter().any(|name| name == "Graphics") {
        "pic"
    } else if app.is_terminal() {
        "terminal"
    } else {
        "window"
    }
}

pub(crate) const WINDOW: &str = "M4 5.500h16v13H4zM4 9h16";
pub(crate) const DOC: &str = "M6.500 4h7l4 4v12h-11zM13.500 4v4h4M9 12.500h6M9 16h6";
pub(crate) const PICTURE: &str =
    "M4.500 5h15v14h-15zM4.500 15.500l4.500-4.500 4 4 2.500-2.500 4 4M15 9h.010";
pub(crate) const FOLDER: &str = "M3.5 7.2c0-1 .7-1.7 1.7-1.7h4l2 2.3h7.6c1 0 1.7.7 1.7 1.7v7.3c0 1-.7 1.7-1.7 1.7H5.2c-1 0-1.7-.7-1.7-1.7z";

pub(super) const LINES: [(&str, &str); 7] = [
    ("window", WINDOW),
    ("doc", DOC),
    ("pic", PICTURE),
    ("folder", FOLDER),
    (
        "calc",
        "M5 3h14v18H5zM8 6h8v3H8zM9 13h.1m3 0h.1m3 0h.1M9 17h.1m3 0h.1m3 0h.1",
    ),
    (
        "pdf",
        "M4 3.5h12l4 4V20H4zM16 3.5V8h4M7 11h10M7 14h10M7 17h6",
    ),
    ("meld", "M3.5 5h7v14h-7zM13.5 5h7v14h-7zM6.5 9h4M13.5 15h4"),
];

const BRANDS: [(&str, u32, &str); 4] = [
    (
        "gimp",
        0x8c8073,
        include_str!("../../assets/logos/gimp.svg"),
    ),
    (
        "inkscape",
        0x000000,
        include_str!("../../assets/logos/inkscape.svg"),
    ),
    (
        "libreofficecalc",
        0x007c3c,
        include_str!("../../assets/logos/libreofficecalc.svg"),
    ),
    (
        "libreofficewriter",
        0x083fa6,
        include_str!("../../assets/logos/libreofficewriter.svg"),
    ),
];

pub(super) fn brand(key: &str) -> Option<(u32, &'static str)> {
    let (_, color, svg) = BRANDS.iter().find(|(name, ..)| *name == key)?;
    let path = svg.split_once(" d=\"")?.1.split_once('"')?.0;
    Some((*color, path))
}

pub(crate) fn icons() -> impl Iterator<Item = Art> {
    LINES
        .iter()
        .map(|(key, _)| Art::Line(key))
        .chain(BRANDS.iter().map(|(key, ..)| Art::Logo(key)))
}

pub(crate) fn art(logo: &str) -> Art {
    match logo {
        "globe" => Art::Line("globe"),
        "terminal" => Art::Line("prompt"),
        "box" => Art::Line("box"),
        _ => icons()
            .find(|item| matches!(item, Art::Line(key) | Art::Logo(key) if *key == logo))
            .unwrap_or(Art::Line("window")),
    }
}

pub(crate) fn choice(shelf: &[apps::Choice], key: &str) -> Option<Art> {
    shelf
        .iter()
        .find(|item| item.key == key)
        .map(|item| art(&item.logo))
}

pub(crate) fn installed(icon: &apps::Icon) -> Art {
    Art::Png(std::sync::Arc::new(super::Picture {
        hash: icon.hash.clone(),
        bytes: icon.bytes.clone(),
    }))
}

#[test]
fn each_choice_has_its_own_mark_on_light_and_dark() {
    let mut used = std::collections::HashSet::new();
    for choice in apps::shelf().unwrap() {
        let mark = art(&choice.logo);
        assert_ne!(mark, Art::Line("window"), "{}", choice.key);
        assert!(used.insert(mark.clone()), "{}", choice.key);
        for ground in [0xffffff, 0x1d1c19] {
            let ink = crate::images::luminance(mark.color(ground)) + 0.05;
            let base = crate::images::luminance(ground) + 0.05;
            assert!(ink.max(base) / ink.min(base) >= 3., "{mark:?}");
        }
        for dark in [false, true] {
            let image = mark.draw(dark, 28).unwrap();
            assert!(image.pixels().iter().any(|p| p.alpha() > 0));
        }
    }
}
