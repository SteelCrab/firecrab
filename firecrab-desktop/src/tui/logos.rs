use ratatui::style::{Color, Style};

use crate::distro::Logo;

use super::pictures::Picture;
use super::screen::{DIM, Screen};

#[derive(Clone, Copy)]
pub(super) enum Colors {
    Plain,
    Indexed,
    True,
}

impl Colors {
    pub fn detect() -> Self {
        if std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            Self::Plain
        } else if cfg!(windows)
            || matches!(
                std::env::var("COLORTERM").as_deref(),
                Ok("truecolor" | "24bit")
            )
        {
            Self::True
        } else {
            Self::Indexed
        }
    }

    /// Each RGB color and its nearest entry in the xterm palette.
    fn color(self, rgb: u32, index: u8) -> Color {
        match self {
            Self::Plain => Color::Reset,
            Self::Indexed => Color::Indexed(index),
            Self::True => Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8),
        }
    }

    pub fn attention(self) -> Style {
        Style::new().fg(self.color(0xb87a14, 136))
    }

    pub fn light() -> Option<bool> {
        static LIGHT: std::sync::LazyLock<Option<bool>> = std::sync::LazyLock::new(|| {
            std::env::var("COLORFGBG")
                .ok()
                .and_then(|s| s.rsplit(';').next()?.parse::<u8>().ok())
                .map(|bg| matches!(bg, 7 | 9..=15))
        });
        *LIGHT
    }

    pub fn agent(self) -> Style {
        Style::new().fg(if Self::light().unwrap_or(false) {
            self.color(0xde2f1c, 160)
        } else {
            self.color(0xff5b48, 203)
        })
    }

    pub fn done(self) -> Style {
        Style::new().fg(self.color(0x23864b, 35))
    }

    pub fn error(self) -> Style {
        Style::new().fg(self.color(0xd64a3f, 167))
    }

    pub fn image(self, key: &str) -> Style {
        let rgb = crate::images::color(key, false);
        let channel = |shift: u32| (((rgb >> shift) & 255) * 5 + 127) / 255;
        let index = 16 + 36 * channel(16) + 6 * channel(8) + channel(0);
        Style::new().fg(self.color(rgb, index as u8))
    }

    pub fn distro(self, logo: Logo) -> Style {
        Style::new().fg(match logo {
            Logo::Ubuntu => self.color(0xe95420, 166),
            Logo::Debian => self.color(0xd7325b, 167),
            Logo::Fedora => self.color(0x4f86d0, 68),
            Logo::Rocky => self.color(0x14a37a, 36),
            Logo::Alpine => self.color(0x2f86b3, 31),
            Logo::Alma => self.color(0x50b9da, 74),
            Logo::Suse => self.color(0x85c757, 113),
            Logo::Arch => self.color(0x54b7ec, 75),
            Logo::Amazon => self.color(0xffad36, 214),
            Logo::Oracle => self.color(0xff8069, 209),
            Logo::Kali => self.color(0x76baef, 110),
            Logo::Linux => Color::Reset,
        })
    }

    fn pixel(self, c: u8) -> Option<Color> {
        match c {
            b'r' => Some(self.color(0xf04030, 203)),
            b'd' => Some(self.color(0xc9281e, 160)),
            b'l' => Some(self.color(0xff9688, 210)),
            b'k' if matches!(self, Self::Plain) => None,
            b'k' => Some(self.color(0x1d1c19, 234)),
            _ => None,
        }
    }
}

impl Screen<'_> {
    pub fn logo(&mut self, logo: Logo, on: bool) {
        if self.picture(3, 3, Picture::Logo(logo, on)) {
            return;
        }
        let art = match logo {
            Logo::Ubuntu => include_str!("../../assets/terminal/ubuntu.txt"),
            Logo::Debian => include_str!("../../assets/terminal/debian.txt"),
            Logo::Fedora => include_str!("../../assets/terminal/fedora.txt"),
            Logo::Rocky => include_str!("../../assets/terminal/rocky.txt"),
            Logo::Alpine => include_str!("../../assets/terminal/alpine.txt"),
            Logo::Alma => include_str!("../../assets/terminal/almalinux.txt"),
            Logo::Suse => include_str!("../../assets/terminal/opensuse.txt"),
            Logo::Arch => include_str!("../../assets/terminal/archlinux.txt"),
            Logo::Amazon => include_str!("../../assets/terminal/amazonlinux.txt"),
            Logo::Oracle => include_str!("../../assets/terminal/oraclelinux.txt"),
            Logo::Kali => include_str!("../../assets/terminal/kalilinux.txt"),
            Logo::Linux => include_str!("../../assets/terminal/linux.txt"),
        };
        let ink = if on { self.colors.distro(logo) } else { DIM };
        for (i, line) in art.lines().enumerate() {
            self.put(3, 3 + i, line, ink);
        }
    }

    pub fn crab(&mut self) {
        if self.picture(3, 5, Picture::Crab) {
            return;
        }
        let rows: Vec<_> = include_str!("../../assets/terminal/crab.txt")
            .lines()
            .collect();
        for (i, pair) in rows.as_chunks::<2>().0.iter().enumerate() {
            for (j, (a, b)) in pair[0].bytes().zip(pair[1].bytes()).enumerate() {
                let (cell, ink) = match (self.colors.pixel(a), self.colors.pixel(b)) {
                    (Some(_), Some(_)) if matches!(self.colors, Colors::Plain) => {
                        ("█", Style::new())
                    }
                    (Some(top), Some(bottom)) => ("▀", Style::new().fg(top).bg(bottom)),
                    (Some(top), None) => ("▀", Style::new().fg(top)),
                    (None, Some(bottom)) => ("▄", Style::new().fg(bottom)),
                    _ => continue,
                };
                self.put(3 + j, 5 + i, cell, ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{buffer::Buffer, layout::Rect};

    #[test]
    fn without_color_the_crab_has_a_solid_body_and_two_eyes() {
        let mut buf = Buffer::empty(Rect::new(0, 0, 80, 24));
        let mut screen = Screen {
            left: 0,
            sample: None,
            buf: &mut buf,
            w: 80,
            h: 24,
            colors: Colors::Plain,
            pictures: None,
            cursor: None,
            hits: Vec::new(),
        };
        screen.crab();
        for (x, symbol) in [
            (13, "█"),
            (14, " "),
            (15, "█"),
            (16, "█"),
            (17, " "),
            (18, "█"),
        ] {
            assert_eq!(buf[(x, 9)].symbol(), symbol);
        }
    }
}
