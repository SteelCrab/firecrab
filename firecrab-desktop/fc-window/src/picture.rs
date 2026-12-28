//! Damage, composition and comparison of premultiplied BGRA pixels.
use fc_wire::{Guest, pixels};

mod filter;

const TILE: usize = 64;
// A multiple of the twelve-pixel filter block avoids redoing edge pixels.
const FILTER_TILE: usize = 96;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Area {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Area {
    pub fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> i32 {
        self.x.saturating_add(self.w)
    }
    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.h)
    }
    pub fn empty(self) -> bool {
        self.w <= 0 || self.h <= 0
    }

    pub fn contains(self, x: f64, y: f64) -> bool {
        x >= self.x as f64
            && y >= self.y as f64
            && x < self.right() as f64
            && y < self.bottom() as f64
    }

    pub fn shifted(self, x: i32, y: i32) -> Self {
        Self {
            x: self.x.saturating_add(x),
            y: self.y.saturating_add(y),
            ..self
        }
    }

    pub fn clip(self, other: Self) -> Self {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        Self::new(
            x,
            y,
            self.right().min(other.right()).saturating_sub(x),
            self.bottom().min(other.bottom()).saturating_sub(y),
        )
    }

    pub fn union(self, b: Self) -> Self {
        if self.empty() {
            return b;
        }
        if b.empty() {
            return self;
        }
        let x = self.x.min(b.x);
        let y = self.y.min(b.y);
        Self::new(
            x,
            y,
            self.right().max(b.right()).saturating_sub(x),
            self.bottom().max(b.bottom()).saturating_sub(y),
        )
    }

    pub fn scaled(self, scale: u32) -> Self {
        let px = |v: i32| {
            ((i64::from(v) * i64::from(scale) + 60).div_euclid(120))
                .clamp(i32::MIN as i64, i32::MAX as i64) as i32
        };
        let x = px(self.x);
        let y = px(self.y);
        Self::new(
            x,
            y,
            px(self.right()).saturating_sub(x),
            px(self.bottom()).saturating_sub(y),
        )
    }
}

#[derive(Default)]
pub(crate) struct Damage(pub Vec<Area>);

impl Damage {
    pub fn add(&mut self, area: Area) {
        if area.empty() {
            return;
        }
        if let Some(prev) = self.0.last_mut() {
            if *prev == area {
                return;
            }
            if (prev.x == area.x && prev.w == area.w && prev.bottom() == area.y)
                || (prev.y == area.y && prev.h == area.h && prev.right() == area.x)
            {
                *prev = prev.union(area);
                return;
            }
        }
        // Keep client-supplied damage lists bounded even across many commits.
        if self.0.len() >= 256 {
            let bounds = self.0.drain(..).fold(area, Area::union);
            self.0.push(bounds);
        } else {
            self.0.push(area);
        }
    }

    pub fn extend(&mut self, other: Self) {
        for area in other.0 {
            self.add(area);
        }
    }
}

#[derive(Default)]
pub(crate) struct Image {
    pub w: i32,
    pub h: i32,
    pub bytes: Vec<u8>,
}

