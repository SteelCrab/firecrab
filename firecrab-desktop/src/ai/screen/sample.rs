//! The page and its pointer play independently, as in the live stream.
use super::{Holder, Picture, Pointer, View, Words};
use std::sync::Arc;

const WIDTH: usize = 800;
const HEIGHT: usize = 560;
const INK: u32 = 0x1c1c20;
const SUB: u32 = 0x6a6a73;
const WHITE: u32 = 0xffffff;
const LETTERS: &str = " .:@/0123456789FirefoxlcahstgnupwmdSPEWRODv•×로그인이메일비밀번호,T테스트님안녕하세요최근주문건러닝화옷b물병J방금함월";
const GLYPHS: &[u8] = include_bytes!("letters.bin");

struct Page(Vec<u8>);

impl Page {
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, r: usize, color: u32) {
        let pixel = (color | 0xff000000).to_le_bytes();
        for row in 0..h {
            let dy = r.saturating_sub(row.min(h - 1 - row));
            let margin = r - (r * r - dy * dy).isqrt();
            let left = ((row + y) * WIDTH + x + margin) * 4;
            let right = left + (w - 2 * margin) * 4;
            self.0[left..right].as_chunks_mut::<4>().0.fill(pixel);
        }
    }

    fn text(
        &mut self,
        mut x: usize,
        y: usize,
        s: &str,
        size: usize,
        color: u32,
        center: bool,
    ) -> usize {
        let glyph = |ch| {
            let i = LETTERS.chars().position(|c| c == ch).unwrap_or(0) * 1281;
            &GLYPHS[i..i + 1281]
        };
        let width = |ch| (usize::from(glyph(ch)[0]) * size + 12) / 24;
        if center {
            x = x.saturating_sub(s.chars().map(width).sum::<usize>() / 2);
        }
        let rgb = color.to_le_bytes();
        for ch in s.chars() {
            let mask = glyph(ch);
            for dy in 0..(40 * size / 24).min(HEIGHT.saturating_sub(y)) {
                for dx in 0..(32 * size / 24).min(WIDTH.saturating_sub(x)) {
                    let alpha = u16::from(mask[1 + (dy * 24 / size) * 32 + dx * 24 / size]);
                    if alpha == 0 {
                        continue;
                    }
                    let at = ((y + dy) * WIDTH + x + dx) * 4;
                    for (dst, src) in self.0[at..at + 3].iter_mut().zip(rgb) {
                        *dst = ((u16::from(*dst) * (255 - alpha) + u16::from(src) * alpha) / 255)
                            as u8;
                    }
                }
            }
            x += width(ch);
        }
        x
    }

    fn field(&mut self, y: usize, label: &str, value: &str, focus: bool) {
        self.text(200, y, label, 21, SUB, false);
        let (border, color) = if focus { (3, INK) } else { (2, 0xcfcfd6) };
        self.rect(200, y + 32, 400, 52, 12, color);
        self.rect(
            200 + border,
            y + 32 + border,
            400 - 2 * border,
            52 - 2 * border,
            12 - border,
            WHITE,
        );
        let end = self.text(218, y + 44, value, 24, INK, false);
        if focus {
            self.rect(end + 2, y + 42, 2, 30, 0, INK);
        }
    }
}

fn move_to(i: u8, start: u8, end: u8, from: u16, to: u16) -> u16 {
    let n = u16::from(i.clamp(start, end) - start);
    let len = u16::from(end - start);
    (from * (len - n) + to * n) / len
}

