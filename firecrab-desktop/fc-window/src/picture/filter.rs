//! The guest and the host both use premultiplied BGRA.
use super::{Image, Layer};

#[derive(Clone, Copy)]
pub(super) struct Span {
    first: f64,
    end: f64,
    low: i32,
    high: i32,
}

impl Span {
    pub fn new(origin: f64, extent: f64, pixels: i32, at: i32) -> Self {
        let step = extent / f64::from(pixels);
        // Area coverage when shrinking. A unit span around the source
        // centre gives the two linear weights when enlarging.
        let width = step.max(1.);
        let first = origin + (f64::from(at) + 0.5) * step - 0.5 * width;
        Self {
            first,
            end: first + width,
            low: origin.floor() as i32,
            high: (origin + extent).ceil() as i32 - 1,
        }
    }

    fn weights(self) -> impl Iterator<Item = (i32, f64)> {
        (self.first.floor() as i32..self.end.ceil() as i32).map(move |i| {
            let x = f64::from(i);
            let weight = self.end.min(x + 1.) - self.first.max(x);
            (i.clamp(self.low, self.high), weight)
        })
    }
}

pub(super) fn sample(layer: &Layer<'_>, x: Span, y: Span) -> [u8; 4] {
    let mut sum = [0.; 4];
    for (v, height) in y.weights() {
        for (u, width) in x.weights() {
            let weight = width * height;
            for (total, channel) in sum.iter_mut().zip(layer.pixel(u, v)) {
                *total += f64::from(*channel) * weight;
            }
        }
    }
    let area = (x.end - x.first) * (y.end - y.first);
    sum.map(|c| (c / area).round() as u8)
}

// At 150% the guest often supplies a 2× buffer. Four source pixels
// cover three output pixels with weights 3:1, 2:2, 1:3 on each axis.
// Leave one byte of headroom per channel and round once, after both axes.
const CHANNELS: u64 = 0x00ff_00ff_00ff_00ff;

#[inline]
fn channels(bytes: &[u8]) -> u64 {
    let p = u64::from(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    (p | (p << 24)) & CHANNELS
}

#[inline]
fn pixel(sum: u64) -> [u8; 4] {
    let p = ((sum + 0x0008_0008_0008_0008) >> 4) & CHANNELS;
    ((p | (p >> 24)) as u32).to_le_bytes()
}

pub(super) fn three_quarters(image: &Image, x: i32, y: i32, row: &mut [u8]) {
    let stride = image.w as usize * 4;
    let start = (y * 4 / 3) as usize * stride;
    let (upper, lower) = image.bytes[start..start + stride * 2].split_at(stride);
    let b = (y % 3 + 1) as u64;
    let a = 4 - b;
    let x = x as usize;
    let edge = |x: usize, out: &mut [u8]| {
        let i = 4 * (x * 4 / 3);
        let vertical = |i: usize| channels(&upper[i..]) * a + channels(&lower[i..]) * b;
        let weight = (x % 3 + 1) as u64;
        out.copy_from_slice(&pixel(
            vertical(i) * (4 - weight) + vertical(i + 4) * weight,
        ));
    };
    let mut bytes = row;
    let mut column = x;
    while !bytes.is_empty() {
        let i = column / 12 * 64;
        let skip = column % 12 * 4;
        if i + 64 > stride {
            for (i, out) in bytes.chunks_exact_mut(4).enumerate() {
                edge(column + i, out);
            }
            return;
        }
        let n = (48 - skip).min(bytes.len());
        let (dest, rest) = bytes.split_at_mut(n);
        if n == 48 {
            block(&upper[i..i + 64], &lower[i..i + 64], b as u8, dest);
        } else {
            let mut temp = [0; 48];
            block(&upper[i..i + 64], &lower[i..i + 64], b as u8, &mut temp);
            dest.copy_from_slice(&temp[skip..skip + n]);
        }
        bytes = rest;
        column += n / 4;
    }
}

#[cfg(not(all(target_arch = "aarch64", target_feature = "neon")))]
#[inline]
fn block(upper: &[u8], lower: &[u8], b: u8, out: &mut [u8]) {
    let b = u64::from(b);
    let a = 4 - b;
    let vertical = |i: usize| channels(&upper[i..]) * a + channels(&lower[i..]) * b;
    for (i, dest) in out.chunks_exact_mut(12).enumerate() {
        let [p, q, r, s] = [0, 4, 8, 12].map(|n| vertical(i * 16 + n));
        dest[..4].copy_from_slice(&pixel(3 * p + q));
        dest[4..8].copy_from_slice(&pixel(2 * (q + r)));
        dest[8..].copy_from_slice(&pixel(r + 3 * s));
    }
}

#[cfg(all(target_arch = "aarch64", target_feature = "neon"))]
#[inline(always)]
fn block(top: &[u8], bottom: &[u8], weight: u8, out: &mut [u8]) {
    use std::arch::aarch64::*;
    assert!(top.len() >= 64 && bottom.len() >= 64 && out.len() >= 48);
    // SAFETY: NEON is enabled for this target. Each unaligned interleaved load
    // reads 16 RGBA words. The store writes 12 words in a disjoint output slice.
    unsafe {
        let a = vdup_n_u8(4 - weight);
        let b = vdup_n_u8(weight);
        let upper = vld4q_u32(top.as_ptr().cast());
        let lower = vld4q_u32(bottom.as_ptr().cast());
        let vertical = |u, l| {
            let u = vreinterpretq_u8_u32(u);
            let l = vreinterpretq_u8_u32(l);
            let mix = |u, l| vmlal_u8(vmull_u8(u, a), l, b);
            [
                mix(vget_low_u8(u), vget_low_u8(l)),
                mix(vget_high_u8(u), vget_high_u8(l)),
            ]
        };
        let p = vertical(upper.0, lower.0);
        let q = vertical(upper.1, lower.1);
        let r = vertical(upper.2, lower.2);
        let s = vertical(upper.3, lower.3);
        let outer = |p, q| vrshrn_n_u16::<4>(vmlaq_n_u16(q, p, 3));
        let inner = |q, r| vrshrn_n_u16::<3>(vaddq_u16(q, r));
        let join = |lo, hi| vreinterpretq_u32_u8(vcombine_u8(lo, hi));
        let left = join(outer(p[0], q[0]), outer(p[1], q[1]));
        let middle = join(inner(q[0], r[0]), inner(q[1], r[1]));
        let right = join(outer(s[0], r[0]), outer(s[1], r[1]));
        vst3q_u32(out.as_mut_ptr().cast(), uint32x4x3_t(left, middle, right));
    }
}
