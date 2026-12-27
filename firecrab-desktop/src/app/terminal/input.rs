//! Keys, the mouse and the input method of the window, as the terminal reads them.
use std::time::{Duration, Instant};

use podbag_ui::winit::event::Ime;
use podbag_ui::winit::keyboard::Key as Logical;
use podbag_ui::{Id, KeyPress, NamedKey, Point, Raw, RawButton, Rect};

use super::Grid;
use crate::terminals::{At, Button, Frame, Key, Mouse, Name, Press, Select, Terminals};
use podbag_ui::ui::Ui;

const CLICKS: Duration = Duration::from_millis(450);

/// What the page does after the input of a frame.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Asked {
    New,
    Close,
    /// The keyboard moves out of the terminal.
    Leave,
    Link(String),
}

#[derive(Clone, Copy, Default)]
struct Mods {
    shift: bool,
    ctrl: bool,
    alt: bool,
    command: bool,
}

#[derive(Default)]
pub(super) struct Input {
    pub preedit: String,
    mods: Mods,
    /// Where a selection began, and whether the pointer has left that cell.
    drag: Option<(At, bool)>,
    /// The buttons the program has seen go down.
    held: Vec<Button>,
    clicks: Option<(Instant, At, u8)>,
    wheel: f32,
}

/// A key of the window as the terminal names it. None for keys that type nothing.
pub(super) fn press(key: &KeyPress) -> Option<Press> {
    let mac = cfg!(target_os = "macos");
    let m = key.mods;
    let name = match &key.logical_key {
        Logical::Named(named) => match named {
            NamedKey::Enter => Name::Enter,
            NamedKey::Tab => Name::Tab,
            NamedKey::Backspace => Name::Backspace,
            NamedKey::Escape => Name::Escape,
            NamedKey::ArrowUp => Name::Up,
            NamedKey::ArrowDown => Name::Down,
            NamedKey::ArrowLeft => Name::Left,
            NamedKey::ArrowRight => Name::Right,
            NamedKey::Home => Name::Home,
            NamedKey::End => Name::End,
            NamedKey::PageUp => Name::PageUp,
            NamedKey::PageDown => Name::PageDown,
            NamedKey::Insert => Name::Insert,
            NamedKey::Delete => Name::Delete,
            NamedKey::Space => Name::Char(' '),
            other => {
                use NamedKey::*;
                let keys = [F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12];
                Name::F(keys.iter().position(|k| k == other)? as u8 + 1)
            }
        },
        Logical::Character(text) => {
            // Another layout (Korean, Russian) still has Ctrl+C on the key of C.
            let held = m.control_key() || m.super_key() || (m.alt_key() && !mac);
            match key.letter {
                Some(letter) if held => Name::Char(letter),
                _ => Name::Char(text.chars().next()?),
            }
        }
        _ => return None,
    };
    Some(Press {
        name,
        text: key.text.clone(),
        shift: m.shift_key(),
        ctrl: m.control_key(),
        alt: m.alt_key(),
        command: m.super_key(),
        mac,
    })
}

fn modifier(key: &KeyPress) -> bool {
    matches!(
        key.logical_key,
        Logical::Named(
            NamedKey::Shift
                | NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
                | NamedKey::Meta
        )
    )
}

impl Input {
    /// Cmd on a Mac, Ctrl elsewhere: then a link opens on a click.
    pub fn link_key(&self) -> bool {
        if cfg!(target_os = "macos") {
            self.mods.command
        } else {
            self.mods.ctrl
        }
    }

    /// Copy, paste, a new terminal and closing this one: before the program sees the keys.
    pub fn shortcuts(&mut self, ui: &mut Ui, terminals: &mut Terminals, key: Key) -> Vec<Asked> {
        let found: Vec<(usize, char)> = ui
            .keys()
            .filter_map(|(i, k)| {
                let press = press(k)?;
                match press.name {
                    Name::Char(c @ ('c' | 'v' | 't' | 'w')) if press.for_app() => Some((i, c)),
                    _ if press.leaves() => Some((i, '\u{1b}')),
                    _ => None,
                }
            })
            .collect();
        let mut asked = Vec::new();
        for (i, letter) in found {
            ui.consume_key(i);
            match letter {
                '\u{1b}' => asked.push(Asked::Leave),
                'c' => {
                    if let Some(text) = terminals.copy(key) {
                        ui.p.clipboard().write(text);
                    }
                }
                'v' => {
                    if let Some(text) = ui.p.clipboard().read().filter(|t| !t.is_empty()) {
                        terminals.paste(key, &text);
                    }
                }
                't' => asked.push(Asked::New),
                _ => asked.push(Asked::Close),
            }
        }
        asked
    }

