//! The emulator of one terminal and the picture a face paints of it.

use std::sync::{Arc, Mutex};

use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::cell::{Flags, Hyperlink};
use alacritty_terminal::term::{Config, Osc52, TermMode, viewport_to_point};
use alacritty_terminal::vte::ansi::{self, CursorShape, NamedColor, Processor};

use super::keys::{self, Button, Report};
use super::{At, Size};

pub const HISTORY: usize = 10_000;
/// Longer addresses are no links: a program could make every frame copy megabytes.
const ADDRESS: usize = 2048;
/// Longer OSC sequences go unread, so a program cannot fill the app's memory with one.
const OSC: usize = 4096;
/// Marks on one character, such as accents. More only cost memory and time.
const MARKS: usize = 16;
/// Output goes to the emulator in pieces of this size, so marks are cut before they pile up.
const PIECE: usize = 4096;

/// The first sixteen colors: black, red, green, yellow, blue, magenta, cyan, white, then bright.
pub const PALETTE: [u32; 16] = [
    0x3A3833, 0xE0685A, 0x7DBB72, 0xD9A94A, 0x6FA3DC, 0xC58ACB, 0x62B8B4, 0xD8D5CC, 0x6B6860,
    0xF08577, 0x98D08D, 0xECC26B, 0x8DBBEC, 0xDBA6E0, 0x80CFCB, 0xF5F3EC,
];

/// The face's ink and ground, or a color the program chose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Color {
    #[default]
    Ink,
    Ground,
    Rgb(u8, u8, u8),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub fg: Color,
    pub bg: Color,
    pub bold: bool,
    pub italic: bool,
    pub dim: bool,
    pub underline: bool,
    pub strike: bool,
    pub selected: bool,
}

/// Cells next to each other with one style: narrow characters, one cell each, or one wide
/// character on its two cells.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Span {
    pub col: u16,
    pub cells: u16,
    pub wide: bool,
    pub text: String,
    pub style: Style,
}

/// One row of the screen. Rows compare whole, so a face can send only the ones that changed.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Cells {
    pub spans: Vec<Span>,
    /// The row goes on in the next one.
    pub wrapped: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub row: u16,
    pub cols: std::ops::Range<u16>,
    pub url: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    pub row: u16,
    pub col: u16,
    pub wide: bool,
    /// False when the program hid it, as programs that draw their own do. Its place still
    /// counts: the text being composed goes there.
    pub shown: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modes {
    pub app_cursor: bool,
    pub bracketed_paste: bool,
    /// The program reads the mouse.
    pub mouse: bool,
    pub alternate: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    pub generation: u64,
    pub size: Size,
    pub rows: Vec<Cells>,
    /// None while scrolled away. A face draws it only when `shown`.
    pub cursor: Option<Cursor>,
    pub modes: Modes,
    /// Rows of history above the screen, and how many of them are shown.
    pub history: usize,
    pub scrolled: usize,
    pub links: Vec<Link>,
}

impl Frame {
    pub fn link_at(&self, at: At) -> Option<&str> {
        self.links
            .iter()
            .find(|link| link.row == at.row && link.cols.contains(&at.col))
            .map(|link| link.url.as_str())
    }
}

/// What the emulator asked for while it read, for the caller to answer without its lock.
#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<Event>>>);

impl EventListener for Events {
    fn send_event(&self, event: Event) {
        if let Ok(mut events) = self.0.lock() {
            events.push(event);
        }
    }
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
    fn screen_lines(&self) -> usize {
        usize::from(self.rows.max(1))
    }
    fn columns(&self) -> usize {
        usize::from(self.cols.max(2))
    }
}

/// Words a guest sends that the app passes on.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Heard {
    pub answer: Vec<u8>,
    /// A new title, or `Some("")` to go back to the first one.
    pub title: Option<String>,
}

pub(super) struct Screen {
    term: Term<Events>,
    parser: Processor,
    osc: super::osc::Osc,
    events: Events,
    size: Size,
}

