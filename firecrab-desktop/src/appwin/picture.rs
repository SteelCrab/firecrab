//! A changed block is shared with the reader until the next write to that block.
use std::collections::HashMap;
use std::sync::Arc;

use fc_wire::Size;

const SIDE: u16 = 128;
pub(super) const STRIDE: u32 = SIDE as u32 * 4;

#[derive(Default)]
struct Block {
    bytes: Arc<Vec<u8>>,
    dirty: Option<Area>,
}

#[derive(Clone, Copy)]
pub(super) struct Area {
    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,
}

impl Area {
    fn union(self, other: Self) -> Self {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        let w = (self.x + self.w).max(other.x + other.w) - x;
        let h = (self.y + self.h).max(other.y + other.h) - y;
        Self { x, y, w, h }
    }

    fn offset(self) -> usize {
        usize::from(self.y % SIDE) * STRIDE as usize + usize::from(self.x % SIDE) * 4
    }
}

pub(super) struct Patch {
    pub area: Area,
    bytes: Arc<Vec<u8>>,
}

impl Patch {
    pub fn data(&self) -> &[u8] {
        &self.bytes[self.area.offset()..]
    }
}

pub(super) struct Frame {
    pub id: u32,
    pub seq: u32,
    pub pixels: Size,
    pub size: Size,
    pub patches: Vec<Patch>,
}

#[derive(Default)]
pub(super) struct Picture {
    blocks: HashMap<(u16, u16), Block>,
    pixels: Size,
}

impl Picture {
    // Limits::check has already checked both the byte count and the far edges.
    pub fn write(&mut self, rect: Area, bgra: &[u8]) {
        let right = rect.x + rect.w;
        let bottom = rect.y + rect.h;
        let mut y = rect.y;
        while y < bottom {
            let h = (SIDE - y % SIDE).min(bottom - y);
            let mut x = rect.x;
            while x < right {
                let w = (SIDE - x % SIDE).min(right - x);
                let area = Area { x, y, w, h };
                let block = self.blocks.entry((x / SIDE, y / SIDE)).or_default();
                block.dirty = Some(block.dirty.map_or(area, |old| old.union(area)));
                if w == SIDE && h == SIDE && Arc::strong_count(&block.bytes) > 1 {
                    block.bytes = Arc::default();
                }
                let bytes = Arc::make_mut(&mut block.bytes);
                let end = usize::from(y % SIDE + h) * STRIDE as usize;
                if end > bytes.len() {
                    bytes.resize(end, 0);
                }
                let start =
                    (usize::from(y - rect.y) * usize::from(rect.w) + usize::from(x - rect.x)) * 4;
                let rows = bgra[start..].chunks(usize::from(rect.w) * 4);
                let target = bytes[area.offset()..].chunks_mut(STRIDE as usize);
                let count = usize::from(w) * 4;
                for (src, dst) in rows.zip(target).take(usize::from(h)) {
                    dst[..count].copy_from_slice(&src[..count]);
                }
                x += w;
            }
            y += h;
        }
    }

    pub fn finish(&mut self, id: u32, seq: u32, pixels: Size, size: Size) -> Frame {
        if self.pixels != pixels {
            self.blocks.retain(|_, b| b.dirty.is_some());
            self.pixels = pixels;
        }
        let patches = self
            .blocks
            .values_mut()
            .filter_map(|block| {
                Some(Patch {
                    area: block.dirty.take()?,
                    bytes: block.bytes.clone(),
                })
            })
            .collect();
        Frame {
            id,
            seq,
            pixels,
            size,
            patches,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_picture_cannot_change_a_waiting_picture() {
        let mut picture = Picture::default();
        let size = Size { w: 130, h: 129 };
        let full = Area {
            x: 0,
            y: 0,
            w: size.w,
            h: size.h,
        };
        picture.write(full, &vec![4; 130 * 129 * 4]);
        let old = picture.finish(1, 8, size, size);
        assert_eq!(old.patches.len(), 4);
        picture.write(
            Area {
                x: 127,
                y: 127,
                w: 3,
                h: 2,
            },
            &[5; 24],
        );
        let new = picture.finish(1, 9, size, size);
        assert_eq!(new.patches.len(), 4);
        assert!(old.patches.iter().all(|p| p.data()[0] == 4));
        assert!(new.patches.iter().all(|p| p.data()[0] == 5));
        assert!(picture.finish(1, 10, size, size).patches.is_empty());
    }

    #[test]
    fn damage_on_either_side_keeps_the_pixels_between_it() {
        let mut picture = Picture::default();
        let size = Size { w: 5, h: 1 };
        picture.write(
            Area {
                x: 0,
                y: 0,
                w: 5,
                h: 1,
            },
            &[42; 20],
        );
        let _ = picture.finish(1, 1, size, size);
        for x in [1, 3] {
            picture.write(
                Area {
                    x,
                    y: 0,
                    w: 1,
                    h: 1,
                },
                &[x as u8; 4],
            );
        }
        let frame = picture.finish(1, 2, size, size);
        assert_eq!(
            &frame.patches[0].data()[..12],
            &[1, 1, 1, 1, 42, 42, 42, 42, 3, 3, 3, 3]
        );
    }
}
