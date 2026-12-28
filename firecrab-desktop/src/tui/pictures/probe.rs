//! Query once in raw mode, before crossterm takes ownership of input.

use std::io::{self, Write};
use std::time::{Duration, Instant};

use ratatui::layout::Rect;

use super::super::logos::Colors;
use super::{Choice, Protocol, Tui};

mod input;
mod late;

use input::read_byte;
pub(in crate::tui) use late::Replies;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Terminal {
    Kitty,
    Iterm,
    Windows,
    Foot,
}

fn candidate(get: impl Fn(&str) -> String) -> Option<Terminal> {
    let term = get("TERM");
    let program = get("TERM_PROGRAM");
    if [
        "TMUX",
        "STY",
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
        "KONSOLE_VERSION",
        "VTE_VERSION",
        "GNOME_TERMINAL_SCREEN",
        "VSCODE_INJECTION",
    ]
    .iter()
    .any(|name| !get(name).is_empty())
        || term.starts_with("screen")
        || term.starts_with("tmux")
        || matches!(term.as_str(), "dumb" | "linux")
        || matches!(
            program.as_str(),
            "Apple_Terminal" | "tmux" | "vscode" | "Zellij" | "Konsole"
        )
    {
        return None;
    }
    match (program.as_str(), term.as_str()) {
        ("iTerm.app" | "WezTerm", _) => Some(Terminal::Iterm),
        ("ghostty" | "kitty", _) | (_, "xterm-kitty" | "xterm-ghostty") => Some(Terminal::Kitty),
        (_, "foot" | "foot-extra") => Some(Terminal::Foot),
        ("", _) if get("LC_TERMINAL") == "iTerm2" => Some(Terminal::Iterm),
        ("" | "Windows_Terminal", _) if !get("WT_SESSION").is_empty() => Some(Terminal::Windows),
        _ => None,
    }
}

impl Terminal {
    fn query(self) -> &'static [u8] {
        match self {
            Self::Kitty => b"\x1b]11;?\x1b\\\x1b_Gi=31,s=1,v=1,a=q,t=d,f=24;AAAA\x1b\\\x1b[c",
            Self::Foot => b"\x1b]11;?\x1b\\\x1b[16t\x1b[c",
            Self::Windows | Self::Iterm => b"\x1b]11;?\x1b\\\x1b[c",
        }
    }

    fn answered(self, answers: &Answers) -> bool {
        match self {
            Self::Iterm | Self::Windows => answers.da,
            Self::Kitty => answers.da && answers.kitty.is_some(),
            Self::Foot => answers.da && answers.cell.is_some(),
        }
    }

    fn protocol(self, answers: &Answers) -> Option<Protocol> {
        match self {
            Self::Iterm => Some(Protocol::Iterm),
            Self::Kitty if answers.da && answers.kitty == Some(true) => Some(Protocol::Kitty),
            Self::Windows if answers.sixel => Some(Protocol::Sixel(10, 20)),
            Self::Foot if answers.sixel => answers.cell.map(|(w, h)| Protocol::Sixel(w, h)),
            _ => None,
        }
    }
}

impl Tui {
    pub(in crate::tui) fn detect_pictures(
        &mut self,
        choice: Option<Choice>,
        area: Rect,
    ) -> io::Result<Replies> {
        self.pictures.choice = choice.unwrap_or(self.pictures.choice);
        self.pictures.area = area;
        let mut replies = Replies::default();
        if !matches!(self.colors, Colors::Plain)
            && let Some(terminal) = candidate(|name| std::env::var(name).unwrap_or_default())
            && (terminal == Terminal::Iterm || (area.width >= 64 && area.height >= 20))
        {
            let mut answers = Answers::default();
            {
                let mut output = io::stdout();
                output.write_all(terminal.query())?;
                output.flush()?;
                let deadline = Instant::now() + Duration::from_secs(1);
                while !answers.da && Instant::now() < deadline {
                    let Some(byte) = read_byte(deadline)? else {
                        break;
                    };
                    answers.push(byte);
                }
            }
            self.pictures.light = answers.light.or_else(Colors::light);
            self.pictures.protocol = terminal.protocol(&answers);
            if !terminal.answered(&answers) {
                replies = Replies::waiting(terminal, answers);
            }
        }
        if self.pictures.choice == Choice::Graphics && !self.pictures.available() {
            self.no_pictures();
        }
        Ok(replies)
    }
}

#[derive(Default)]
struct Answers {
    light: Option<bool>,
    bytes: Vec<u8>,
    kitty: Option<bool>,
    da: bool,
    sixel: bool,
    cell: Option<(u16, u16)>,
}

