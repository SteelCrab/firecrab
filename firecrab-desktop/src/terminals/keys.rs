//! A key as the program in the terminal reads it: xterm bytes.

/// A key without the window's types, so the window and the browser both can name it.
#[derive(Clone, PartialEq, Eq)]
pub enum Name {
    /// A key that types, as its Latin letter while Ctrl, Alt or Cmd is held.
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}

#[derive(Clone, PartialEq, Eq)]
pub struct Press {
    pub name: Name,
    /// What the keyboard layout types with this key, such as `å` for Option+A on a Mac.
    pub text: Option<String>,
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// Cmd on a Mac, the Windows key elsewhere.
    pub command: bool,
    /// The keyboard is a Mac's: Option types and Cmd moves along the line.
    pub mac: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) enum Typed {
    Bytes(Vec<u8>),
    /// Pages of history, up when negative.
    Scroll(i32),
    /// The app's own shortcut.
    Nothing,
}

// Even one key can be part of a password. Never print the key, its text or its bytes.
impl std::fmt::Debug for Name {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Name(..)")
    }
}

impl std::fmt::Debug for Press {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Press { .. }")
    }
}

impl std::fmt::Debug for Typed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Typed(..)")
    }
}

impl Press {
    pub fn new(name: Name) -> Self {
        Self {
            name,
            text: None,
            shift: false,
            ctrl: false,
            alt: false,
            command: false,
            mac: false,
        }
    }

    /// The shortcuts the app keeps while a terminal has the focus.
    pub fn for_app(&self) -> bool {
        if self.mac {
            return self.command
                && !matches!(self.name, Name::Left | Name::Right | Name::Backspace);
        }
        self.ctrl
            && self.shift
            && !self.alt
            && matches!(
                self.name,
                Name::Char('c' | 'v' | 't' | 'w' | 'C' | 'V' | 'T' | 'W')
            )
    }

    /// The key that moves the keyboard out of the terminal, as in the browser page.
    /// Ctrl+Shift+Esc is the Task Manager on Windows: there and on Linux it is Shift+F6.
    pub fn leaves(&self) -> bool {
        let (name, ctrl) = if self.mac {
            (Name::Escape, true)
        } else {
            (Name::F(6), false)
        };
        self.name == name && self.shift && self.ctrl == ctrl && !self.alt && !self.command
    }

    /// xterm's modifier parameter: 1 + Shift + 2 Alt + 4 Ctrl.
    fn modifier(&self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

const ESC: u8 = 0x1b;

pub(super) fn typed(press: &Press, app_cursor: bool) -> Typed {
    use Name::*;
    if press.for_app() || press.leaves() {
        return Typed::Nothing;
    }
    let bytes = |b: &[u8]| Typed::Bytes(b.to_vec());
    let plain = !press.shift && !press.alt && !press.ctrl;
    match press.name {
        Left | Right if press.mac && press.command => {
            return bytes(if press.name == Left { b"\x01" } else { b"\x05" });
        }
        Backspace if press.mac && press.command => return bytes(b"\x15"),
        _ if press.command => return Typed::Nothing,
        Left | Right if press.alt && !press.shift && !press.ctrl => {
            return bytes(if press.name == Left {
                b"\x1bb"
            } else {
                b"\x1bf"
            });
        }
        PageUp | PageDown if press.shift && !press.alt && !press.ctrl => {
            return Typed::Scroll(if press.name == PageUp { -1 } else { 1 });
        }
        _ => (),
    }
    let cursor = |end: u8| {
        if !plain {
            return Typed::Bytes(format!("\x1b[1;{}{}", press.modifier(), end as char).into());
        }
        Typed::Bytes(vec![ESC, if app_cursor { b'O' } else { b'[' }, end])
    };
    let tilde = |n: u8| {
        if plain {
            return Typed::Bytes(format!("\x1b[{n}~").into());
        }
        Typed::Bytes(format!("\x1b[{n};{}~", press.modifier()).into())
    };
    match press.name {
        Enter if press.shift || press.alt => bytes(b"\x1b\r"),
        Enter => bytes(b"\r"),
        Tab if press.shift => bytes(b"\x1b[Z"),
        Tab => bytes(b"\t"),
        Backspace if press.ctrl => bytes(b"\x17"),
        Backspace if press.alt => bytes(b"\x1b\x7f"),
        Backspace => bytes(b"\x7f"),
        Escape => bytes(b"\x1b"),
        Up => cursor(b'A'),
        Down => cursor(b'B'),
        Right => cursor(b'C'),
        Left => cursor(b'D'),
        Home => cursor(b'H'),
        End => cursor(b'F'),
        Insert => tilde(2),
        Delete => tilde(3),
        PageUp => tilde(5),
        PageDown => tilde(6),
        F(n @ 1..=4) => {
            let end = b"PQRS"[usize::from(n - 1)];
            if plain {
                bytes(&[ESC, b'O', end])
            } else {
                Typed::Bytes(format!("\x1b[1;{}{}", press.modifier(), end as char).into())
            }
        }
        F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][usize::from(n - 5)]),
        F(_) => Typed::Nothing,
        Char(c) => character(press, c),
    }
}