/// How a selection grows from where it began.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Select {
    Cells,
    Words,
    Lines,
}

impl Screen {
    pub fn new(size: Size) -> Self {
        let events = Events::default();
        let config = Config {
            scrolling_history: HISTORY,
            osc52: Osc52::Disabled,
            ..Config::default()
        };
        Self {
            term: Term::new(config, &size, events.clone()),
            parser: Processor::new(),
            osc: super::osc::Osc::default(),
            events,
            size,
        }
    }

    pub fn read(&mut self, bytes: &[u8]) -> Heard {
        let bytes = self.osc.pass(bytes, OSC);
        for piece in bytes.chunks(PIECE) {
            self.parser.advance(&mut self.term, piece);
            if !ascii(piece) {
                self.trim_marks();
            }
        }
        let events = std::mem::take(&mut *self.events.0.lock().unwrap_or_else(|e| e.into_inner()));
        let mut heard = Heard::default();
        for event in events {
            match event {
                Event::PtyWrite(text) => heard.answer.extend(text.as_bytes()),
                Event::ColorRequest(index, answer) => {
                    heard.answer.extend(answer(self.color_of(index)).as_bytes());
                }
                Event::TextAreaSizeRequest(answer) => {
                    let size = WindowSize {
                        num_lines: self.size.rows,
                        num_cols: self.size.cols,
                        cell_width: 8,
                        cell_height: 17,
                    };
                    heard.answer.extend(answer(size).as_bytes());
                }
                Event::Title(title) => heard.title = Some(title),
                Event::ResetTitle => heard.title = Some(String::new()),
                // The clipboard, the bell and the rest stay with the guest.
                _ => (),
            }
        }
        heard
    }

    /// Marks only land on the screen, so no cell there keeps more than `MARKS`.
    fn trim_marks(&mut self) {
        let (rows, cols) = (self.term.screen_lines(), self.term.columns());
        let grid = self.term.grid_mut();
        for row in 0..rows {
            for col in 0..cols {
                let cell = &mut grid[Line(row as i32)][Column(col)];
                let Some(marks) = cell.zerowidth().filter(|m| m.len() > MARKS) else {
                    continue;
                };
                let marks = marks[..MARKS].to_vec();
                let (c, flags) = (cell.c, cell.flags);
                cell.clear_wide();
                cell.c = c;
                cell.flags = flags;
                for mark in marks {
                    cell.push_zerowidth(mark);
                }
            }
        }
    }

    pub fn size(&self) -> Size {
        self.size
    }

    pub fn resize(&mut self, size: Size) {
        self.size = size;
        self.term.resize(size);
    }

    pub fn modes(&self) -> Modes {
        let mode = *self.term.mode();
        Modes {
            app_cursor: mode.contains(TermMode::APP_CURSOR),
            bracketed_paste: mode.contains(TermMode::BRACKETED_PASTE),
            mouse: mode.intersects(TermMode::MOUSE_MODE),
            alternate: mode.contains(TermMode::ALT_SCREEN),
        }
    }

    pub fn scroll(&mut self, lines: i32) {
        self.term.scroll_display(Scroll::Delta(lines));
    }

    pub fn scroll_pages(&mut self, pages: i32) {
        let rows = self.term.screen_lines() as i32;
        self.term
            .scroll_display(Scroll::Delta(-pages * rows.saturating_sub(1).max(1)));
    }

    pub fn go_to_end(&mut self) {
        if self.term.grid().display_offset() != 0 {
            self.term.scroll_display(Scroll::Bottom);
        }
    }

    /// The column of the cursor, from 0.
    pub fn column(&self) -> usize {
        self.term.grid().cursor.point.column.0
    }

    pub fn history(&self) -> usize {
        self.term.grid().history_size()
    }

    fn point(&self, at: At) -> (Point, Side) {
        let offset = self.term.grid().display_offset();
        let row = usize::from(at.row).min(self.term.screen_lines() - 1);
        let col = usize::from(at.col).min(self.term.columns() - 1);
        let side = if at.right { Side::Right } else { Side::Left };
        (
            viewport_to_point(offset, Point::new(row, Column(col))),
            side,
        )
    }

