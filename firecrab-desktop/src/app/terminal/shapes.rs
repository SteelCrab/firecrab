//! Lines and blocks drawn as shapes, so that frames meet across cells without gaps.
use podbag_ui::ui::Ui;
use podbag_ui::{Color, Rect};

/// The arms of U+2500–257F, four digits each: up, right, down, left. 1 light, 2 heavy,
/// 3 double. Dashes and diagonals are `....`.
const ARMS: &[u8] = b"\
0101 0202 1010 2020 .... .... .... .... .... .... .... .... 0110 0210 0120 0220 \
0011 0012 0021 0022 1100 1200 2100 2200 1001 1002 2001 2002 1110 1210 2110 1120 \
2120 2210 1220 2220 1011 1012 2011 1021 2021 2012 1022 2022 0111 0112 0211 0212 \
0121 0122 0221 0222 1101 1102 1201 1202 2101 2102 2201 2202 1111 1112 1211 1212 \
2111 1121 2121 2112 2211 1122 1221 2212 1222 2122 2221 2222 .... .... .... .... \
0303 3030 0310 0130 0330 0013 0031 0033 1300 3100 3300 1003 3001 3003 1310 3130 \
3330 1013 3031 3033 0313 0131 0333 1303 3101 3303 1313 3131 3333 0110 0011 1001 \
1100 .... .... .... 0001 1000 0100 0010 0002 2000 0200 0020 0201 1020 0102 2010 ";

/// Drawn here rather than with the font.
pub(super) fn drawn(c: char) -> bool {
    shape(c).is_some()
}

enum Shape {
    Arms([u8; 4]),
    Arc([u8; 4]),
    /// Horizontal, heavy, parts.
    Dashes(bool, bool, u8),
    Block(char),
}

fn shape(c: char) -> Option<Shape> {
    let n = c as u32;
    // In both runs: horizontal light, horizontal heavy, vertical light, vertical heavy.
    let dash = |i: u32, parts| Shape::Dashes(i % 4 < 2, i % 2 == 1, parts);
    Some(match n {
        0x2504..=0x250b => dash(n - 0x2504, if n < 0x2508 { 3 } else { 4 }),
        0x254c..=0x254f => dash(n - 0x254c, 2),
        0x2500..=0x257f => {
            let i = (n - 0x2500) as usize * 5;
            let digits = ARMS.get(i..i + 4)?;
            if digits[0] == b'.' {
                return None;
            }
            let arms = [0, 1, 2, 3].map(|k| digits[k] - b'0');
            if (0x256d..=0x2570).contains(&n) {
                Shape::Arc(arms)
            } else {
                Shape::Arms(arms)
            }
        }
        0x2580..=0x259f => Shape::Block(c),
        _ => return None,
    })
}

/// Draws `c` on `cell`, whose edges are on whole pixels of the screen.
pub(super) fn draw(ui: &mut Ui, c: char, cell: Rect, ink: Color, scale: f32) {
    let Some(shape) = shape(c) else {
        return;
    };
    let px = |v: f32| (v * scale).round() / scale;
    let light = px((cell.w / 8.).max(1.)).max(1. / scale);
    let pen = Pen {
        cell,
        light,
        heavy: px(light * 2.),
        x: px(cell.x + cell.w / 2. - light / 2.) + light / 2.,
        y: px(cell.y + cell.h / 2. - light / 2.) + light / 2.,
        ink,
    };
    match shape {
        Shape::Arms(arms) => pen.arms(ui, arms),
        Shape::Arc(arms) => pen.arc(ui, arms),
        Shape::Dashes(horizontal, heavy, parts) => pen.dashes(ui, horizontal, heavy, parts, px),
        Shape::Block(c) => block(ui, c, cell, ink, px),
    }
}

struct Pen {
    cell: Rect,
    light: f32,
    heavy: f32,
    /// The middle of the cell.
    x: f32,
    y: f32,
    ink: Color,
}

impl Pen {
    fn width(&self, arm: u8) -> f32 {
        match arm {
            1 | 3 => self.light,
            2 => self.heavy,
            _ => 0.,
        }
    }

    fn line(&self, ui: &mut Ui, (x0, y0): (f32, f32), (x1, y1): (f32, f32)) {
        if x1 > x0 && y1 > y0 {
            ui.p.fill(Rect::new(x0, y0, x1 - x0, y1 - y0), self.ink);
        }
    }

