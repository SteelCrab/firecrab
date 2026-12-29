//! Positions are in terminal cells, including the second cell of a wide letter.

use ratatui::buffer::Buffer;
use ratatui::crossterm::event::KeyCode;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use unicode_segmentation::UnicodeSegmentation;

use super::input::Hit;
use super::logos::Colors;
pub(super) use crate::cells::{Width, prefix, tail};

pub(super) const NORMAL: Style = Style::new();
pub(super) const DIM: Style = NORMAL.add_modifier(Modifier::DIM);
pub(super) const BOLD: Style = NORMAL.add_modifier(Modifier::BOLD);
pub(super) const REVERSE: Style = NORMAL.add_modifier(Modifier::REVERSED);

pub(super) struct Screen<'a> {
    pub buf: &'a mut Buffer,
    pub left: usize,
    pub w: usize,
    pub h: usize,
    pub colors: Colors,
    pub sample: Option<&'static str>,
    pub pictures: Option<Vec<(Rect, super::pictures::Picture)>>,
    pub cursor: Option<(u16, u16)>,
    pub hits: Vec<(Rect, Hit)>,
}

pub(super) struct Button<'a> {
    pub key: &'static str,
    text: &'a str,
    strong: bool,
    hit: Option<&'a Hit>,
}

impl<'a> Button<'a> {
    pub fn new(key: &'static str, text: &'a str) -> Self {
        Self {
            key,
            text,
            strong: false,
            hit: None,
        }
    }

    pub fn choice(text: &'a str, selected: bool, hit: &'a Hit) -> Self {
        Self {
            key: if selected { "›" } else { " " },
            text,
            strong: selected,
            hit: Some(hit),
        }
    }

    pub fn strong(mut self) -> Self {
        self.strong = true;
        self
    }

    pub fn enter(text: &'a str) -> Self {
        Self::new("Enter", text).strong()
    }

    pub fn code(&self) -> KeyCode {
        use KeyCode::*;
        match self.key {
            "Enter" => Enter,
            "Esc" => Esc,
            "Tab" => Tab,
            "F8" => F(8),
            "Space" => Char(' '),
            "↑↓" => Down,
            "←→" => Right,
            "←" => Left,
            other => Char(other.chars().next().unwrap_or_default()),
        }
    }

    pub fn width(&self) -> usize {
        self.key.width() + self.text.width() + if self.strong { 3 } else { 1 }
    }
}

pub(super) fn buttons_width(buttons: &[Button<'_>]) -> usize {
    buttons.iter().map(Button::width).sum::<usize>() + 3 * buttons.len().saturating_sub(1)
}

pub(super) fn button_rows<'a>(
    mut buttons: &'a [Button<'a>],
    width: usize,
) -> impl Iterator<Item = &'a [Button<'a>]> {
    std::iter::from_fn(move || {
        let (first, rest) = buttons.split_first()?;
        let mut used = first.width();
        let mut count = 1;
        for button in rest {
            used += 3 + button.width();
            if used > width {
                break;
            }
            count += 1;
        }
        let (row, rest) = buttons.split_at(count);
        buttons = rest;
        Some(row)
    })
}

/// A blank menu or action cell still separates the detail from the next row's buttons.
#[derive(Clone, Copy)]
pub(super) struct Columns {
    pub name: usize,
    pub detail: usize,
    pub action: usize,
    pub more: usize,
}

impl Columns {
    /// Dialog rows have no picture or trailing menu. Keep space for an
    /// address even on a 40-column terminal.
    pub fn dialog(room: usize, state: usize) -> Self {
        let action = room.saturating_sub(state);
        let detail = (action / 2).min(action.saturating_sub(17));
        Self {
            name: 0,
            detail,
            action,
            more: room,
        }
    }

