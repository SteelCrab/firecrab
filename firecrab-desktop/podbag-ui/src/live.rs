//! A mutable RGBA bitmap. Each renderer follows the same bounded change history.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, Weak};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PixelFormat {
    /// Straight alpha.
    Rgba,
    /// Blue, green, red, ignored. Always opaque.
    Bgrx,
}

/// A thread-safe picture. Clones share the same pixels.
#[derive(Clone)]
pub struct LiveImage(Arc<Mutex<Frame>>);

pub(crate) struct Frame {
    size: (u32, u32),
    pixels: Vec<u8>,
    revision: u64,
    changes: VecDeque<Region>,
}

#[derive(Clone, Copy)]
struct Region {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

pub(crate) struct Upload {
    pub size: (u32, u32),
    pub revision: u64,
    pub updates: Vec<Update>,
}

pub(crate) struct Update {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl LiveImage {
    pub const MAX_SIDE: u32 = 4096;

    /// Creates an opaque black picture.
    pub fn new(width: u32, height: u32) -> Result<Self, String> {
        let pixels = black(width, height)?;
        Ok(Self(Arc::new(Mutex::new(Frame {
            size: (width, height),
            pixels,
            revision: 1,
            changes: VecDeque::new(),
        }))))
    }

    pub fn size(&self) -> (u32, u32) {
        self.0.lock().expect("live image").size
    }

    /// Replaces the entire picture with opaque black, even at the same size.
    pub fn resize(&self, width: u32, height: u32) -> Result<(), String> {
        let pixels = black(width, height)?;
        let mut frame = self.0.lock().expect("live image");
        frame.size = (width, height);
        frame.revision += 1;
        frame.changes.clear();
        let old = std::mem::replace(&mut frame.pixels, pixels);
        drop(frame);
        drop(old);
        Ok(())
    }

    /// Copies rows starting at the top left of the given region. Stride is in
    /// bytes. The caller requests a redraw when the picture is ready.
    #[allow(clippy::too_many_arguments)]
    pub fn write(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        stride: usize,
        format: PixelFormat,
        pixels: &[u8],
    ) -> Result<(), String> {
        if width == 0 || height == 0 || width > Self::MAX_SIDE || height > Self::MAX_SIDE {
            return Err("invalid region size".into());
        }
        let bytes = width as usize * 4;
        let required = stride
            .checked_mul(height as usize - 1)
            .and_then(|n| n.checked_add(bytes));
        if stride < bytes || required.is_none_or(|n| n > pixels.len()) {
            return Err("invalid row stride or pixel buffer length".into());
        }
        let mut frame = self.0.lock().expect("live image");
        let (w, h) = frame.size;
        if width > w || height > h || x > w - width || y > h - height {
            return Err("region outside the picture".into());
        }
        for (row, src) in pixels.chunks(stride).take(height as usize).enumerate() {
            let start = ((y as usize + row) * w as usize + x as usize) * 4;
            let dst = &mut frame.pixels[start..start + bytes];
            match format {
                PixelFormat::Rgba => dst.copy_from_slice(&src[..bytes]),
                PixelFormat::Bgrx => {
                    for (out, &[b, g, r, _]) in dst
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(src.as_chunks::<4>().0)
                    {
                        *out = [r, g, b, 255];
                    }
                }
            }
        }
        frame.revision += 1;
        if frame.changes.len() == 64 {
            frame.changes.pop_front();
        }
        frame.changes.push_back(Region {
            x,
            y,
            width,
            height,
        });
        Ok(())
    }

    pub(crate) fn owner(&self) -> Weak<Mutex<Frame>> {
        Arc::downgrade(&self.0)
    }

