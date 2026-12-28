use std::io::{self, Write};
use std::num::NonZeroU16;

use base64::{Engine, engine::general_purpose::STANDARD};
use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::Color;

use super::image::Picture;

// Indexed colours name the built-ins. Personal pictures use the 24-bit id space.
fn number(picture: &Picture, index: usize) -> u32 {
    if picture.id() == 0 {
        256 + index as u32
    } else {
        u32::from(picture.id())
    }
}

pub(super) fn send(output: &mut impl Write, picture: &Picture, index: usize) -> io::Result<()> {
    let id = number(picture, index);
    let (cols, rows) = picture.cells();
    let data = STANDARD.encode(picture.png());
    let mut parts = data.as_bytes().chunks(4096).peekable();
    write!(output, "\x1b_Ga=t,q=2,f=100,i={id},")?;
    while let Some(part) = parts.next() {
        let more = parts.peek().is_some();
        write!(output, "m={};", u8::from(more))?;
        output.write_all(part)?;
        output.write_all(b"\x1b\\")?;
        if more {
            output.write_all(b"\x1b_Gq=2,")?;
        }
    }
    write!(output, "\x1b_Ga=p,U=1,q=2,i={id},c={cols},r={rows}\x1b\\")
}

const MARKS: [char; 24] = [
    '\u{305}', '\u{30d}', '\u{30e}', '\u{310}', '\u{312}', '\u{33d}', '\u{33e}', '\u{33f}',
    '\u{346}', '\u{34a}', '\u{34b}', '\u{34c}', '\u{350}', '\u{351}', '\u{352}', '\u{357}',
    '\u{35b}', '\u{363}', '\u{364}', '\u{365}', '\u{366}', '\u{367}', '\u{368}', '\u{369}',
];

pub(super) fn draw(buf: &mut Buffer, area: Rect, picture: &Picture, index: usize) {
    let [_, r, g, b] = number(picture, index).to_be_bytes();
    let color = if picture.id() == 0 {
        Color::Rgb(r, g, b)
    } else {
        Color::Indexed(b)
    };
    for (y, row) in area.rows().enumerate() {
        for (x, pos) in row.positions().enumerate() {
            // A partial repaint may start at any cell.
            buf[pos]
                .set_symbol(&format!("\u{10eeee}{}{}", MARKS[y], MARKS[x]))
                .set_fg(color)
                .set_diff_option(CellDiffOption::ForcedWidth(NonZeroU16::MIN));
        }
    }
}