    /// Everything else of this frame for the terminal `key`.
    pub fn read(
        &mut self,
        ui: &mut Ui,
        terminals: &mut Terminals,
        (id, key, frame): (Id, Key, &Frame),
        events: Vec<Raw>,
        grid: &Grid,
    ) -> Vec<Asked> {
        let mut asked = Vec::new();
        for event in events {
            match event {
                Raw::Blur => {
                    self.mods = Mods::default();
                    self.drag = None;
                    self.held.clear();
                    self.preedit.clear();
                }
                Raw::Key { key: k, down } => {
                    self.keyed(&k, down);
                    if down
                        && !modifier(&k)
                        && let Some(press) = press(&k)
                    {
                        terminals.press(key, &press);
                    }
                }
                Raw::Ime(Ime::Preedit(text, _)) => {
                    // The cursor, where the text is composed, comes into view.
                    if self.preedit.is_empty() && !text.is_empty() {
                        terminals.show_end(key);
                    }
                    self.preedit = text;
                }
                Raw::Ime(Ime::Commit(text)) => {
                    self.preedit.clear();
                    terminals.text(key, &text);
                }
                Raw::Ime(Ime::Disabled) => self.preedit.clear(),
                Raw::Ime(Ime::Enabled) => (),
                Raw::Button { button, down, pos } => {
                    let at = grid.at(pos);
                    let button = match button {
                        RawButton::Primary => Button::Left,
                        RawButton::Secondary => Button::Right,
                        RawButton::Middle => Button::Middle,
                    };
                    if down
                        && button == Button::Left
                        && self.link_key()
                        && let Some(url) = frame.link_at(at)
                    {
                        asked.push(Asked::Link(url.into()));
                        continue;
                    }
                    self.button(terminals, key, (button, down), at, ui.now());
                }
                Raw::Move(pos) => self.moved(terminals, key, grid.at(pos)),
            }
        }
        let (_, dy) = ui.take_scroll_xy(id, grid.line);
        if dy != 0. {
            self.wheel -= dy;
            let lines = (self.wheel / grid.line).trunc();
            self.wheel -= lines * grid.line;
            let at = ui.pointer().map_or_else(At::default, |p| grid.at(p));
            terminals.wheel(
                key,
                lines as i32,
                at,
                self.mouse(Button::WheelUp, true, false),
            );
        }
        asked
    }

    /// The modifiers held after a key. A modifier key itself can come before the system says
    /// that it is held, as on a Mac: its own press counts at once.
    fn keyed(&mut self, key: &KeyPress, down: bool) {
        self.mods = Mods {
            shift: key.mods.shift_key(),
            ctrl: key.mods.control_key(),
            alt: key.mods.alt_key(),
            command: key.mods.super_key(),
        };
        if !modifier(key) {
            return;
        }
        match key.logical_key {
            Logical::Named(NamedKey::Shift) => self.mods.shift = down,
            Logical::Named(NamedKey::Control) => self.mods.ctrl = down,
            Logical::Named(NamedKey::Alt | NamedKey::AltGraph) => self.mods.alt = down,
            _ => self.mods.command = down,
        }
    }

    fn mouse(&self, button: Button, down: bool, motion: bool) -> Mouse {
        Mouse {
            button,
            down,
            motion,
            shift: self.mods.shift,
            alt: self.mods.alt,
            ctrl: self.mods.ctrl,
        }
    }

    fn button(
        &mut self,
        terminals: &mut Terminals,
        key: Key,
        (button, down): (Button, bool),
        at: At,
        now: Instant,
    ) {
        if self.drag.is_none() && terminals.pointer(key, at, self.mouse(button, down, false)) {
            self.held.retain(|b| *b != button);
            if down {
                self.held.push(button);
            }
            return;
        }
        if button != Button::Left {
            return;
        }
        if !down {
            if let Some((_, false)) = self.drag
                && self.clicks.is_some_and(|c| c.2 == 1)
            {
                terminals.unselect(key);
            }
            self.drag = None;
            return;
        }
        let count = match self.clicks {
            Some((last, place, n))
                if now.duration_since(last) < CLICKS
                    && place.row == at.row
                    && place.col == at.col =>
            {
                n % 3 + 1
            }
            _ => 1,
        };
        self.clicks = Some((now, at, count));
        let how = match count {
            1 => Select::Cells,
            2 => Select::Words,
            _ => Select::Lines,
        };
        terminals.select(key, at, Some(how));
        self.drag = Some((at, false));
    }