    /// A renderer can fall behind, or miss a resize. In either case a complete
    /// frame is cheaper than retaining old pixel data for each renderer.
    pub(crate) fn since(&self, previous: u64) -> Option<Upload> {
        let frame = self.0.lock().expect("live image");
        let n = frame.revision - previous;
        if n == 0 {
            return None;
        }
        let (width, height) = frame.size;
        let mut updates = vec![];
        if n <= frame.changes.len() as u64 {
            let recent = frame.changes.iter().skip(frame.changes.len() - n as usize);
            let area: u32 = recent.clone().map(|r| r.width * r.height).sum();
            if area < width * height {
                for r in recent {
                    let mut pixels = Vec::with_capacity((r.width * r.height * 4) as usize);
                    for row in r.y..r.y + r.height {
                        let start = ((row * width + r.x) * 4) as usize;
                        pixels.extend_from_slice(
                            &frame.pixels[start..start + (r.width * 4) as usize],
                        );
                    }
                    updates.push(Update {
                        x: r.x,
                        y: r.y,
                        width: r.width,
                        height: r.height,
                        pixels,
                    });
                }
            }
        }
        if updates.is_empty() {
            updates.push(Update {
                x: 0,
                y: 0,
                width,
                height,
                pixels: frame.pixels.clone(),
            });
        }
        Some(Upload {
            size: frame.size,
            revision: frame.revision,
            updates,
        })
    }
}

fn black(width: u32, height: u32) -> Result<Vec<u8>, String> {
    if width == 0 || height == 0 || width > LiveImage::MAX_SIDE || height > LiveImage::MAX_SIDE {
        return Err("invalid live image size".into());
    }
    Ok([0, 0, 0, 255].repeat((width * height) as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels(image: &LiveImage) -> Vec<u8> {
        image
            .since(0)
            .expect("initial upload")
            .updates
            .remove(0)
            .pixels
    }

    #[test]
    fn padded_rows_and_all_four_edges_use_only_the_requested_bytes() -> Result<(), String> {
        let image = LiveImage::new(4, 4)?;
        assert_eq!(pixels(&image), [0, 0, 0, 255].repeat(16));
        image.write(
            1,
            1,
            2,
            2,
            12,
            PixelFormat::Rgba,
            &[
                1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 9, 10, 11, 12, 13, 14, 15, 16,
            ],
        )?;
        for (x, y) in [(0, 0), (0, 3), (3, 0), (3, 3)] {
            image.write(x, y, 1, 1, 8, PixelFormat::Bgrx, &[3, 2, 1, 0])?;
        }
        let mut expected = [0, 0, 0, 255].repeat(16);
        for i in [0, 3, 12, 15] {
            expected[4 * i..4 * i + 4].copy_from_slice(&[1, 2, 3, 255]);
        }
        expected[20..28].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        expected[36..44].copy_from_slice(&[9, 10, 11, 12, 13, 14, 15, 16]);
        assert_eq!(pixels(&image), expected);
        Ok(())
    }

    #[test]
    fn rejected_writes_do_not_touch_the_image_or_its_revision() -> Result<(), String> {
        let image = LiveImage::new(2, 2)?;
        for (w, h) in [(0, 1), (1, 0), (1, 4097), (u32::MAX, 1)] {
            assert!(LiveImage::new(w, h).is_err());
            assert!(image.resize(w, h).is_err());
        }
        let first = image.since(0).expect("first frame");
        for (x, y, w, h, stride) in [
            (0, 0, 0, 1, 4),
            (0, 0, 1, 0, 4),
            (1, 0, 2, 1, 8),
            (0, 1, 1, 2, 4),
            (u32::MAX, 0, 1, 1, 4),
            (0, u32::MAX, 1, 1, 4),
            (1, 0, u32::MAX, 1, 4),
            (0, 1, 1, u32::MAX, 4),
            (0, 0, 2, 1, 7),
            (0, 0, 1, 2, usize::MAX),
            (0, 0, 2, 2, 8),
        ] {
            assert!(
                image
                    .write(x, y, w, h, stride, PixelFormat::Rgba, &[127; 15])
                    .is_err()
            );
        }
        assert_eq!(image.size(), (2, 2));
        assert_eq!(pixels(&image), first.updates[0].pixels);
        assert!(image.since(first.revision).is_none());
        Ok(())
    }

    #[test]
    fn each_renderer_gets_every_change_since_its_own_frame() -> Result<(), String> {
        let image = LiveImage::new(20, 20)?;
        let a = image.since(0).expect("first frame").revision;
        let write = |x| image.write(x, 2, 1, 1, 4, PixelFormat::Rgba, &[x as u8; 4]);
        write(1)?;
        let b = image.since(a).expect("first write").revision;
        write(3)?;
        let both = image.since(a).expect("two writes");
        assert_eq!(both.updates.len(), 2);
        assert_eq!(both.updates[0].pixels, [1; 4]);
        assert_eq!(image.since(b).expect("one write").updates[0].pixels, [3; 4]);
        for i in 0..200 {
            write(i % 20)?;
        }
        let all = image.since(b).expect("history expired");
        assert_eq!(all.updates[0].pixels, pixels(&image));
        image.resize(5, 3)?;
        write(4)?;
        let resized = image.since(all.revision).expect("resize");
        assert_eq!(resized.size, (5, 3));
        assert_eq!(&resized.updates[0].pixels[..56], [0, 0, 0, 255].repeat(14));
        assert_eq!(&resized.updates[0].pixels[56..], [4; 4]);
        Ok(())
    }

    #[test]
    fn a_frame_cannot_see_half_a_write() -> Result<(), String> {
        let image = LiveImage::new(128, 128)?;
        let other = image.clone();
        let writer = std::thread::spawn(move || -> Result<(), String> {
            for n in 1..=100 {
                other.write(
                    0,
                    0,
                    128,
                    128,
                    512,
                    PixelFormat::Rgba,
                    &[n, 0, 0, 255].repeat(128 * 128),
                )?;
            }
            Ok(())
        });
        for _ in 0..100 {
            let frame = pixels(&image);
            assert!(frame.as_chunks::<4>().0.iter().all(|p| p == &frame[..4]));
        }
        writer.join().expect("writer thread")?;
        assert_eq!(pixels(&image)[0], 100);
        Ok(())
    }
}
