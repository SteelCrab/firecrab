use std::io;
use std::time::{Duration, Instant};

use crate::wire::{FRAME, MAX, Packet};

pub type Point = (u16, u16);
pub const DEFAULT: Point = (1280, 800);

pub fn size((w, h): Point) -> bool {
    (1..=1920).contains(&w) && (1..=1200).contains(&h)
}

pub fn scaled((w, h): Point) -> Point {
    let (w, h) = (u32::from(w), u32::from(h));
    let d = (w * 800).max(h * 1280).max(1280 * 800);
    (
        ((w * 1280 * 800) / d).max(1) as u16,
        ((h * 1280 * 800) / d).max(1) as u16,
    )
}

#[derive(Clone)]
pub struct Picture {
    pub size: Point,
    pub pixels: Vec<u8>,
}

impl Picture {
    fn line(&self, x: u16, y: u16, w: u16) -> &[u8] {
        let start = (usize::from(y) * usize::from(self.size.0) + usize::from(x)) * 4;
        &self.pixels[start..start + usize::from(w) * 4]
    }

    pub fn png(&self) -> io::Result<String> {
        let (w, h) = scaled(self.size);
        let mut rgb = Vec::with_capacity(usize::from(w) * usize::from(h) * 3);
        for y in 0..h {
            let src_y = (u32::from(y) * u32::from(self.size.1) / u32::from(h)) as u16;
            let line = self.line(0, src_y, self.size.0);
            for x in 0..w {
                let p = usize::from(x) * usize::from(self.size.0) / usize::from(w) * 4;
                rgb.extend_from_slice(&[line[p + 2], line[p + 1], line[p]]);
            }
        }
        let mut bytes = Vec::new();
        let mut out = png::Encoder::new(&mut bytes, w.into(), h.into());
        out.set_color(png::ColorType::Rgb);
        out.set_compression(png::Compression::Fast);
        out.write_header()?.write_image_data(&rgb)?;
        Ok(base64(&bytes))
    }

    fn rect(&self, out: &mut Vec<u8>, (x, y, w, h): (u16, u16, u16, u16)) {
        let mut block = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for row in y..y + h {
            block.extend_from_slice(self.line(x, row, w));
        }
        for n in [x, y, w, h] {
            out.extend_from_slice(&n.to_le_bytes());
        }
        let compressed = lz4_flex::block::compress(&block);
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&compressed);
    }

    fn frame(&self, id: u64, previous: Option<&Self>) -> Option<Vec<Packet>> {
        let (w, h) = self.size;
        let mut changed = Vec::new();
        let mut area = 0;
        let before = previous.filter(|p| p.size == self.size);
        if let Some(prev) = before {
            for y in (0..h).step_by(64) {
                for x in (0..w).step_by(64) {
                    let (tw, th) = ((w - x).min(64), (h - y).min(64));
                    if (y..y + th).any(|row| self.line(x, row, tw) != prev.line(x, row, tw)) {
                        changed.push((x, y, tw, th));
                        area += u32::from(tw) * u32::from(th);
                    }
                }
            }
            if changed.is_empty() {
                return None;
            }
        }
        let full = before.is_none() || area * 5 > u32::from(w) * u32::from(h) * 3;
        let mut body = id.to_le_bytes().to_vec();
        body.push(full as u8);
        if full {
            self.rect(&mut body, (0, 0, w, h));
        } else {
            for rect in changed {
                self.rect(&mut body, rect);
            }
        }
        // Incompressible 1920x1200 pixels can exceed one packet.
        let mut packets = vec![];
        if body.len() >= MAX {
            let tail = body.split_off(MAX - 1);
            packets.push(Packet(FRAME | 0x80, body));
            body = tail;
        }
        packets.push(Packet(FRAME, body));
        Some(packets)
    }
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for triple in bytes.chunks(3) {
        let mut bits = [0; 4];
        bits[1..=triple.len()].copy_from_slice(triple);
        let n = u32::from_be_bytes(bits);
        for i in 0..4 {
            out.push(if i > triple.len() {
                '='
            } else {
                TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char
            });
        }
    }
    out
}

#[derive(Default)]
pub struct Feed {
    pub watching: bool,
    sent: u64,
    outstanding: Vec<u64>,
    last: Option<Instant>,
    previous: Option<Picture>,
}

impl Feed {
    pub fn watch(&mut self, on: bool) {
        if !on {
            self.previous = None;
        }
        self.watching = on;
    }

    pub fn ack(&mut self, id: u64) {
        self.outstanding.retain(|n| *n != id);
    }

    pub fn ready(&self, now: Instant) -> bool {
        self.watching
            && self.outstanding.len() < 2
            && self
                .last
                .is_none_or(|t| now.duration_since(t) >= Duration::from_nanos(33_333_334))
    }

    pub fn send(&mut self, now: Instant, picture: Picture) -> Option<Vec<Packet>> {
        if !self.ready(now) {
            return None;
        }
        let id = self.sent + 1;
        let frames = picture.frame(id, self.previous.as_ref())?;
        self.outstanding.push(id);
        self.sent = id;
        self.last = Some(now);
        self.previous = Some(picture);
        Some(frames)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(n: usize) -> Picture {
        let mut pixels = vec![0; 128 * 128 * 4];
        pixels[..n].fill(1);
        Picture {
            size: (128, 128),
            pixels,
        }
    }

    #[test]
    fn frames_stop_when_hidden_unchanged_or_two_are_in_flight() {
        let mut feed = Feed::default();
        let mut t = Instant::now();
        assert!(feed.send(t, picture(0)).is_none());
        feed.watch(true);
        assert_eq!(feed.send(t, picture(0)).unwrap()[0].1[8], 1);
        assert!(feed.send(t, picture(1)).is_none());
        t += Duration::from_millis(34);
        assert!(feed.send(t, picture(0)).is_none());
        let delta = feed.send(t, picture(1)).unwrap();
        assert_eq!(&delta[0].1[8..17], &[0, 0, 0, 0, 0, 64, 0, 64, 0]);
        t += Duration::from_millis(34);
        assert!(feed.send(t, picture(2)).is_none());
        feed.ack(42);
        assert!(!feed.ready(t));
        feed.ack(1);
        assert_eq!(feed.send(t, picture(128 * 128 * 4)).unwrap()[0].1[8], 1);
        feed.watch(false);
        assert!(!feed.ready(t));
    }

    #[test]
    fn screenshots_fit_and_stay_in_proportion() {
        assert_eq!(scaled((1920, 1200)), DEFAULT);
        assert_eq!(scaled((1920, 1080)), (1280, 720));
        assert_eq!(scaled((800, 1200)), (533, 800));
        assert!(picture(0).png().unwrap().starts_with("iVBORw0KGgo"));
        assert_eq!(base64(b"a"), "YQ==");
        assert_eq!(base64(b"ab"), "YWI=");
    }
}