    pub fn select(&mut self, at: At, how: Option<Select>) {
        let (point, side) = self.point(at);
        match (how, &mut self.term.selection) {
            (Some(how), _) => {
                let ty = match how {
                    Select::Cells => SelectionType::Simple,
                    Select::Words => SelectionType::Semantic,
                    Select::Lines => SelectionType::Lines,
                };
                self.term.selection = Some(Selection::new(ty, point, side));
            }
            (None, Some(selection)) => selection.update(point, side),
            (None, None) => (),
        }
    }

    pub fn unselect(&mut self) -> bool {
        self.term.selection.take().is_some()
    }

    pub fn selected(&self) -> Option<String> {
        self.term
            .selection_to_string()
            .filter(|text| !text.is_empty())
    }

    /// Mouse bytes for the program, if it reads the mouse.
    pub fn report(&self, report: &Report) -> Option<Vec<u8>> {
        let mode = *self.term.mode();
        let wanted = if report.motion {
            mode.contains(TermMode::MOUSE_MOTION)
                || (mode.contains(TermMode::MOUSE_DRAG) && report.down)
        } else {
            mode.intersects(TermMode::MOUSE_MODE)
        };
        if !wanted {
            return None;
        }
        keys::mouse(report, mode.contains(TermMode::SGR_MOUSE))
    }