fn character(press: &Press, c: char) -> Typed {
    let text = press
        .text
        .clone()
        .filter(|t| !t.is_empty() && !t.chars().any(char::is_control))
        .unwrap_or_else(|| c.to_string());
    if press.ctrl {
        let Some(code) = control(c) else {
            return Typed::Nothing;
        };
        let mut out = Vec::with_capacity(2);
        if press.alt {
            out.push(ESC);
        }
        out.push(code);
        return Typed::Bytes(out);
    }
    // Option types its own character on a Mac, Alt is Meta elsewhere.
    if press.alt && !press.mac {
        let mut out = vec![ESC];
        out.extend(text.as_bytes());
        return Typed::Bytes(out);
    }
    Typed::Bytes(text.into_bytes())
}

/// Ctrl with a key: the C0 code that xterm sends.
fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 & 0x1f,
        '@' | ' ' | '2' | '`' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' | '~' => 0x1e,
        '_' | '-' | '7' | '/' => 0x1f,
        '8' | '?' => 0x7f,
        _ => return None,
    })
}

/// Where xterm sends a mouse event: a button, a release, a drag or the wheel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Report {
    pub button: Button,
    pub down: bool,
    pub motion: bool,
    pub row: u16,
    pub col: u16,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

/// SGR (1006) when the program asked for it, else the old form, which ends at column 223.
pub(super) fn mouse(report: &Report, sgr: bool) -> Option<Vec<u8>> {
    let mut code: u16 = match report.button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    code += 4 * u16::from(report.shift) + 8 * u16::from(report.alt) + 16 * u16::from(report.ctrl);
    if report.motion {
        code += 32;
    }
    // A move with no button down names button 3 in both forms.
    if report.motion && !report.down {
        code = (code & !3) | 3;
    }
    let (col, row) = (report.col + 1, report.row + 1);
    if sgr {
        let end = if report.down || report.motion {
            'M'
        } else {
            'm'
        };
        return Some(format!("\x1b[<{code};{col};{row}{end}").into());
    }
    if !report.down {
        code = (code & !3) | 3;
    }
    let byte = |n: u16| u8::try_from(n + 32).ok().filter(|b| *b < 0xff);
    Some(vec![ESC, b'[', b'M', byte(code)?, byte(col)?, byte(row)?])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_and_its_bytes_keep_typed_text_out_of_diagnostics() {
        let mut press = Press::new(Name::Char('ㅎ'));
        press.text = Some("typed-here".into());
        let bytes = typed(&press, false);
        let shown = format!("{:?} {press:?} {bytes:?}", press.name);
        assert!(!shown.contains('ㅎ'));
        assert!(!shown.contains("typed-here"));
        assert!(!shown.contains("116, 121, 112"));
    }

    fn with(name: Name, mods: &str) -> Press {
        Press {
            shift: mods.contains('S'),
            ctrl: mods.contains('C'),
            alt: mods.contains('A'),
            command: mods.contains('M'),
            mac: mods.contains('m'),
            ..Press::new(name)
        }
    }

    #[test]
    fn the_key_that_leaves_is_the_browsers_and_never_reaches_the_program() {
        assert!(with(Name::Escape, "SCm").leaves());
        assert!(with(Name::F(6), "S").leaves());
        // Windows keeps Ctrl+Shift+Esc for its Task Manager.
        assert!(!with(Name::Escape, "SC").leaves());
        assert!(!with(Name::F(6), "Sm").leaves());
        assert!(!with(Name::Escape, "Cm").leaves());
        assert!(!with(Name::F(6), "SC").leaves());
        assert_eq!(typed(&with(Name::F(6), "S"), false), Typed::Nothing);
        assert_eq!(typed(&with(Name::Escape, "SCm"), false), Typed::Nothing);
    }

    #[test]
    fn every_key_of_the_table_sends_its_xterm_bytes() {
        use Name::*;
        let table: &[(Name, &str, bool, &[u8])] = &[
            (Enter, "", false, b"\r"),
            (Enter, "S", false, b"\x1b\r"),
            (Enter, "A", false, b"\x1b\r"),
            (Enter, "Am", false, b"\x1b\r"),
            (Tab, "", false, b"\t"),
            (Tab, "S", false, b"\x1b[Z"),
            (Escape, "", false, b"\x1b"),
            (Backspace, "", false, b"\x7f"),
            (Backspace, "A", false, b"\x1b\x7f"),
            (Backspace, "Am", false, b"\x1b\x7f"),
            (Backspace, "C", false, b"\x17"),
            (Backspace, "Mm", false, b"\x15"),
            (Left, "Am", false, b"\x1bb"),
            (Right, "Am", false, b"\x1bf"),
            (Left, "A", false, b"\x1bb"),
            (Left, "Mm", false, b"\x01"),
            (Right, "Mm", false, b"\x05"),
            (Up, "", false, b"\x1b[A"),
            (Up, "", true, b"\x1bOA"),
            (Down, "", true, b"\x1bOB"),
            (Right, "C", true, b"\x1b[1;5C"),
            (Left, "S", false, b"\x1b[1;2D"),
            (Up, "SC", false, b"\x1b[1;6A"),
            (Home, "", false, b"\x1b[H"),
            (Home, "", true, b"\x1bOH"),
            (End, "", false, b"\x1b[F"),
            (End, "C", false, b"\x1b[1;5F"),
            (Insert, "", false, b"\x1b[2~"),
            (Delete, "", false, b"\x1b[3~"),
            (Delete, "C", false, b"\x1b[3;5~"),
            (PageUp, "", false, b"\x1b[5~"),
            (PageDown, "C", false, b"\x1b[6;5~"),
            (F(1), "", false, b"\x1bOP"),
            (F(4), "S", false, b"\x1b[1;2S"),
            (F(5), "", false, b"\x1b[15~"),
            (F(12), "", false, b"\x1b[24~"),
            (F(10), "A", false, b"\x1b[21;3~"),
            (Char('a'), "", false, b"a"),
            (Char('c'), "C", false, b"\x03"),
            (Char('c'), "Cm", false, b"\x03"),
            (Char('k'), "C", false, b"\x0b"),
            (Char('q'), "C", false, b"\x11"),
            (Char('d'), "SC", false, b"\x04"),
            (Char(' '), "C", false, b"\x00"),
            (Char('['), "C", false, b"\x1b"),
            (Char('/'), "C", false, b"\x1f"),
            (Char('x'), "CA", false, b"\x1b\x18"),
            (Char('b'), "A", false, b"\x1bb"),
            (Char('.'), "A", false, b"\x1b."),
        ];
        for (name, mods, app, bytes) in table {
            let press = with(name.clone(), mods);
            assert_eq!(
                typed(&press, *app),
                Typed::Bytes(bytes.to_vec()),
                "{name:?} {mods} {app}"
            );
        }
    }

    #[test]
    fn the_app_keeps_its_shortcuts_and_shift_page_scrolls() {
        for (name, mods) in [
            (Name::Char('c'), "Mm"),
            (Name::Char('q'), "Mm"),
            (Name::Char('k'), "Mm"),
            (Name::Up, "Mm"),
            (Name::Char('c'), "SC"),
            (Name::Char('V'), "SC"),
            (Name::Char('t'), "SC"),
            (Name::Char('w'), "SC"),
            (Name::Char('a'), "M"),
        ] {
            assert_eq!(
                typed(&with(name.clone(), mods), false),
                Typed::Nothing,
                "{name:?} {mods}"
            );
        }
        assert!(with(Name::Char('c'), "SC").for_app());
        assert!(!with(Name::Char('c'), "C").for_app());
        assert!(!with(Name::Char('k'), "SC").for_app());
        assert!(!with(Name::Left, "Mm").for_app());
        assert_eq!(typed(&with(Name::PageUp, "S"), false), Typed::Scroll(-1));
        assert_eq!(typed(&with(Name::PageDown, "Sm"), false), Typed::Scroll(1));
    }

    #[test]
    fn option_types_its_character_on_a_mac_and_alt_is_meta_elsewhere() {
        let mut press = with(Name::Char('a'), "Am");
        press.text = Some("å".into());
        assert_eq!(typed(&press, false), Typed::Bytes("å".into()));
        press.mac = false;
        press.text = Some("a".into());
        assert_eq!(typed(&press, false), Typed::Bytes(b"\x1ba".to_vec()));
        let mut korean = with(Name::Char('ㅎ'), "");
        korean.text = Some("ㅎ".into());
        assert_eq!(typed(&korean, false), Typed::Bytes("ㅎ".into()));
        let mut shifted = with(Name::Char('a'), "S");
        shifted.text = Some("A".into());
        assert_eq!(typed(&shifted, false), Typed::Bytes(b"A".to_vec()));
    }

    #[test]
    fn mouse_reports_use_sgr_when_asked_and_stop_past_the_old_limit() {
        let mut report = Report {
            button: Button::Left,
            down: true,
            motion: false,
            row: 4,
            col: 9,
            shift: false,
            alt: false,
            ctrl: false,
        };
        assert_eq!(mouse(&report, true).unwrap(), b"\x1b[<0;10;5M");
        report.down = false;
        assert_eq!(mouse(&report, true).unwrap(), b"\x1b[<0;10;5m");
        assert_eq!(mouse(&report, false).unwrap(), b"\x1b[M#*%");
        report.button = Button::WheelUp;
        report.down = true;
        report.ctrl = true;
        assert_eq!(mouse(&report, true).unwrap(), b"\x1b[<80;10;5M");
        report.button = Button::Left;
        report.motion = true;
        report.ctrl = false;
        assert_eq!(mouse(&report, true).unwrap(), b"\x1b[<32;10;5M");
        report.down = false;
        assert_eq!(mouse(&report, true).unwrap(), b"\x1b[<35;10;5M");
        assert_eq!(mouse(&report, false).unwrap(), b"\x1b[MC*%");
        report.col = 300;
        assert_eq!(mouse(&report, false), None);
    }
}