impl Image {
    pub fn bounds(&self) -> Area {
        Area::new(0, 0, self.w, self.h)
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct View {
    pub source: Option<[f64; 4]>,
    pub destination: Option<(i32, i32)>,
    pub transform: u32,
    pub scale: i32,
}

impl View {
    fn source(self, image: &Image) -> [f64; 4] {
        let factor = self.scale.max(1) as f64;
        if let Some(rect) = self.source {
            return rect.map(|v| v * factor);
        }
        let (w, h) = if self.transform.is_multiple_of(2) {
            (image.w, image.h)
        } else {
            (image.h, image.w)
        };
        [0., 0., w as f64, h as f64]
    }

    pub fn bounds(self, image: &Image) -> Area {
        if image.bytes.is_empty() {
            return Area::default();
        }
        let [_, _, w, h] = self.source(image);
        let factor = self.scale.max(1) as f64;
        let (w, h) = self
            .destination
            .unwrap_or(((w / factor).ceil() as i32, (h / factor).ceil() as i32));
        Area::new(0, 0, w, h)
    }

    pub fn buffer_damage(self, image: &Image, area: Area) -> Area {
        if area.empty() {
            return Area::default();
        }
        if self.transform != 0 {
            return image.bounds();
        }
        let [sx, sy, sw, sh] = self.source(image);
        let bounds = self.bounds(image);
        if bounds.empty() {
            return Area::default();
        }
        let x = |v| sx + f64::from(v) * sw / f64::from(bounds.w);
        let y = |v| sy + f64::from(v) * sh / f64::from(bounds.h);
        let left = x(area.x).floor() as i32;
        let top = y(area.y).floor() as i32;
        Area::new(
            left,
            top,
            (x(area.right()).ceil() as i32).saturating_sub(left),
            (y(area.bottom()).ceil() as i32).saturating_sub(top),
        )
        .clip(image.bounds())
    }

    pub fn logical_damage(self, image: &Image, area: Area) -> Area {
        if area.empty() {
            return Area::default();
        }
        let bounds = self.bounds(image);
        if self.transform != 0 {
            return bounds;
        }
        let [sx, sy, sw, sh] = self.source(image);
        let x = |v| (f64::from(v) - sx) * f64::from(bounds.w) / sw;
        let y = |v| (f64::from(v) - sy) * f64::from(bounds.h) / sh;
        let left = x(area.x).floor() as i32;
        let top = y(area.y).floor() as i32;
        Area::new(
            left,
            top,
            (x(area.right()).ceil() as i32).saturating_sub(left),
            (y(area.bottom()).ceil() as i32).saturating_sub(top),
        )
        .clip(bounds)
    }
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub id: u32,
    pub area: Area,
    pub view: View,
}

pub(crate) struct Layer<'a> {
    pub at: Placement,
    pub image: &'a Image,
    pub damage: Vec<Area>,
}

impl Layer<'_> {
    fn pixel(&self, u: i32, v: i32) -> &[u8] {
        let (w, h) = (self.image.w - 1, self.image.h - 1);
        let (x, y) = match self.at.view.transform {
            1 => (w - v, u),
            2 => (w - u, h - v),
            3 => (v, h - u),
            4 => (w - u, v),
            5 => (v, u),
            6 => (u, h - v),
            7 => (w - v, h - u),
            _ => (u, v),
        };
        let offset = ((y.clamp(0, h) * self.image.w + x.clamp(0, w)) * 4) as usize;
        &self.image.bytes[offset..offset + 4]
    }

    fn three_quarters(&self) -> bool {
        let area = self.at.area;
        self.at.view.transform == 0
            && self.at.view.source(self.image) == [0., 0., self.image.w as f64, self.image.h as f64]
            && i64::from(area.w) * 4 == i64::from(self.image.w) * 3
            && i64::from(area.h) * 4 == i64::from(self.image.h) * 3
    }

    fn filtered_damage(&self, area: Area) -> Area {
        // When enlarging, a changed sample contributes up to half a source pixel
        // beyond its projected bounds, sometimes across a tile boundary.
        let [_, _, w, h] = self.at.view.source(self.image);
        let radius = |pixels, extent| {
            if f64::from(pixels) > extent {
                (0.5 * f64::from(pixels) / extent).ceil() as i32
            } else {
                0
            }
        };
        let dx = radius(self.at.area.w, w);
        let dy = radius(self.at.area.h, h);
        area.shifted(-dx, -dy)
            .union(area.shifted(dx, dy))
            .clip(self.at.area)
    }

    fn paint(&self, tile: Area, bytes: &mut [u8], first: bool) {
        let area = self.at.area;
        let clip = area.clip(tile);
        if clip.empty() {
            return;
        }
        let src = self.at.view.source(self.image);
        let direct = self.at.view.transform == 0
            && area.w <= self.image.w
            && area.h <= self.image.h
            && src == [0., 0., area.w as f64, area.h as f64];
        let fractional = first && self.three_quarters();
        for y in clip.y..clip.bottom() {
            let start = ((y - tile.y) * tile.w + clip.x - tile.x) as usize * 4;
            let row = &mut bytes[start..start + clip.w as usize * 4];
            if direct {
                let offset = ((y - area.y) * self.image.w + clip.x - area.x) as usize * 4;
                let source = &self.image.bytes[offset..offset + row.len()];
                if first {
                    row.copy_from_slice(source);
                } else {
                    for (out, pixel) in row.chunks_exact_mut(4).zip(source.chunks_exact(4)) {
                        blend(out, pixel);
                    }
                }
            } else if fractional {
                filter::three_quarters(self.image, clip.x - area.x, y - area.y, row);
            } else {
                let vertical = filter::Span::new(src[1], src[3], area.h, y - area.y);
                for (x, out) in (clip.x..clip.right()).zip(row.chunks_exact_mut(4)) {
                    let horizontal = filter::Span::new(src[0], src[2], area.w, x - area.x);
                    let pixel = filter::sample(self, horizontal, vertical);
                    if first {
                        out.copy_from_slice(&pixel);
                    } else {
                        blend(out, &pixel);
                    }
                }
            }
        }
    }
}

