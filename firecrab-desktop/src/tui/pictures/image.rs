use ratatui::style::Color;

use super::super::logos::Colors;
use crate::ai::Provider;
use crate::distro::Logo;
use crate::marks::Mark;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(in crate::tui) enum Picture {
    Logo(Logo, bool),
    Tab(Logo, bool),
    Crab,
    Podbag,
    Chosen(crate::identity::Art, bool, bool),
    Mark(&'static Mark, bool),
}

impl Picture {
    pub fn provider(provider: Provider, light: Option<bool>, reversed: bool) -> Option<Self> {
        let mark = Mark::provider(provider);
        if light.is_none()
            && !mark.layers.is_empty()
            && mark.layers.iter().all(|l| l.tint.is_none())
        {
            return None;
        }
        Some(Self::Mark(mark, light.unwrap_or(false) == reversed))
    }

    pub fn sandbox(
        icons: &crate::identity::Icons,
        vm: &crate::host::Vm,
        on: bool,
        large: bool,
    ) -> Self {
        let target = crate::identity::Target::sandbox(vm);
        if let Some(art) = icons.chosen(&target.key) {
            return Self::Chosen(art.clone(), on, large);
        }
        let logo = crate::distro::Distro::of(&vm.template).logo;
        if large {
            Self::Logo(logo, on)
        } else {
            Self::Tab(logo, on)
        }
    }

    pub fn cells(&self) -> (u16, u16) {
        match self {
            Self::Logo(..) | Self::Chosen(_, _, true) => (18, 9),
            Self::Tab(..) | Self::Mark(..) | Self::Chosen(..) | Self::Podbag => (2, 1),
            Self::Crab => (24, 10),
        }
    }

    pub fn id(&self) -> u8 {
        match self {
            Self::Logo(logo, on) => 32 + 2 * *logo as u8 + u8::from(*on),
            Self::Tab(logo, on) => 64 + 2 * *logo as u8 + u8::from(*on),
            Self::Crab => 96,
            Self::Podbag => 31,
            Self::Chosen(..) => 0,
            Self::Mark(mark, dark) => 97 + 2 * mark.index + u8::from(*dark),
        }
    }

    fn source(&self) -> &'static [u8] {
        use Logo::*;
        macro_rules! png {
            ($name:literal) => {
                include_bytes!(concat!("../../../assets/terminal/", $name, ".png"))
            };
        }
        match self {
            Self::Crab => png!("crab"),
            Self::Podbag => png!("podbag"),
            Self::Mark(..) | Self::Chosen(..) => unreachable!(),
            Self::Logo(Alpine, _) => png!("alpine"),
            Self::Logo(Debian, _) => png!("debian"),
            Self::Logo(Fedora, _) => png!("fedora"),
            Self::Logo(Rocky, _) => png!("rocky"),
            Self::Logo(Ubuntu, _) => png!("ubuntu"),
            Self::Logo(Alma, _) => png!("almalinux"),
            Self::Logo(Suse, _) => png!("opensuse"),
            Self::Logo(Arch, _) => png!("archlinux"),
            Self::Logo(Amazon, _) => png!("amazonlinux"),
            Self::Logo(Oracle, _) => png!("oraclelinux"),
            Self::Logo(Kali, _) => png!("kalilinux"),
            Self::Logo(Linux, _) => png!("linux"),
            Self::Tab(Alpine, _) => png!("alpine-tab"),
            Self::Tab(Debian, _) => png!("debian-tab"),
            Self::Tab(Fedora, _) => png!("fedora-tab"),
            Self::Tab(Rocky, _) => png!("rocky-tab"),
            Self::Tab(Ubuntu, _) => png!("ubuntu-tab"),
            Self::Tab(Alma, _) => png!("almalinux-tab"),
            Self::Tab(Suse, _) => png!("opensuse-tab"),
            Self::Tab(Arch, _) => png!("archlinux-tab"),
            Self::Tab(Amazon, _) => png!("amazonlinux-tab"),
            Self::Tab(Oracle, _) => png!("oraclelinux-tab"),
            Self::Tab(Kali, _) => png!("kalilinux-tab"),
            Self::Tab(Linux, _) => png!("linux-tab"),
        }
    }

    fn ink(&self) -> [u8; 3] {
        if let Self::Logo(logo, true) | Self::Tab(logo, true) = self
            && let Some(Color::Rgb(r, g, b)) = Colors::True.distro(*logo).fg
        {
            return [r, g, b];
        }
        [0x8a, 0x87, 0x7c]
    }

    fn pixels(&self) -> Option<resvg::tiny_skia::Pixmap> {
        match self {
            Self::Mark(mark, dark) => mark.draw(*dark, 40, 40),
            Self::Podbag => resvg::tiny_skia::Pixmap::decode_png(self.source()).ok(),
            Self::Chosen(art, on, large) => {
                let mut image = art.draw(
                    !Colors::light().unwrap_or(false),
                    if *large { 180 } else { 40 },
                )?;
                if !on {
                    for byte in image.data_mut() {
                        *byte = (f32::from(*byte) * 0.45).round() as u8;
                    }
                }
                Some(image)
            }
            _ => None,
        }
    }

    pub fn png(&self) -> Vec<u8> {
        if matches!(self, Self::Chosen(..) | Self::Mark(..)) {
            return self
                .pixels()
                .and_then(|image| image.encode_png().ok())
                .unwrap_or_default();
        }
        if *self == Self::Podbag {
            return self.source().to_vec();
        }
        let mut data = self.source().to_vec();
        if *self != Self::Crab {
            // IHDR comes first, then the palette. Each level of opacity has the same ink.
            let end = 41 + number(&data[33..]);
            for entry in data[44..end].as_chunks_mut::<3>().0 {
                entry.copy_from_slice(&self.ink());
            }
            let crc = crc32(&data[37..end]);
            data[end..end + 4].copy_from_slice(&crc.to_be_bytes());
        }
        data
    }

    pub fn raster(&self) -> (usize, usize, Vec<[u8; 3]>, Vec<u8>) {
        if matches!(self, Self::Mark(..) | Self::Podbag | Self::Chosen(..)) {
            let Some(image) = self.pixels() else {
                return (1, 1, vec![], vec![0]);
            };
            let mut palette = Vec::new();
            let mut pixels = vec![0; image.pixels().len()];
            for (ink, pixel) in pixels.iter_mut().zip(image.pixels()) {
                if pixel.alpha() >= 80 {
                    let c = pixel.demultiply();
                    *ink = swatch(&mut palette, [c.red(), c.green(), c.blue()]);
                }
            }
            return (
                image.width() as usize,
                image.height() as usize,
                palette,
                pixels,
            );
        }
        let data = self.source();
        let palette = if *self == Self::Crab {
            data[44..41 + number(&data[33..])]
                .as_chunks::<24>()
                .0
                .iter()
                .map(|rgb| [rgb[0], rgb[1], rgb[2]])
                .collect()
        } else {
            vec![self.ink()]
        };
        // The private fcRA chunk holds (run length, ink) pairs, with 0 for transparent.
        // Sixel can read this mask without an image decoder.
        let mut rest = &data[33..];
        while &rest[4..8] != b"fcRA" {
            rest = &rest[number(rest) + 12..];
        }
        let pixels = rest[8..8 + number(rest)]
            .as_chunks::<2>()
            .0
            .iter()
            .flat_map(|pair| std::iter::repeat_n(pair[1], pair[0] as usize))
            .collect();
        (number(&data[16..]), number(&data[20..]), palette, pixels)
    }
}

// Sixel draws a pass per colour. Keep gradients within a small palette.
fn swatch(palette: &mut Vec<[u8; 3]>, rgb: [u8; 3]) -> u8 {
    let mut closest = (0, u32::MAX);
    for (i, entry) in palette.iter().enumerate() {
        let distance = entry
            .iter()
            .zip(rgb)
            .map(|(a, b)| u32::from(a.abs_diff(b)).pow(2))
            .sum();
        if distance < closest.1 {
            closest = (i, distance);
        }
    }
    if closest.1 <= 100 || palette.len() == 32 {
        return closest.0 as u8 + 1;
    }
    palette.push(rgb);
    palette.len() as u8
}

fn number(bytes: &[u8]) -> usize {
    u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ if crc & 1 == 0 { 0 } else { 0xedb88320 };
        }
    }
    !crc
}