impl Answers {
    // Keep the unfinished prefix across the deadline, even in the middle of an APC.
    fn push(&mut self, byte: u8) -> bool {
        let osc = self.bytes.starts_with(b"\x1b]");
        if osc || self.bytes.starts_with(b"\x1b_") {
            let st = self.bytes.ends_with(b"\x1b") && byte == b'\\';
            if st || (osc && byte == 7) {
                if let Some(colour) = self.bytes.strip_prefix(b"\x1b]11;rgb:") {
                    let colour = colour.strip_suffix(b"\x1b").unwrap_or(colour);
                    self.light = std::str::from_utf8(colour).ok().and_then(background);
                } else if self.bytes.starts_with(b"\x1b_Gi=31;") {
                    self.kitty = Some(self.bytes == b"\x1b_Gi=31;OK\x1b");
                }
                self.bytes.clear();
            } else if self.bytes.len() < 256 {
                self.bytes.push(byte);
            } else {
                self.bytes[255] = byte;
            }
            return true;
        }
        if byte == 27 {
            self.bytes.clear();
            self.bytes.push(byte);
            return true;
        }
        match self.bytes.as_slice() {
            [] => return false,
            b"\x1b" if !matches!(byte, b'_' | b'[' | b']') => {
                self.bytes.clear();
                return false;
            }
            b"\x1b[" if !matches!(byte, b'?' | b'6') => {
                self.bytes.clear();
                return false;
            }
            _ => {}
        }
        if self.bytes.len() >= 3 && (0x40..=0x7e).contains(&byte) {
            let text = std::str::from_utf8(&self.bytes[2..]).unwrap_or_default();
            if byte == b'c'
                && let Some(attrs) = text.strip_prefix('?')
            {
                self.da = true;
                self.sixel = attrs.split(';').skip(1).any(|n| n == "4");
            } else if byte == b't'
                && let Some(cell) = text.strip_prefix("6;")
            {
                self.cell = cell_size(cell);
            }
            self.bytes.clear();
        } else if self.bytes.len() < 256 {
            self.bytes.push(byte);
        }
        true
    }
}

fn background(text: &str) -> Option<bool> {
    let component = |part: &str| {
        if !(1..=4).contains(&part.len()) || !part.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        Some(u32::from_str_radix(part, 16).ok()? * 255 / ((1 << (4 * part.len())) - 1))
    };
    let mut parts = text.split('/');
    let r = component(parts.next()?)?;
    let g = component(parts.next()?)?;
    let b = component(parts.next()?)?;
    parts
        .next()
        .is_none()
        .then_some(299 * r + 587 * g + 114 * b >= 128000)
}

fn cell_size(text: &str) -> Option<(u16, u16)> {
    let (height, width) = text.split_once(';')?;
    let (w, h) = (width.parse().ok()?, height.parse().ok()?);
    ((1..=128).contains(&w) && (6..=256).contains(&h)).then_some((w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc_eleven_reports_the_background_before_the_last_device_attributes() {
        for (colour, light) in [
            ("\x1b]11;rgb:ffff/eeee/ffff\x07", Some(true)),
            ("\x1b]11;rgb:1/00/1a2\x1b\\", Some(false)),
            ("\x1b]11;rgb:1/2/12345\x07", None),
            ("\x1b]10;rgb:ff/ff/ff\x07", None),
        ] {
            let mut answers = Answers::default();
            for byte in colour.bytes().chain(b"\x1b[?62;4c".iter().copied()) {
                assert!(answers.push(byte));
            }
            assert!(answers.da && answers.sixel);
            assert_eq!(answers.light, light);
        }
        for term in [
            Terminal::Kitty,
            Terminal::Iterm,
            Terminal::Foot,
            Terminal::Windows,
        ] {
            let query = term.query();
            assert!(query.starts_with(b"\x1b]11;?\x1b\\") && query.ends_with(b"\x1b[c"));
        }
    }

    #[test]
    fn multiplexers_and_unsupported_terminals_do_not_get_probes() {
        for (name, value) in [
            ("TMUX", "1"),
            ("STY", "session"),
            ("ZELLIJ", "0"),
            ("VTE_VERSION", "1"),
            ("KONSOLE_VERSION", "1"),
            ("TERM_PROGRAM", "vscode"),
            ("TERM_PROGRAM", "Apple_Terminal"),
            ("TERM", "screen-256color"),
            ("TERM", "tmux-256color"),
            ("TERM", "linux"),
        ] {
            let found = candidate(|var| match var {
                k if k == name => value.into(),
                "TERM" => "xterm-kitty".into(),
                "LC_TERMINAL" => "iTerm2".into(),
                _ => String::new(),
            });
            assert_eq!(found, None, "{name}={value}");
        }
        assert_eq!(candidate(|_| String::new()), None);
    }

    #[test]
    fn kitty_needs_ok_before_device_attributes_and_foot_needs_a_cell_size() {
        let read = |terminal: Terminal, bytes: &[u8]| {
            let mut answers = Answers::default();
            for &byte in bytes {
                answers.push(byte);
                if answers.da {
                    break;
                }
            }
            terminal.protocol(&answers)
        };
        assert_eq!(read(Terminal::Kitty, b"\x1b_Gi=31;OK\x1b\\"), None);
        assert_eq!(
            read(Terminal::Kitty, b"\x1b[?62;4c\x1b_Gi=31;OK\x1b\\"),
            None
        );
        assert_eq!(
            read(Terminal::Kitty, b"\x1b_Gi=31;OK\x1b\\\x1b[?62;4c"),
            Some(Protocol::Kitty)
        );
        assert_eq!(read(Terminal::Windows, b"\x1b[?64;14c"), None);
        assert_eq!(
            read(Terminal::Windows, b"\x1b[?64;4c"),
            Some(Protocol::Sixel(10, 20))
        );
        for size in ["0;0", "2;9", "900;400", "-1;10"] {
            assert_eq!(
                read(
                    Terminal::Foot,
                    format!("\x1b[6;{size}t\x1b[?64;4c").as_bytes()
                ),
                None
            );
        }
        assert_eq!(read(Terminal::Foot, b"\x1b[?64;4c"), None);
        assert_eq!(
            read(Terminal::Foot, b"\x1b[6;17;8t\x1b[?64;4c"),
            Some(Protocol::Sixel(8, 17))
        );
    }
}
