//! The picture of a terminal: every cell on its place, so wide characters and frames line up.
use podbag_ui::ui::Ui;
use podbag_ui::{Color, Rect, TextStyle, rgb};

use super::{Grid, shapes};
use crate::terminals::{self, Frame, Span};

/// Wide characters a size up, so they weigh as much as the Latin ones: 15 px at 13.
const WIDE: f32 = 15. / 13.;

pub(super) struct Look {
    pub ink: Color,
    pub ground: Color,
    pub selection: Color,
    pub style: TextStyle,
}

impl Look {
    fn color(&self, color: terminals::Color) -> Color {
        match color {
            terminals::Color::Ink => self.ink,
            terminals::Color::Ground => self.ground,
            terminals::Color::Rgb(r, g, b) => {
                rgb(u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b))
            }
        }
    }
}

/// What lies over the cells: the cursor with or without the focus, the text being composed,
/// and the link under the pointer.
pub(super) struct Over<'a> {
    /// The program still runs.
    pub cursor: bool,
    pub focused: bool,
    pub preedit: &'a str,
    pub link: Option<&'a str>,
}

pub(super) fn picture(ui: &mut Ui, grid: &Grid, frame: &Frame, look: &Look, over: &Over) {
    for (row, cells) in frame.rows.iter().enumerate() {
        for span in &cells.spans {
            let style = span.style;
            if style.selected || style.bg != terminals::Color::Ground {
                let ground = if style.selected {
                    look.selection
                } else {
                    look.color(style.bg)
                };
                ui.p.fill(grid.cells(row as u16, span.col, span.cells), ground);
            }
        }
    }
    for (row, cells) in frame.rows.iter().enumerate() {
        for span in &cells.spans {
            text(ui, grid, row as u16, span, look);
        }
    }
    if let Some(url) = over.link {
        for link in frame.links.iter().filter(|l| l.url == url) {
            let width = link.cols.end - link.cols.start;
            let at = grid.cells(link.row, link.cols.start, width);
            ui.p.fill(underline(at, grid), look.ink);
        }
    }
    let Some(cursor) = frame.cursor.filter(|_| frame.scrolled == 0 && over.cursor) else {
        return;
    };
    if !over.preedit.is_empty() {
        preedit(ui, grid, (cursor.row, cursor.col), over.preedit, look);
        return;
    }
    if !cursor.shown {
        return;
    }
    let at = grid.cells(cursor.row, cursor.col, if cursor.wide { 2 } else { 1 });
    if !over.focused {
        ui.p.bordered(at, 0., Color::TRANSPARENT, 1., look.ink);
        return;
    }
    ui.p.fill(at, look.ink);
    let under = frame.rows.get(usize::from(cursor.row)).and_then(|cells| {
        cells.spans.iter().find_map(|span| {
            let i = cursor.col.checked_sub(span.col)?;
            if i >= span.cells {
                return None;
            }
            if span.wide {
                return Some((span.text.clone(), span.style.bold));
            }
            let c = span.text.chars().nth(usize::from(i))?;
            Some((c.to_string(), span.style.bold))
        })
    });
    if let Some((c, bold)) = under.filter(|(c, _)| !c.trim().is_empty()) {
        let style = look.style.weight(if bold { 700 } else { 400 });
        let first = c.chars().next().unwrap_or(' ');
        if shapes::drawn(first) {
            shapes::draw(ui, first, at, look.ground, grid.scale);
        } else if cursor.wide {
            wide(ui, grid, &c, at, style, look.ground);
        } else {
            centered(ui, &c, at, style, look.ground);
        }
    }
}

fn underline(at: Rect, grid: &Grid) -> Rect {
    let y = ((at.y + grid.line - 3.) * grid.scale).round() / grid.scale;
    Rect::new(at.x, y, at.w, 1.)
}

/// The text being composed, on cells like the rest: a wide character takes two.
fn preedit(ui: &mut Ui, grid: &Grid, (row, col): (u16, u16), text: &str, look: &Look) {
    let widths: Vec<u16> = text
        .chars()
        .map(|c| unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as u16)
        .collect();
    let cells = widths.iter().sum::<u16>().max(1);
    let all = grid.cells(row, col, cells);
    ui.p.fill(all, look.ground);
    let mut col = col;
    for (c, width) in text.chars().zip(widths).filter(|(_, w)| *w > 0) {
        let at = grid.cells(row, col, width);
        if width == 2 {
            wide(ui, grid, &c.to_string(), at, look.style, look.ink);
        } else {
            centered(ui, &c.to_string(), at, look.style, look.ink);
        }
        col += width;
    }
    ui.p.fill(underline(all, grid), look.ink);
}

/// Centered in its two cells and on the baseline of the Latin text, uncut: the larger size
/// may reach a little past the cells.
fn wide(ui: &mut Ui, grid: &Grid, text: &str, at: Rect, style: TextStyle, ink: Color) {
    let base = ui.text("0", style).baseline;
    let layout = ui.text(text, style.with_size(style.size * WIDE));
    let snap = |v: f32| (v * grid.scale).round() / grid.scale;
    let x = snap(at.x + (at.w - layout.width) / 2.);
    let y = snap(at.y + base - layout.baseline);
    ui.p.draw_text(&layout, x, y, ink);
}

fn centered(ui: &mut Ui, text: &str, at: Rect, style: TextStyle, ink: Color) {
    let layout = ui.text(text, style);
    let x = at.x + ((at.w - layout.width) / 2.).max(0.);
    ui.clip(at, |ui| ui.p.draw_text(&layout, x, at.y, ink));
}

fn text(ui: &mut Ui, grid: &Grid, row: u16, span: &Span, look: &Look) {
    let style = span.style;
    let mut ink = look.color(style.fg);
    if style.dim {
        ink = ink.with_alpha(0.6);
    }
    let font = look.style.weight(if style.bold { 700 } else { 400 });
    let whole = grid.cells(row, span.col, span.cells);
    if style.underline {
        ui.p.fill(underline(whole, grid), ink);
    }
    if style.strike {
        let y = ((whole.y + grid.line / 2.) * grid.scale).round() / grid.scale;
        ui.p.fill(Rect::new(whole.x, y, whole.w, 1.), ink);
    }
    if span.text.trim().is_empty() {
        return;
    }
    if span.wide {
        wide(ui, grid, &span.text, whole, font, ink);
        return;
    }
    let chars: Vec<char> = span.text.chars().collect();
    // Marks that sit on a character keep the run together, as the font joins them.
    if chars.len() != usize::from(span.cells) {
        let layout = ui.text(&span.text, font);
        ui.p.draw_text(&layout, whole.x, whole.y, ink);
        return;
    }
    let mut i = 0;
    while i < chars.len() {
        let col = span.col + i as u16;
        if shapes::drawn(chars[i]) {
            shapes::draw(ui, chars[i], grid.cells(row, col, 1), ink, grid.scale);
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !shapes::drawn(chars[i]) {
            i += 1;
        }
        let run: String = chars[start..i].iter().collect();
        let run = run.trim_end();
        if run.trim_start().is_empty() {
            continue;
        }
        let count = run.chars().count();
        let layout = ui.text(run, font);
        // A character from another font can be wider: then each goes on its own cell.
        if (layout.width - count as f32 * grid.cell).abs() < 0.5 {
            ui.p.draw_text(&layout, grid.cells(row, col, 1).x, whole.y, ink);
            continue;
        }
        for (k, c) in run.chars().enumerate().filter(|(_, c)| *c != ' ') {
            let at = grid.cells(row, col + k as u16, 1);
            centered(ui, &c.to_string(), at, font, ink);
        }
    }
}