fn blend(out: &mut [u8], pixel: &[u8]) {
    match pixel[3] {
        0 => {}
        255 => out.copy_from_slice(pixel),
        alpha => {
            for (dst, src) in out.iter_mut().zip(pixel) {
                let back = (u16::from(*dst) * (255 - u16::from(alpha)) + 127) / 255;
                *dst = src.saturating_add(back as u8);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Picture {
    pub size: Area,
    bytes: Vec<u8>,
    previous: Vec<Placement>,
}

impl Picture {
    pub fn update(
        &mut self,
        id: u32,
        size: Area,
        layers: &[Layer<'_>],
        force: bool,
    ) -> std::io::Result<Vec<Guest>> {
        let count = pixels(
            u16::try_from(size.w).unwrap_or_default(),
            u16::try_from(size.h).unwrap_or_default(),
        )?;
        let all = force || size != self.size;
        if self.size != size {
            self.size = size;
            self.bytes = vec![0; count * 4];
        }
        let width = if layers.first().is_some_and(Layer::three_quarters) {
            FILTER_TILE
        } else {
            TILE
        };
        let cols = (size.w as usize).div_ceil(width);
        let rows = (size.h as usize).div_ceil(TILE);
        let mut dirty = vec![all; cols * rows];
        let mut mark = |area: Area| {
            let r = area.clip(size);
            if r.empty() {
                return;
            }
            for y in r.y as usize / TILE..(r.bottom() as usize).div_ceil(TILE) {
                dirty[y * cols + r.x as usize / width
                    ..y * cols + (r.right() as usize).div_ceil(width)]
                    .fill(true);
            }
        };
        if !all {
            for (i, old) in self.previous.iter().enumerate() {
                if layers.get(i).is_none_or(|l| l.at != *old) {
                    mark(old.area);
                }
            }
            for (i, layer) in layers.iter().enumerate() {
                if self.previous.get(i) != Some(&layer.at) {
                    mark(layer.at.area);
                } else {
                    for &area in &layer.damage {
                        mark(layer.filtered_damage(area));
                    }
                }
            }
        }
        self.previous.clear();
        self.previous.extend(layers.iter().map(|l| l.at));
        let mut scratch = [0; FILTER_TILE * TILE * 4];
        let mut changes = vec![];
        for (index, dirty) in dirty.into_iter().enumerate() {
            if !dirty {
                continue;
            }
            let tile = Area::new(
                ((index % cols) * width) as i32,
                ((index / cols) * TILE) as i32,
                width as i32,
                TILE as i32,
            )
            .clip(size);
            let bytes = &mut scratch[..(tile.w * tile.h * 4) as usize];
            if layers.first().is_none_or(|l| l.at.area.clip(tile) != tile) {
                bytes.fill(0);
            }
            for (i, layer) in layers.iter().enumerate() {
                layer.paint(tile, bytes, i == 0);
            }
            let mut changed = all;
            for (y, row) in (tile.y..tile.bottom()).zip(bytes.chunks_exact(tile.w as usize * 4)) {
                let n = ((y * size.w + tile.x) * 4) as usize;
                let prev = &mut self.bytes[n..n + row.len()];
                if all || prev != row {
                    prev.copy_from_slice(row);
                    changed = true;
                }
            }
            if changed {
                changes.push(Guest::Rect {
                    id,
                    x: tile.x as u16,
                    y: tile.y as u16,
                    w: tile.w as u16,
                    h: tile.h as u16,
                    bgra: bytes.to_vec(),
                });
            }
        }
        Ok(changes)
    }
}

#[cfg(test)]
mod tests;