    pub fn line(&self, name: &str, detail: &str, state: &str) -> String {
        fn cell(value: &str, width: usize) -> String {
            let room = width.saturating_sub(2);
            let mut text = prefix(value, room).to_owned();
            if text.len() < value.len() && room > 0 {
                text = format!("{}…", prefix(value, room - 1));
            }
            text.push_str(&" ".repeat(width.saturating_sub(text.width())));
            text
        }
        let mut line = cell(name, self.detail);
        if state.is_empty() {
            line.push_str(detail);
        } else {
            line.push_str(&cell(detail, self.action - self.detail));
            line.push_str(state);
        }
        line
    }

    pub fn new(width: usize, action: usize) -> Self {
        let more = width.saturating_sub(2);
        let action = more.saturating_sub(2 + action);
        let name = 6;
        let detail = name + action.saturating_sub(name) / 2;
        Self {
            name,
            detail,
            action,
            more,
        }
    }
}

impl Screen<'_> {
    pub fn wide(&self) -> bool {
        self.w >= 64 && self.h >= 20
    }

    pub fn put(&mut self, x: usize, y: usize, text: &str, style: Style) -> usize {
        self.fit(x, y, self.w, text, style)
    }

    pub fn fit(&mut self, x: usize, y: usize, room: usize, text: &str, style: Style) -> usize {
        if x >= self.w || y >= self.h {
            return x;
        }
        let room = room.min(self.w - x);
        if room == 0 {
            return x;
        }
        let clipped;
        let text = if text.len() > room && prefix(text, room).len() < text.len() {
            clipped = format!("{}…", prefix(text, room - 1));
            clipped.as_str()
        } else {
            text
        };
        self.buf
            .set_stringn(
                (self.left + x) as u16,
                y as u16,
                text,
                room,
                Style::reset().patch(style),
            )
            .0 as usize
            - self.left
    }

    pub fn hit(&mut self, x: usize, y: usize, end: usize, hit: Hit) {
        if x < end && x < self.w && y < self.h {
            self.hits.push((
                Rect::new(
                    (self.left + x) as u16,
                    y as u16,
                    (end.min(self.w) - x) as u16,
                    1,
                ),
                hit,
            ));
        }
    }

    pub fn line(&mut self, y: usize) {
        self.put(0, y, &"─".repeat(self.w), DIM);
    }

    pub fn row(
        &mut self,
        y: usize,
        selected: bool,
        style: Style,
        hit: Option<Hit>,
        action: Option<(&str, Hit)>,
        more: Option<Hit>,
    ) -> usize {
        let columns = Columns::new(
            self.w,
            action.as_ref().map_or(0, |(label, _)| label.width()),
        );
        self.list_row(y, selected, style, hit, columns, (action, more))
    }

    pub fn list_row(
        &mut self,
        y: usize,
        selected: bool,
        style: Style,
        hit: Option<Hit>,
        cols: Columns,
        (action, more): (Option<(&str, Hit)>, Option<Hit>),
    ) -> usize {
        if selected {
            self.put(0, y, &" ".repeat(self.w), REVERSE);
        }
        if let Some(hit) = hit {
            self.hit(0, y, self.w, hit);
        }
        if let Some(more) = more {
            self.put(cols.more, y, "…", style);
            self.hit(cols.more - 1, y, self.w, more);
        }
        if let Some((label, hit)) = action {
            self.put(cols.action, y, label, style.patch(BOLD));
            self.hit(cols.action, y, cols.more - 1, hit);
        }
        cols.action.saturating_sub(2)
    }

    pub fn button(&mut self, x: usize, y: usize, button: &Button<'_>) -> usize {
        self.button_to(x, y, self.w, button)
    }

    fn button_to(&mut self, x: usize, y: usize, right: usize, button: &Button<'_>) -> usize {
        let room = right
            .min(self.w)
            .saturating_sub(x + button.key.width() + if button.strong { 3 } else { 1 });
        let clipped;
        let text = if button.text.width() > room {
            clipped = format!("{}…", prefix(button.text, room.saturating_sub(1)));
            &clipped
        } else {
            button.text
        };
        if button.key.is_empty() {
            return self.put(x, y, &format!(" {text}"), DIM);
        }
        let end = if button.strong {
            let mid = self.put(x, y, &format!(" {} ", button.key), REVERSE.patch(BOLD));
            self.put(mid, y, &format!("{text} "), REVERSE)
        } else {
            let mid = self.put(x, y, button.key, BOLD);
            self.put(mid, y, &format!(" {text}"), DIM)
        };
        let hit = if let Some(hit) = button.hit {
            hit.clone()
        } else if button.key == "Ctrl+Enter" {
            Hit::Command(super::commands::Target::Run)
        } else {
            Hit::Key(button.code())
        };
        self.hit(x, y, end, hit);
        end
    }

    pub fn buttons(&mut self, left: usize, y: usize, right: usize, buttons: &[Button<'_>]) {
        for (i, row) in button_rows(buttons, right.saturating_sub(left)).enumerate() {
            let mut x = left;
            for button in row {
                x = self.button_to(x, y + i, right, button) + 3;
            }
        }
    }
}