    /// The wheel: reports, arrow keys in a full-screen program, or the history.
    pub fn wheel(&mut self, lines: i32, at: At, report: Option<Report>) -> Vec<u8> {
        let mode = *self.term.mode();
        if let Some(report) = report
            && mode.intersects(TermMode::MOUSE_MODE)
        {
            let button = if lines < 0 {
                Button::WheelUp
            } else {
                Button::WheelDown
            };
            let one = Report {
                button,
                down: true,
                motion: false,
                row: at.row,
                col: at.col,
                ..report
            };
            let bytes = keys::mouse(&one, mode.contains(TermMode::SGR_MOUSE)).unwrap_or_default();
            return bytes.repeat(lines.unsigned_abs().min(100) as usize);
        }
        if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
            let end = if lines < 0 { b'A' } else { b'B' };
            let lead = if mode.contains(TermMode::APP_CURSOR) {
                b'O'
            } else {
                b'['
            };
            return [0x1b, lead, end].repeat(lines.unsigned_abs().min(100) as usize);
        }
        self.scroll(-lines);
        Vec::new()
    }

    fn color_of(&self, index: usize) -> ansi::Rgb {
        let rgb = |n: u32| ansi::Rgb {
            r: (n >> 16) as u8,
            g: (n >> 8) as u8,
            b: n as u8,
        };
        if let Some(set) = self.term.colors()[index] {
            return set;
        }
        match index {
            0..=255 => {
                let (r, g, b) = indexed(index as u8);
                ansi::Rgb { r, g, b }
            }
            // The panel of the window's work page: its ground and its ink.
            257 => rgb(0x11100d),
            _ => rgb(0xecebe6),
        }
    }

    fn resolve(&self, color: ansi::Color, ground: bool) -> Color {
        let colors = self.term.colors();
        let set = |i: usize| colors[i].map(|c| Color::Rgb(c.r, c.g, c.b));
        match color {
            ansi::Color::Spec(c) => Color::Rgb(c.r, c.g, c.b),
            ansi::Color::Indexed(i) => set(usize::from(i)).unwrap_or_else(|| {
                let (r, g, b) = indexed(i);
                Color::Rgb(r, g, b)
            }),
            ansi::Color::Named(name) => {
                let i = name as usize;
                if i < 16 {
                    return set(i).unwrap_or_else(|| {
                        let (r, g, b) = indexed(i as u8);
                        Color::Rgb(r, g, b)
                    });
                }
                let dim =
                    (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&i);
                if dim {
                    let (r, g, b) = indexed((i - NamedColor::DimBlack as usize) as u8);
                    return Color::Rgb(r, g, b);
                }
                match name {
                    NamedColor::Background => set(257).unwrap_or(Color::Ground),
                    _ if ground => set(257).unwrap_or(Color::Ground),
                    _ => set(256).unwrap_or(Color::Ink),
                }
            }
        }
    }

    pub fn frame(&self, generation: u64) -> Frame {
        let content = self.term.renderable_content();
        let rows = self.term.screen_lines();
        let cols = self.term.columns();
        let offset = content.display_offset;
        let mut lines = vec![Cells::default(); rows];
        for cell in content.display_iter {
            let Ok(row) = usize::try_from(cell.point.line.0 + offset as i32) else {
                continue;
            };
            let Some(line) = lines.get_mut(row) else {
                continue;
            };
            let col = cell.point.column.0;
            let flags = cell.flags;
            if col + 1 == cols && flags.contains(Flags::WRAPLINE) {
                line.wrapped = true;
            }
            if flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let wide = flags.contains(Flags::WIDE_CHAR);
            let mut fg = self.resolve(cell.fg, false);
            let mut bg = self.resolve(cell.bg, true);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::HIDDEN) {
                fg = bg;
            }
            let style = Style {
                fg,
                bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                dim: flags.contains(Flags::DIM),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
                strike: flags.contains(Flags::STRIKEOUT),
                selected: content.selection.is_some_and(|s| {
                    s.contains(cell.point)
                        || wide && s.contains(Point::new(cell.point.line, cell.point.column + 1))
                }),
            };
            let mut text = String::new();
            let c = if flags.contains(Flags::LEADING_WIDE_CHAR_SPACER) {
                ' '
            } else {
                cell.c
            };
            text.push(shown(c));
            for &extra in cell.zerowidth().unwrap_or_default().iter().take(MARKS) {
                if !hidden(extra) {
                    text.push(extra);
                }
            }
            let cells = if wide { 2 } else { 1 };
            match line.spans.last_mut() {
                Some(last) if !wide && !last.wide && last.style == style => {
                    last.text.push_str(&text);
                    last.cells += 1;
                }
                _ => line.spans.push(Span {
                    col: col as u16,
                    cells,
                    wide,
                    text,
                    style,
                }),
            }
        }
        let cursor = content.cursor;
        let cursor = usize::try_from(cursor.point.line.0 + offset as i32)
            .ok()
            .filter(|row| *row < rows)
            .map(|row| Cursor {
                row: row as u16,
                col: cursor.point.column.0 as u16,
                wide: self.term.grid()[cursor.point]
                    .flags
                    .contains(Flags::WIDE_CHAR),
                shown: cursor.shape != CursorShape::Hidden,
            });
        let links = self.links(&lines);
        Frame {
            generation,
            size: self.size,
            rows: lines,
            cursor,
            modes: self.modes(),
            history: self.history(),
            scrolled: offset,
            links,
        }
    }

    /// OSC 8 links and addresses in the text, also over wrapped rows. Only http and https.
    fn links(&self, rows: &[Cells]) -> Vec<Link> {
        let mut links = Vec::new();
        let offset = self.term.grid().display_offset();
        let grid = self.term.grid();
        let cols = self.term.columns();
        for (row, _) in rows.iter().enumerate() {
            let line = Line(row as i32) - offset;
            let mut start: Option<(u16, Hyperlink)> = None;
            for col in 0..=cols {
                let link = (col < cols)
                    .then(|| grid[line][Column(col)].hyperlink())
                    .flatten()
                    .filter(|link| link.uri().len() <= ADDRESS && web(link.uri()));
                let same = match (&start, &link) {
                    (Some((_, a)), Some(b)) => a == b || a.uri() == b.uri(),
                    (None, None) => true,
                    _ => false,
                };
                if same {
                    continue;
                }
                if let Some((from, link)) = start.take() {
                    links.push(Link {
                        row: row as u16,
                        cols: from..col as u16,
                        url: link.uri().to_owned(),
                    });
                }
                start = link.map(|link| (col as u16, link));
            }
        }
        let mut row = 0;
        while row < rows.len() {
            let mut text = String::new();
            let mut places = Vec::new();
            loop {
                // A wide character that did not fit leaves a space before its row ends.
                let line = Line(row as i32) - offset;
                let spacer = rows[row].wrapped
                    && grid[line][Column(cols - 1)]
                        .flags
                        .contains(Flags::LEADING_WIDE_CHAR_SPACER);
                for span in &rows[row].spans {
                    let mut col = span.col;
                    for c in span.text.chars() {
                        if spacer && usize::from(col) == cols - 1 {
                            break;
                        }
                        if unicode_width::UnicodeWidthChar::width(c) == Some(0)
                            && !places.is_empty()
                        {
                            continue;
                        }
                        places.push((row as u16, col, if span.wide { 2 } else { 1 }));
                        text.push(c);
                        col += if span.wide { 2 } else { 1 };
                    }
                }
                row += 1;
                if !rows[row - 1].wrapped || row == rows.len() {
                    break;
                }
            }
            for (start, url) in addresses(&text) {
                let count = url.chars().count();
                let first_char = text[..start].chars().count();
                let mut current: Option<Link> = None;
                for &(r, c, w) in &places[first_char..first_char + count] {
                    match &mut current {
                        Some(link) if link.row == r => link.cols.end = c + w,
                        _ => {
                            if let Some(done) = current.take() {
                                links.push(done);
                            }
                            current = Some(Link {
                                row: r,
                                cols: c..c + w,
                                url: url.to_owned(),
                            });
                        }
                    }
                }
                links.extend(current);
            }
        }
        links
    }
}

