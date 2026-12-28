use super::*;
use std::time::Instant;

fn solid(w: i32, h: i32, px: [u8; 4]) -> Image {
    Image {
        w,
        h,
        bytes: px.repeat((w * h) as usize),
    }
}

fn layer(id: u32, image: &Image, area: Area) -> Layer<'_> {
    Layer {
        at: Placement {
            id,
            area,
            view: View::default(),
        },
        image,
        damage: vec![],
    }
}

#[test]
fn moving_a_translucent_child_restores_only_its_old_and_new_tiles() {
    let mut p = Picture::default();
    let bg = solid(180, 10, [0, 100, 200, 255]);
    let fg = solid(2, 2, [100, 0, 0, 128]);
    let size = bg.bounds();
    let draw = |p: &mut Picture, x| {
        let layers = [
            layer(1, &bg, size),
            layer(2, &fg, fg.bounds().shifted(x, 0)),
        ];
        p.update(1, size, &layers, false).unwrap().len()
    };
    assert_eq!(draw(&mut p, 0), 3);
    assert_eq!(p.bytes[..4], [100, 50, 100, 255]);
    assert_eq!(draw(&mut p, 0), 0);
    assert_eq!(draw(&mut p, 160), 2);
    assert_eq!(p.bytes[..4], [0, 100, 200, 255]);
    assert_eq!(p.bytes[640..644], [100, 50, 100, 255]);
    assert_eq!(
        p.update(1, size, &[layer(1, &bg, size)], false)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_viewport_uses_its_source_and_its_destination() {
    let mut image = solid(6, 2, [0, 0, 0, 255]);
    image.bytes[4..8].copy_from_slice(&[10, 20, 30, 255]);
    let mut p = Picture::default();
    let size = Area::new(0, 0, 4, 2);
    let mut l = layer(1, &image, size);
    l.at.view.source = Some([1., 0., 2., 1.]);
    l.at.view.destination = Some((4, 2));
    p.update(1, size, &[l], false).unwrap();
    assert_eq!(
        p.bytes[..16],
        [10, 20, 30, 255, 8, 15, 23, 255, 3, 5, 8, 255, 0, 0, 0, 255]
    );
    assert_eq!(p.bytes[..16], p.bytes[16..]);
}

#[test]
fn repainting_equal_pixels_sends_nothing() {
    let mut p = Picture::default();
    let image = solid(85, 77, [15, 15, 15, 255]);
    let size = image.bounds();
    let mut l = layer(1, &image, size);
    l.damage = vec![size];
    assert_eq!(
        p.update(1, size, std::slice::from_ref(&l), false)
            .unwrap()
            .len(),
        4
    );
    assert!(p.update(1, size, &[l], false).unwrap().is_empty());
}

#[test]
#[ignore = "run in a release build to measure composition"]
fn time_a_changed_tile_and_a_whole_picture() {
    let mut picture = Picture::default();
    let mut image = solid(2400, 1600, [0, 0, 0, 255]);
    let size = image.bounds();
    let first = layer(1, &image, size);
    picture.update(1, size, &[first], false).unwrap();
    for area in [Area::new(1, 1, 5, 10), size] {
        let mut times = vec![];
        for _ in 0..31 {
            for y in area.y..area.bottom() {
                let start = ((y * size.w + area.x) * 4) as usize;
                let color = 255 - image.bytes[start];
                image.bytes[start..start + area.w as usize * 4].fill(color);
            }
            let mut l = layer(1, &image, size);
            l.damage = vec![area];
            let start = Instant::now();
            let changed = picture.update(1, size, &[l], false).unwrap();
            times.push(start.elapsed());
            assert_eq!(changed.len(), if area == size { 950 } else { 1 });
        }
        times.sort_unstable();
        println!(
            "{}x{} changed, median {:?}, p95 {:?}",
            area.w, area.h, times[15], times[29]
        );
    }
}

#[test]
fn fractional_scaling_keeps_thin_lines_and_premultiplied_alpha() {
    let mut image = solid(4, 4, [0; 4]);
    for y in 0..4 {
        for x in [1, 3] {
            let start = (y * 4 + x) * 4;
            image.bytes[start..start + 4].copy_from_slice(&[64, 128, 0, 128]);
        }
    }
    let mut p = Picture::default();
    let size = Area::new(0, 0, 2, 2).scaled(180);
    let mut l = layer(1, &image, size);
    l.at.view.scale = 2;
    p.update(1, size, &[l], false).unwrap();
    assert_eq!(
        p.bytes,
        [16, 32, 0, 32, 32, 64, 0, 64, 48, 96, 0, 96].repeat(3)
    );
}

#[test]
fn growing_a_surface_blends_neighbours_and_clamps_the_outer_edge() {
    let mut image = solid(2, 1, [0, 0, 0, 255]);
    image.bytes[4..8].copy_from_slice(&[100, 40, 20, 255]);
    let size = Area::new(0, 0, 4, 1);
    let mut p = Picture::default();
    p.update(1, size, &[layer(1, &image, size)], false).unwrap();
    assert_eq!(
        p.bytes,
        [
            0, 0, 0, 255, 25, 10, 5, 255, 75, 30, 15, 255, 100, 40, 20, 255
        ]
    );
}

#[test]
#[ignore = "measure full frames in a release build"]
fn time_fractional_scaling() {
    for (width, height) in [(960, 600), (1440, 900)] {
        let size = Area::new(0, 0, width, height).scaled(180);
        let mut image = solid(width * 2, height * 2, [0, 10, 30, 255]);
        for (i, pixel) in image.bytes.chunks_exact_mut(4).enumerate() {
            pixel[0] = (i.wrapping_mul(17)) as u8;
        }
        let mut p = Picture::default();
        let mut times = vec![];
        for n in 0..34 {
            let mut l = layer(1, &image, size);
            l.at.view.scale = 2;
            let start = Instant::now();
            let rects = p.update(1, size, &[l], true).unwrap();
            let elapsed = start.elapsed();
            assert!(!rects.is_empty());
            if n >= 3 {
                times.push(elapsed);
            }
        }
        times.sort_unstable();
        println!(
            "logical {width}x{height} at 180/120, {}x{} pixels, median {:?}, p95 {:?}",
            size.w, size.h, times[15], times[29]
        );
    }
}

#[test]
fn fractional_output_matches_the_coverage_filter_across_tile_boundaries() {
    for (width, height) in [(184, 96), (192, 88), (4, 8)] {
        let mut image = solid(width, height, [0, 0, 0, 255]);
        for (i, channel) in image.bytes.iter_mut().enumerate() {
            *channel = (i.wrapping_mul(13) ^ (i >> 7)) as u8;
        }
        let size = Area::new(0, 0, width * 3 / 4, height * 3 / 4);
        let l = layer(1, &image, size);
        let mut p = Picture::default();
        p.update(1, size, &[l], false).unwrap();
        for y in 0..size.h {
            for x in 0..size.w {
                let offset = ((y * size.w + x) * 4) as usize;
                let mut sum = [0u32; 4];
                for (i, wx) in [3 - x % 3, 1 + x % 3].into_iter().enumerate() {
                    for (j, wy) in [3 - y % 3, 1 + y % 3].into_iter().enumerate() {
                        let at = (y * 4 / 3 + j as i32) * width + (x * 4 / 3 + i as i32);
                        for (channel, byte) in sum.iter_mut().zip(&image.bytes[at as usize * 4..]) {
                            *channel += u32::from(*byte) * (wx * wy) as u32;
                        }
                    }
                }
                assert_eq!(
                    p.bytes[offset..offset + 4],
                    sum.map(|v| ((v + 8) / 16) as u8)
                );
            }
        }
    }
}

#[test]
fn enlarged_damage_repaints_the_neighbouring_tile() {
    let size = Area::new(0, 0, 128, 1);
    let mut image = solid(64, 1, [0, 0, 0, 255]);
    let mut p = Picture::default();
    p.update(1, size, &[layer(1, &image, size)], false).unwrap();
    image.bytes[32 * 4] = 100;
    let mut l = layer(1, &image, size);
    l.damage.push(Area::new(64, 0, 2, 1));
    let rects = p.update(1, size, &[l], false).unwrap();
    assert_eq!(p.bytes[63 * 4], 25);
    assert_eq!(rects.len(), 2);
}
