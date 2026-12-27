//! A complete frame is checked before it can replace any visible pixel.
use std::io;
use std::sync::Arc;

use super::{Point, bad};

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

pub struct Picture {
    pub w: u16,
    pub h: u16,
    pub bgrx: Arc<[u8]>,
    pub changed: Vec<Rect>,
}

impl Picture {
    pub(super) fn blank((w, h): Point) -> Self {
        Self {
            w,
            h,
            bgrx: Arc::from(vec![0; usize::from(w) * usize::from(h) * 4]),
            changed: vec![],
        }
    }

    pub(super) fn view(&mut self) -> Self {
        Self {
            w: self.w,
            h: self.h,
            bgrx: self.bgrx.clone(),
            changed: std::mem::take(&mut self.changed),
        }
    }

    pub(super) fn all(&mut self) {
        self.changed.clear();
        self.changed.push(Rect {
            x: 0,
            y: 0,
            w: self.w,
            h: self.h,
        });
    }

    pub(super) fn apply(&mut self, frame: Frame) {
        if frame.full {
            self.all();
        }
        let pixels = Arc::make_mut(&mut self.bgrx);
        for (r, patch) in frame.rects {
            let stride = usize::from(self.w) * 4;
            let at = usize::from(r.y) * stride + usize::from(r.x) * 4;
            for (row, line) in patch.chunks_exact(usize::from(r.w) * 4).enumerate() {
                let start = at + row * stride;
                pixels[start..start + line.len()].copy_from_slice(line);
            }
            if !frame.full && !self.changed.contains(&r) {
                self.changed.push(r);
            }
        }
        if self.changed.len() > 600 {
            self.all();
        }
    }
}

pub(super) struct Frame {
    pub id: u64,
    full: bool,
    rects: Vec<(Rect, Vec<u8>)>,
}

fn take<const N: usize>(data: &mut &[u8]) -> io::Result<[u8; N]> {
    data.split_off(..N)
        .ok_or_else(bad)?
        .try_into()
        .map_err(|_| bad())
}

fn word(data: &mut &[u8]) -> io::Result<u16> {
    Ok(u16::from_le_bytes(take(data)?))
}

impl Frame {
    pub fn read(mut data: &[u8], (w, h): Point, previous: u64) -> io::Result<Self> {
        let id = u64::from_le_bytes(take(&mut data)?);
        let full = match data.split_off_first() {
            Some(1) => true,
            Some(0) if previous > 0 => false,
            _ => return Err(bad()),
        };
        if id <= previous {
            return Err(bad());
        }
        let mut left = usize::from(w) * usize::from(h) * 4;
        let mut rects = vec![];
        while !data.is_empty() {
            let r = Rect {
                x: word(&mut data)?,
                y: word(&mut data)?,
                w: word(&mut data)?,
                h: word(&mut data)?,
            };
            if r.w == 0
                || r.h == 0
                || r.w > w
                || r.h > h
                || r.x > w - r.w
                || r.y > h - r.h
                || (full && (r.w != w || r.h != h))
                || rects.len() >= 600
            {
                return Err(bad());
            }
            let n = u32::from_le_bytes(take(&mut data)?) as usize;
            let bytes = usize::from(r.w) * usize::from(r.h) * 4;
            left = left.checked_sub(bytes).ok_or_else(bad)?;
            if n == 0 || n > lz4_flex::block::get_maximum_output_size(bytes) {
                return Err(bad());
            }
            let compressed = data.split_off(..n).ok_or_else(bad)?;
            let mut patch = vec![0; bytes];
            if lz4_flex::block::decompress_into(compressed, &mut patch).map_err(|_| bad())? != bytes
            {
                return Err(bad());
            }
            rects.push((r, patch));
        }
        if rects.is_empty() {
            return Err(bad());
        }
        Ok(Self { id, full, rects })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet(id: u64, full: bool, rect: [u16; 4], bytes: &[u8]) -> Vec<u8> {
        let mut p = id.to_le_bytes().to_vec();
        p.push(full as u8);
        for n in rect {
            p.extend_from_slice(&n.to_le_bytes());
        }
        let data = lz4_flex::block::compress(bytes);
        p.extend_from_slice(&(data.len() as u32).to_le_bytes());
        p.extend_from_slice(&data);
        p
    }

    #[test]
    fn only_changes_since_the_last_view_are_reported() {
        let mut image = Picture::blank((8, 6));
        let p = packet(1, true, [0, 0, 8, 6], &[1; 192]);
        image.apply(Frame::read(&p, (8, 6), 0).unwrap());
        let before = image.view();
        assert_eq!(before.changed.len(), 1);
        assert!(image.view().changed.is_empty());
        for x in 1..=2 {
            let p = packet(u64::from(x) + 1, false, [x, 1, 1, 1], &[9; 4]);
            image.apply(Frame::read(&p, (8, 6), x.into()).unwrap());
        }
        let after = image.view();
        assert_eq!(after.changed.len(), 2);
        assert_eq!(&after.bgrx[36..44], &[9; 8]);
        assert_eq!(&before.bgrx[36..44], &[1; 8]);
    }

    #[test]
    fn truncated_blocks_oversized_rectangles_and_wrong_pixel_counts_are_rejected() {
        let p = packet(2, true, [0, 0, 2, 2], &[0; 16]);
        for cut in 0..p.len() {
            assert!(Frame::read(&p[..cut], (2, 2), 1).is_err());
        }
        for (r, n) in [
            ([65535, 0, 2, 2], 16),
            ([0, 0, 2, 2], 15),
            ([0, 0, 2, 2], 17),
            ([0, 0, 0, 1], 0),
            ([0, 0, 65535, 65535], 16),
        ] {
            assert!(Frame::read(&packet(2, false, r, &vec![0; n]), (2, 2), 1).is_err());
        }
        assert!(Frame::read(&p, (2, 2), 2).is_err());
        assert!(Frame::read(&packet(1, false, [0, 0, 1, 1], &[0; 4]), (2, 2), 0).is_err());
        let mut bad = p;
        bad[17..21].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Frame::read(&bad, (2, 2), 1).is_err());
    }
}