/// Eight bytes at a time: this runs over every byte of output, also in a debug build.
fn ascii(bytes: &[u8]) -> bool {
    // SAFETY: every bit pattern is a valid u64.
    let (head, words, tail) = unsafe { bytes.align_to::<u64>() };
    head.is_ascii() && tail.is_ascii() && !words.iter().any(|w| w & 0x8080_8080_8080_8080 != 0)
}

/// Addresses in plain text: where each begins, in bytes, and the address.
fn addresses(text: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut rest = 0;
    while let Some(at) = ["https://", "http://"]
        .iter()
        .filter_map(|scheme| text[rest..].find(scheme))
        .min()
    {
        let start = rest + at;
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || "<>\"'`{}|\\^".contains(c) || c.is_control())
            .map_or(text.len(), |n| start + n);
        let mut url = &text[start..end];
        while let Some(last) = url.chars().last() {
            let open = match last {
                ')' => '(',
                ']' => '[',
                _ => '\0',
            };
            let unbalanced = open != '\0' && url.matches(open).count() < url.matches(last).count();
            if ".,;:!?".contains(last) || unbalanced {
                url = &url[..url.len() - last.len_utf8()];
            } else {
                break;
            }
        }
        if url.len() > "https://".len() && url.len() <= ADDRESS && web(url) {
            found.push((start, url));
        }
        rest = end.max(start + 1);
    }
    found
}