pub fn draw(i: u8, words: Words) -> View {
    let mut page = Page(vec![0; WIDTH * HEIGHT * 4]);
    page.rect(0, 0, WIDTH, HEIGHT, 0, 0x3a4957);
    page.rect(0, 0, WIDTH, 40, 0, 0x101114);
    page.text(20, 7, "Firefox", 21, WHITE, false);
    let date = words.fill("screen.sample.day", &[("day", "27")]);
    page.text(400, 7, &format!("{date}  00:24"), 21, WHITE, true);
    page.rect(720, 9, 22, 22, 11, WHITE);
    page.rect(722, 11, 18, 18, 9, 0x101114);
    page.rect(724, 19, 14, 2, 0, WHITE);
    page.rect(730, 11, 2, 18, 0, WHITE);
    page.rect(758, 10, 20, 20, 3, WHITE);
    page.rect(760, 12, 16, 16, 2, 0x101114);
    page.rect(764, 16, 8, 8, 1, WHITE);
    for i in [0, 5, 10] {
        page.rect(763 + i, 7, 2, 4, 0, WHITE);
        page.rect(763 + i, 29, 2, 4, 0, WHITE);
    }
    page.rect(44, 70, 712, 468, 16, 0x303b48);
    page.rect(44, 64, 712, 468, 16, WHITE);
    page.rect(44, 64, 712, 56, 16, 0xe9e9ec);
    page.rect(44, 90, 712, 30, 0, 0xe9e9ec);
    page.rect(64, 73, 630, 38, 12, WHITE);
    page.text(713, 76, "×", 24, SUB, false);
    let signed_in = i >= 37;
    let address = if signed_in {
        "localhost:3000/account"
    } else {
        "localhost:3000/login"
    };
    page.text(82, 79, address, 21, SUB, false);
    if signed_in {
        page.text(90, 162, words.t("screen.sample.welcome"), 30, INK, false);
        page.text(90, 212, words.t("screen.sample.orders"), 23, SUB, false);
        let orders = [
            ("screen.sample.shoes", "24"),
            ("screen.sample.coat", "19"),
            ("screen.sample.bottle", "2"),
        ];
        for (row, (name, day)) in orders.into_iter().enumerate() {
            let y = 258 + row * 62;
            page.rect(90, y, 620, 2, 0, 0xe6e6ea);
            page.text(90, y + 14, words.t(name), 24, INK, false);
            let label = words.fill("screen.sample.day", &[("day", day)]);
            page.text(648, y + 14, &label, 22, SUB, true);
        }
        page.text(90, 458, words.t("screen.sample.now"), 22, SUB, false);
    } else {
        let title = words.t("screen.sample.sign_in");
        page.text(200, 148, title, 32, INK, false);
        let email = "test@shop.dev";
        let n = usize::from(i.saturating_sub(8).min(9)) * email.len() / 9;
        page.field(
            210,
            words.t("screen.sample.email"),
            &email[..n],
            (7..19).contains(&i),
        );
        let dots = "•".repeat(usize::from(i.saturating_sub(21).min(7)) * 9 / 7);
        page.field(
            302,
            words.t("screen.sample.pass"),
            &dots,
            (20..30).contains(&i),
        );
        page.rect(
            200,
            408,
            400,
            60,
            14,
            if (34..=35).contains(&i) {
                0x45454d
            } else {
                INK
            },
        );
        page.text(400, 423, title, 24, WHITE, true);
    }
    let (x, y) = match i {
        0..=16 => (move_to(i, 1, 6, 624, 472), move_to(i, 1, 6, 464, 266)),
        17..=27 => (move_to(i, 17, 20, 472, 456), move_to(i, 17, 20, 266, 358)),
        _ => (move_to(i, 28, 32, 456, 416), move_to(i, 28, 32, 358, 438)),
    };
    let mut picture = Picture {
        w: WIDTH as u16,
        h: HEIGHT as u16,
        bgrx: Arc::from(page.0),
        changed: vec![],
    };
    picture.all();
    View::On {
        picture,
        holder: Holder::Agent,
        title: address.into(),
        pointer: Some(Pointer {
            x,
            y,
            who: Holder::Agent,
            pressed: matches!(i, 6 | 20 | 34),
        }),
    }
}

pub fn sized(i: u8, words: Words, size: Option<super::Point>) -> View {
    let mut view = draw(i, words);
    let Some((w, h)) = size else {
        return view;
    };
    let View::On {
        picture, pointer, ..
    } = &mut view
    else {
        return view;
    };
    let scale = (f32::from(w) / WIDTH as f32).min(f32::from(h) / HEIGHT as f32);
    let ox = (usize::from(w) - (WIDTH as f32 * scale) as usize) / 2;
    let oy = (usize::from(h) - (HEIGHT as f32 * scale) as usize) / 2;
    let mut pixels = vec![0; usize::from(w) * usize::from(h) * 4];
    for y in 0..(HEIGHT as f32 * scale) as usize {
        let row = (y as f32 / scale) as usize * WIDTH;
        for x in 0..(WIDTH as f32 * scale) as usize {
            let at = ((oy + y) * usize::from(w) + ox + x) * 4;
            let src = (row + (x as f32 / scale) as usize) * 4;
            pixels[at..at + 4].copy_from_slice(&picture.bgrx[src..src + 4]);
        }
    }
    picture.w = w;
    picture.h = h;
    picture.bgrx = Arc::from(pixels);
    picture.all();
    if let Some(p) = pointer {
        p.x = (f32::from(p.x) * scale) as u16 + ox as u16;
        p.y = (f32::from(p.y) * scale) as u16 + oy as u16;
    }
    view
}