fn space(c: char) -> bool {
    c == '\u{200b}' || c.is_whitespace() && !matches!(c, '\u{a0}' | '\u{202f}' | '\u{2007}')
}

pub(super) fn wrap(text: &str, width: usize) -> Vec<String> {
    wrapped(text, width)
        .into_iter()
        .map(|(_, s)| s.replace('\u{200b}', ""))
        .collect()
}

pub(super) fn wrapped(text: &str, width: usize) -> Vec<(usize, &str)> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for mut rest in text.split('\n') {
        let end_of_line = offset + rest.len();
        while !rest.is_empty() {
            let end = prefix(rest, width).len();
            if end == 0 || end == rest.len() {
                break;
            }
            let mut cut = if rest[end..].starts_with(space) {
                end
            } else {
                rest[..end].rfind(space).filter(|&i| i > 0).unwrap_or(end)
            };
            while rest[cut..]
                .trim_start_matches(space)
                .starts_with(|c| ".,)]}，。？！、：；）》〕〉】」』！？…％".contains(c))
            {
                let Some((prior, _)) = rest[..cut]
                    .trim_end_matches(space)
                    .grapheme_indices(true)
                    .next_back()
                else {
                    break;
                };
                if prior == 0 {
                    break;
                }
                cut = prior;
            }
            lines.push((offset, rest[..cut].trim_end_matches(space)));
            rest = rest[cut..].trim_start_matches(space);
            offset = end_of_line - rest.len();
        }
        lines.push((offset, rest));
        offset = end_of_line + 1;
    }
    lines
}

#[test]
fn wrapping_honours_word_joiners_and_closing_marks() {
    assert_eq!(wrap("ab cd ef", 6), ["ab", "cd ef"]);
    assert_eq!(wrap("ab cd ef", 6), ["ab", "cd ef"]);
    assert_eq!(wrap("ab cd ef", 6), ["ab", "cd ef"]);
    assert_eq!(wrap("abc\u{200B}def", 4), ["abc", "def"]);
    assert_eq!(wrap("中文。", 4), ["中", "文。"]);
    assert_eq!(wrap("中文\u{200b}。", 4), ["中", "文。"]);
}

#[test]
fn a_long_button_leaves_the_panel_border_in_place() {
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 1));
    let mut screen = Screen {
        buf: &mut buf,
        w: 40,
        h: 1,
        colors: Colors::Plain,
        left: 0,
        sample: None,
        pictures: None,
        cursor: None,
        hits: Vec::new(),
    };
    screen.put(24, 0, "│", DIM);
    screen.buttons(4, 0, 24, &[Button::enter("Turn on and open a terminal")]);
    assert_eq!(screen.buf[(24, 0)].symbol(), "│");
    assert_eq!(screen.buf[(22, 0)].symbol(), "…");
    assert_eq!(screen.hits[0].0.right(), 24);
}