    fn moved(&mut self, terminals: &mut Terminals, key: Key, at: At) {
        if let Some((start, moved)) = &mut self.drag {
            if start.row != at.row || start.col != at.col {
                *moved = true;
            }
            terminals.select(key, at, None);
            return;
        }
        let button = self.held.last().copied().unwrap_or(Button::Left);
        let mouse = self.mouse(button, !self.held.is_empty(), true);
        terminals.pointer(key, at, mouse);
    }
}

/// The cell under a point, and whether the point is on its right half.
impl Grid {
    pub(super) fn at(&self, p: Point) -> At {
        let x = ((p.x - self.origin.x) / self.cell).max(0.);
        let y = ((p.y - self.origin.y) / self.line).max(0.);
        let col = (x as u16).min(self.size.cols.saturating_sub(1));
        At {
            row: (y as u16).min(self.size.rows.saturating_sub(1)),
            col,
            right: x - f32::from(col) >= 0.5,
        }
    }

    /// The rectangle of `cells` cells from `col` in `row`, on whole pixels of the screen.
    pub(super) fn cells(&self, row: u16, col: u16, cells: u16) -> Rect {
        let x0 = self.x(col);
        let x1 = self.x(col + cells);
        let (y0, y1) = (self.y(row), self.y(row + 1));
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    fn x(&self, col: u16) -> f32 {
        ((self.origin.x + f32::from(col) * self.cell) * self.scale).round() / self.scale
    }

    fn y(&self, row: u16) -> f32 {
        ((self.origin.y + f32::from(row) * self.line) * self.scale).round() / self.scale
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use podbag_ui::ModifiersState;

    #[test]
    fn another_layout_keeps_ctrl_on_the_latin_letter_and_keys_name_themselves() {
        let mut korean = KeyPress::char("ㅊ").with_mods(ModifiersState::CONTROL);
        korean.letter = Some('c');
        let p = press(&korean).unwrap();
        assert_eq!((p.name, p.ctrl), (Name::Char('c'), true));
        let typed = press(&KeyPress::char("ㅊ")).unwrap();
        assert_eq!(typed.name, Name::Char('ㅊ'));
        assert_eq!(
            press(&KeyPress::named(NamedKey::F5)).unwrap().name,
            Name::F(5)
        );
        assert_eq!(
            press(&KeyPress::named(NamedKey::Space)).unwrap().name,
            Name::Char(' ')
        );
        assert!(press(&KeyPress::named(NamedKey::Shift)).is_none());
    }

    #[test]
    fn a_modifier_counts_from_its_own_press() {
        let mut input = Input::default();
        let link = if cfg!(target_os = "macos") {
            NamedKey::Super
        } else {
            NamedKey::Control
        };
        input.keyed(&KeyPress::named(link), true);
        assert!(input.link_key());
        input.keyed(&KeyPress::named(NamedKey::Shift), true);
        assert!(input.mouse(Button::Left, true, false).shift);
        let mut up = KeyPress::named(NamedKey::Shift);
        up.mods = ModifiersState::SHIFT;
        input.keyed(&up, false);
        assert!(!input.mouse(Button::Left, true, false).shift);
    }

    #[test]
    fn a_point_finds_its_cell_and_the_half_of_it() {
        let grid = Grid {
            origin: Point::new(10., 20.),
            cell: 8.,
            line: 18.,
            size: crate::terminals::Size { rows: 24, cols: 80 },
            scale: 2.,
        };
        assert_eq!(
            grid.at(Point::new(10., 20.)),
            At {
                row: 0,
                col: 0,
                right: false
            }
        );
        assert_eq!(
            grid.at(Point::new(30., 57.)),
            At {
                row: 2,
                col: 2,
                right: true
            }
        );
        assert_eq!(
            grid.at(Point::new(5000., 5000.)),
            At {
                row: 23,
                col: 79,
                right: true
            }
        );
        let a = grid.cells(0, 3, 1);
        let b = grid.cells(0, 4, 2);
        assert_eq!(a.right(), b.x);
        // At 125 % a row is 22.5 pixels: rows still meet on whole pixels.
        let grid = Grid {
            scale: 1.25,
            ..grid
        };
        for row in 0..4 {
            let (a, b) = (grid.cells(row, 0, 1), grid.cells(row + 1, 0, 1));
            assert_eq!(a.bottom(), b.y);
            assert_eq!((b.y * 1.25).fract(), 0.);
        }
    }
}