fn web(url: &str) -> bool {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    rest.is_some_and(|r| !r.is_empty()) && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// Characters that would turn text around or hide in it: drawn as nothing.
pub(super) fn hidden(c: char) -> bool {
    matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        || c.is_control()
}

fn shown(c: char) -> char {
    if hidden(c) { ' ' } else { c }
}

/// The 256 colors: the sixteen of the palette, a 6 × 6 × 6 cube and 24 grays.
pub fn indexed(i: u8) -> (u8, u8, u8) {
    match i {
        0..=15 => {
            let n = PALETTE[usize::from(i)];
            ((n >> 16) as u8, (n >> 8) as u8, n as u8)
        }
        16..=231 => {
            let i = i - 16;
            let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            (level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        _ => {
            let v = 8 + (i - 232) * 10;
            (v, v, v)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(rows: u16, cols: u16, text: &str) -> Screen {
        let mut s = Screen::new(Size { rows, cols });
        s.read(text.as_bytes());
        s
    }

    fn row(frame: &Frame, n: usize) -> String {
        frame.rows[n]
            .spans
            .iter()
            .map(|s| s.text.as_str())
            .collect::<String>()
    }

    #[test]
    fn a_wide_character_takes_its_two_cells_alone() {
        let frame = screen(3, 10, "a한b글").frame(1);
        let spans = &frame.rows[0].spans;
        assert_eq!(spans[0].text, "a");
        assert_eq!((spans[1].col, spans[1].cells, spans[1].wide), (1, 2, true));
        assert_eq!(spans[1].text, "한");
        assert_eq!((spans[2].col, spans[2].text.as_str()), (3, "b"));
        assert_eq!((spans[3].col, spans[3].text.as_str()), (4, "글"));
        assert_eq!(
            frame.cursor,
            Some(Cursor {
                row: 0,
                col: 6,
                wide: false,
                shown: true,
            })
        );
        // A program that draws its own cursor hides this one: its place stays.
        let mut s = screen(3, 10, "ab");
        s.read(b"\x1b[?25l");
        let cursor = s.frame(2).cursor.unwrap();
        assert_eq!((cursor.col, cursor.shown), (2, false));
        // A wide character that does not fit wraps whole.
        let frame = screen(3, 4, "abc한").frame(1);
        assert_eq!(row(&frame, 0), "abc ");
        assert!(frame.rows[0].wrapped);
        assert_eq!(frame.rows[1].spans[0].text, "한");
    }

    #[test]
    fn colors_come_from_the_palette_and_true_color_stays() {
        let frame = screen(
            2,
            20,
            "\x1b[31mr\x1b[1;92mg\x1b[0;38;5;196mx\x1b[38;2;1;2;3my\x1b[7mz\x1b[0m",
        )
        .frame(1);
        let styles: Vec<_> = frame.rows[0].spans.iter().map(|s| s.style).collect();
        assert_eq!(styles[0].fg, Color::Rgb(0xE0, 0x68, 0x5A));
        assert_eq!(
            (styles[1].fg, styles[1].bold),
            (Color::Rgb(0x98, 0xD0, 0x8D), true)
        );
        assert_eq!(styles[2].fg, Color::Rgb(255, 0, 0));
        assert_eq!(styles[3].fg, Color::Rgb(1, 2, 3));
        assert_eq!(
            (styles[4].fg, styles[4].bg),
            (Color::Ground, Color::Rgb(1, 2, 3))
        );
        assert_eq!(styles[5].fg, Color::Ink);
    }

    #[test]
    fn a_query_gets_its_answer() {
        let mut s = Screen::new(Size { rows: 24, cols: 80 });
        s.read(b"abc");
        let heard = s.read(b"\x1b[6n\x1b[c\x1b]11;?\x07");
        let answer = String::from_utf8(heard.answer).unwrap();
        assert!(answer.starts_with("\x1b[1;4R\x1b[?6c"), "{answer:?}");
        assert!(answer.contains("]11;rgb:1111/1010/0d0d"), "{answer:?}");
        assert_eq!(
            s.read(b"\x1b]2;my title\x07").title.as_deref(),
            Some("my title")
        );
        assert!(s.read(b"\x1b]52;c;aGVsbG8=\x07").answer.is_empty());
        assert!(s.read(b"\x1b]52;c;?\x07").answer.is_empty());
    }

    #[test]
    fn links_are_found_over_wrapped_rows_and_osc8_only_for_the_web() {
        let mut s = screen(4, 10, "see https://claude.ai/oauth?code=1 ok");
        let frame = s.frame(1);
        let urls: Vec<_> = frame
            .links
            .iter()
            .map(|l| (l.row, l.cols.clone(), l.url.as_str()))
            .collect();
        assert_eq!(
            urls,
            [
                (0, 4..10, "https://claude.ai/oauth?code=1"),
                (1, 0..10, "https://claude.ai/oauth?code=1"),
                (2, 0..10, "https://claude.ai/oauth?code=1"),
                (3, 0..4, "https://claude.ai/oauth?code=1"),
            ]
        );
        assert_eq!(
            frame.link_at(At {
                row: 1,
                col: 3,
                right: false
            }),
            Some("https://claude.ai/oauth?code=1")
        );
        s.read(b"\r\n\x1b]8;;https://example.com/x\x07here\x1b]8;;\x07 \x1b]8;;file:///etc/passwd\x07no\x1b]8;;\x07");
        let frame = s.frame(2);
        assert!(
            frame
                .links
                .iter()
                .any(|l| l.url == "https://example.com/x" && l.cols == (0..4))
        );
        assert!(!frame.links.iter().any(|l| l.url.starts_with("file:")));
        assert_eq!(addresses("(see http://a.b/c).")[0].1, "http://a.b/c");
        assert_eq!(addresses("http://a.b/(x)")[0].1, "http://a.b/(x)");
        assert!(addresses("https:// x").is_empty());
    }

    #[test]
    fn a_link_that_wraps_at_a_wide_character_keeps_its_end() {
        let frame = screen(3, 10, "https://a.b/c한한한한").frame(1);
        assert!(frame.rows[1].wrapped);
        let urls: Vec<_> = frame.links.iter().map(|l| l.url.as_str()).collect();
        assert_eq!(urls, ["https://a.b/c한한한한"; 3]);
    }

    #[test]
    fn hostile_output_stays_small() {
        // An address too long to be a link, a sequence that never ends, and marks that pile up.
        let long = format!("\x1b]8;;https://{}\x07x\x1b]8;;\x07", "a".repeat(3000));
        let mut s = screen(4, 20, &long);
        assert!(s.frame(1).links.is_empty());
        s.read(b"\x1b]2;");
        for _ in 0..100 {
            s.read(&[b'y'; 10_000]);
        }
        s.read(b"\x07ok");
        let frame = s.frame(2);
        assert_eq!(row(&frame, 0).trim_end(), "xok");
        s.read(format!("\r\na{}", "\u{301}".repeat(5000)).as_bytes());
        let marks = s.term.grid()[Line(1)][Column(0)].zerowidth().unwrap().len();
        assert_eq!(marks, MARKS);
        assert_eq!(row(&s.frame(3), 1).chars().count(), 20 + MARKS);
    }

    #[test]
    fn text_that_turns_around_is_not_drawn() {
        let frame = screen(2, 10, "a\u{202e}bc").frame(1);
        assert_eq!(row(&frame, 0).trim_end(), "abc");
    }

    #[test]
    fn selection_marks_its_cells_and_copies_wrapped_rows_as_one() {
        let mut s = screen(3, 5, "hello world");
        s.select(
            At {
                row: 0,
                col: 0,
                right: false,
            },
            Some(Select::Cells),
        );
        s.select(
            At {
                row: 2,
                col: 0,
                right: true,
            },
            None,
        );
        assert_eq!(s.selected().as_deref(), Some("hello world"));
        let frame = s.frame(1);
        assert!(frame.rows[1].spans.iter().all(|span| span.style.selected));
        s.select(
            At {
                row: 1,
                col: 2,
                right: false,
            },
            Some(Select::Words),
        );
        assert_eq!(s.selected().as_deref(), Some("world"));
        assert!(s.unselect());
        assert_eq!(s.selected(), None);
    }

    #[test]
    fn history_keeps_ten_thousand_lines() {
        let mut s = Screen::new(Size { rows: 5, cols: 10 });
        s.read("x\r\n".repeat(HISTORY + 500).as_bytes());
        assert_eq!(s.history(), HISTORY);
        s.scroll(3);
        assert_eq!(s.frame(1).scrolled, 3);
        s.go_to_end();
        assert_eq!(s.frame(1).scrolled, 0);
    }
}