    /// From the middle to the edges. Double lines are one light width apart.
    fn arms(&self, ui: &mut Ui, [up, right, down, left]: [u8; 4]) {
        let (x, y, c) = (self.x, self.y, self.cell);
        let g = self.light;
        let half = self.light / 2.;
        // How far a single arm goes past the middle: over the lines across it.
        let across = |a: u8, b: u8, one: bool| -> f32 {
            if a == 3 || b == 3 {
                if a == 3 && b == 3 && one {
                    -g + half
                } else {
                    g + half
                }
            } else {
                self.width(a).max(self.width(b)) / 2.
            }
        };
        let v = across(left, right, (up == 0) != (down == 0));
        let h = across(up, down, (left == 0) != (right == 0));
        for (arm, first) in [(up, true), (down, false)] {
            let w = self.width(arm) / 2.;
            match arm {
                1 | 2 if first => self.line(ui, (x - w, c.y), (x + w, y + v)),
                1 | 2 => self.line(ui, (x - w, y - v), (x + w, c.bottom())),
                _ => (),
            }
        }
        for (arm, first) in [(left, true), (right, false)] {
            let w = self.width(arm) / 2.;
            match arm {
                1 | 2 if first => self.line(ui, (c.x, y - w), (x + h, y + w)),
                1 | 2 => self.line(ui, (x - h, y - w), (c.right(), y + w)),
                _ => (),
            }
        }
        // A double line stops at the double line across it on its side, or goes on to the far
        // one; across single lines it goes to their middle.
        let reach = |near: u8, a: u8, b: u8| -> f32 {
            match (near, a == 3 || b == 3) {
                (3, true) => -g + half,
                (_, true) => g + half,
                _ => self.width(a).max(self.width(b)) / 2.,
            }
        };
        for (arm, first) in [(up, true), (down, false)] {
            if arm != 3 {
                continue;
            }
            for (side, near) in [(-g, left), (g, right)] {
                let r = reach(near, left, right);
                let (a, b) = if first {
                    (c.y, y + r)
                } else {
                    (y - r, c.bottom())
                };
                self.line(ui, (x + side - half, a), (x + side + half, b));
            }
        }
        for (arm, first) in [(left, true), (right, false)] {
            if arm != 3 {
                continue;
            }
            for (side, near) in [(-g, up), (g, down)] {
                let r = reach(near, up, down);
                let (a, b) = if first {
                    (c.x, x + r)
                } else {
                    (x - r, c.right())
                };
                self.line(ui, (a, y + side - half), (b, y + side + half));
            }
        }
    }

    /// A quarter of a rounded frame, cut to the cell.
    fn arc(&self, ui: &mut Ui, [up, right, _, left]: [u8; 4]) {
        let (c, half) = (self.cell, self.light / 2.);
        let w = (self.x - c.x).min(c.right() - self.x);
        let h = (self.y - c.y).min(c.bottom() - self.y);
        let left_side = left != 0 && right == 0;
        let top_side = up != 0;
        let x = if left_side {
            self.x + half - 2. * c.w
        } else {
            self.x - half
        };
        let y = if top_side {
            self.y + half - 2. * c.h
        } else {
            self.y - half
        };
        let frame = Rect::new(x, y, 2. * c.w, 2. * c.h);
        let ink = self.ink;
        let line = self.light;
        ui.clip(c, |ui| {
            ui.p.bordered(frame, w.min(h), Color::TRANSPARENT, line, ink);
        });
    }

    fn dashes(
        &self,
        ui: &mut Ui,
        horizontal: bool,
        heavy: bool,
        parts: u8,
        px: impl Fn(f32) -> f32,
    ) {
        let c = self.cell;
        let w = if heavy { self.heavy } else { self.light } / 2.;
        let length = if horizontal { c.w } else { c.h };
        let step = length / f32::from(parts);
        for i in 0..parts {
            let a = px(step * f32::from(i) + step / 4.);
            let b = px(step * f32::from(i + 1) - step / 4.);
            if horizontal {
                self.line(ui, (c.x + a, self.y - w), (c.x + b, self.y + w));
            } else {
                self.line(ui, (self.x - w, c.y + a), (self.x + w, c.y + b));
            }
        }
    }
}

fn block(ui: &mut Ui, c: char, cell: Rect, ink: Color, px: impl Fn(f32) -> f32) {
    let (x0, y0, x1, y1) = (cell.x, cell.y, cell.right(), cell.bottom());
    let (mx, my) = (px(x0 + cell.w / 2.), px(y0 + cell.h / 2.));
    let eighth = |n: u32, of: f32| px(of * n as f32 / 8.);
    let mut fill = |a: f32, b: f32, c: f32, d: f32, color: Color| {
        if c > a && d > b {
            ui.p.fill(Rect::new(a, b, c - a, d - b), color);
        }
    };
    let n = c as u32;
    match n {
        0x2580 => fill(x0, y0, x1, my, ink),
        0x2581..=0x2588 => fill(x0, y1 - eighth(n - 0x2580, cell.h), x1, y1, ink),
        0x2589..=0x258f => fill(x0, y0, x0 + eighth(0x2590 - n, cell.w), y1, ink),
        0x2590 => fill(mx, y0, x1, y1, ink),
        0x2591..=0x2593 => fill(x0, y0, x1, y1, ink.with_alpha((n - 0x2590) as f32 / 4.)),
        0x2594 => fill(x0, y0, x1, y0 + eighth(1, cell.h), ink),
        0x2595 => fill(x1 - eighth(1, cell.w), y0, x1, y1, ink),
        _ => {
            const QUARTERS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let bits = QUARTERS[(n - 0x2596) as usize];
            let parts = [
                (x0, y0, mx, my),
                (mx, y0, x1, my),
                (x0, my, mx, y1),
                (mx, my, x1, y1),
            ];
            for (i, (a, b, c, d)) in parts.into_iter().enumerate() {
                if bits & (1 << i) != 0 {
                    fill(a, b, c, d, ink);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_and_block_has_a_shape_but_the_diagonals() {
        for n in 0x2500..=0x259f_u32 {
            let c = char::from_u32(n).unwrap();
            assert_eq!(drawn(c), !(0x2571..=0x2573).contains(&n), "{c}");
        }
        assert!(matches!(shape('┼'), Some(Shape::Arms([1, 1, 1, 1]))));
        assert!(matches!(shape('╔'), Some(Shape::Arms([0, 3, 3, 0]))));
        assert!(matches!(shape('╰'), Some(Shape::Arc([1, 1, 0, 0]))));
        assert!(matches!(shape('┿'), Some(Shape::Arms([1, 2, 1, 2]))));
        assert!(matches!(shape('┄'), Some(Shape::Dashes(true, false, 3))));
        assert!(matches!(shape('╏'), Some(Shape::Dashes(false, true, 2))));
        assert!(!drawn('a'));
    }
}
