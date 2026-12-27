use podbag_ui::{Color, rgb, rgba};

pub(super) fn ink(name: &str, dark: bool, ai: bool) -> Color {
    let (light, night) = match name {
        "sunken" if ai => (rgb(0xf5f4f0), rgb(0x24231f)),
        "soft" if ai => (rgb(0xe6e4dc), rgb(0x3a382f)),
        "edge" if ai => (rgb(0xd3d1c8), rgb(0x45433b)),
        "page" => (rgb(0xffffff), rgb(0x1d1c19)),
        "sunken" => (rgb(0xf5f4f0), rgb(0x262521)),
        "soft" => (rgb(0xe9e7e0), rgb(0x3a382f)),
        "edge" => (rgb(0xd3d1c8), rgb(0x4a483f)),
        "line" => (rgb(0xebeae5), rgb(0x312f29)),
        "wire" => (rgb(0xc3c0b5), rgb(0x5d5a50)),
        "ink" | "openai" | "grok" => (rgb(0x26251e), rgb(0xf1efe8)),
        "ink2" => (rgb(0x5a5852), rgb(0xbdbaaf)),
        "muted" => (rgb(0x6f6c62), rgb(0x98958a)),
        "faint" => (rgb(0xb7b4a9), rgb(0x615f56)),
        "amber" => (rgb(0x935600), rgb(0xe6ab55)),
        "amberbg" => (rgba(0x935600, 24. / 255.), rgba(0xe6ab55, 38. / 255.)),
        "on" => (rgb(0x2f9e5b), rgb(0x4cc27c)),
        "ontint" => (rgba(0x2f9e5b, 38. / 255.), rgba(0x4cc27c, 46. / 255.)),
        "night" => (rgba(0x26251e, 18. / 255.), rgba(0xffffff, 16. / 255.)),
        "hold" => (rgb(0xde2f1c), rgb(0xff5b48)),
        "ubuntu" => (rgb(0xe95420), rgb(0xf0683a)),
        "debian" => (rgb(0xb8123e), rgb(0xec5a7c)),
        "fedora" => (rgb(0x3c6eb4), rgb(0x74a5e4)),
        "alpine" => (rgb(0x0d597f), rgb(0x58a6d0)),
        "nginx" => (rgb(0x009639), rgb(0x35b866)),
        "postgres" => (rgb(0x4169e1), rgb(0x7f9bf0)),
        "claude" => (rgb(0xc9603f), rgb(0xe08463)),
        "gemini" => (rgb(0x2f74e0), rgb(0x7aa9ff)),
        "slack" => (rgb(0xb8175a), rgb(0xf0598f)),
        "term" => (rgb(0x24231d), rgb(0x11100d)),
        "white" => return rgb(0xffffff),
        "close" => return rgb(0xff5f57),
        "minimize" => return rgb(0xfebc2e),
        "expand" => return rgb(0x28c840),
        "terminalTitle" => return rgb(0xf1efe8),
        "terminalInfo" => return rgb(0xa7a498),
        "terminalButton" => return rgb(0x24231d),
        "terminalText" => return rgb(0xd9d6cb),
        _ => return Color::TRANSPARENT,
    };
    if dark { night } else { light }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_tile_uses_the_same_paper_as_the_window() {
        for dark in [false, true] {
            assert_eq!(
                super::ink("page", dark, false),
                crate::look::window(dark).page
            );
        }
    }
}
