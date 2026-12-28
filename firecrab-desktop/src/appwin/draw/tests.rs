use super::*;
use crate::appwin::picture::{Area, Picture};
use std::time::Instant;

fn open() -> Option<Gpu> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    Gpu::open(&instance, None, || panic!("window GPU error")).ok()
}

fn capture(gpu: &mut Gpu, w: u32, h: u32, alpha: Alpha, scale: f32, layers: &[Layer]) -> Vec<u8> {
    let size = wgpu::Extent3d {
        width: w,
        height: h,
        depth_or_array_layers: 1,
    };
    let format = TextureFormat::Rgba8Unorm;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    gpu.draw(
        &texture.create_view(&Default::default()),
        format,
        alpha,
        scale,
        layers,
    );
    let row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        size,
    );
    gpu.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |result| result.unwrap());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    let bytes = buffer.get_mapped_range(..).unwrap();
    bytes
        .chunks(row as usize)
        .flat_map(|line| &line[..w as usize * 4])
        .copied()
        .collect()
}

fn fill(picture: &mut Picture, area: Area, bgra: [u8; 4]) {
    picture.write(
        area,
        &bgra.repeat(usize::from(area.w) * usize::from(area.h)),
    );
}

const MAIN: Layer = Layer {
    crop: (0, 0),
    id: 1,
    x: 0,
    y: 0,
    parent: None,
};
const MENU: Layer = Layer {
    crop: (0, 0),
    id: 2,
    x: 290,
    y: 20,
    parent: Some(1),
};

#[test]
fn a_picture_keeps_its_scale_and_a_popup_can_cross_its_edge() {
    let Some(mut gpu) = open() else { return };
    let mut picture = Picture::default();
    let size = Size { w: 320, h: 200 };
    let mut popup = Picture::default();
    let menu = Size { w: 100, h: 116 };
    for (name, paper, ink) in [("light", 244, 45), ("dark", 32, 231)] {
        fill(
            &mut picture,
            Area {
                x: 0,
                y: 0,
                w: 320,
                h: 200,
            },
            [paper, paper, paper, 255],
        );
        fill(
            &mut picture,
            Area {
                x: 0,
                y: 0,
                w: 320,
                h: 28,
            },
            [115, 75, 50, 255],
        );
        for y in [52, 74, 96, 118, 140, 162] {
            fill(
                &mut picture,
                Area {
                    x: 20,
                    y,
                    w: 180 + (y % 80),
                    h: 5,
                },
                [ink, ink, ink, 255],
            );
        }
        gpu.update(&picture.finish(1, 1, size, size));
        fill(
            &mut popup,
            Area {
                x: 0,
                y: 0,
                w: 100,
                h: 116,
            },
            [32, 16, 8, 128],
        );
        fill(
            &mut popup,
            Area {
                x: 3,
                y: 3,
                w: 94,
                h: 110,
            },
            [paper, paper, paper, 255],
        );
        fill(
            &mut popup,
            Area {
                x: 5,
                y: 36,
                w: 90,
                h: 32,
            },
            [202, 119, 49, 255],
        );
        for y in [18, 50, 82] {
            fill(
                &mut popup,
                Area {
                    x: 13,
                    y,
                    w: 60,
                    h: 5,
                },
                [ink, ink, ink, 255],
            );
        }
        gpu.update(&popup.finish(2, 2, menu, menu));
        for s in [1, 2] {
            let (w, h) = (384 * s, 220 * s);
            let bytes = capture(&mut gpu, w, h, Alpha::Opaque, s as f32, &[MAIN, MENU]);
            let pixel = |x, y| {
                let start = ((y * w + x) * s * 4) as usize;
                &bytes[start..start + 4]
            };
            assert_eq!(pixel(0, 0), [50, 75, 115, 255]);
            assert_eq!(pixel(383, 219), [paper, paper, paper, 255]);
            assert_eq!(pixel(344, 60), [49, 119, 202, 255]);
            assert_eq!(pixel(22, 52), [ink, ink, ink, 255]);
            assert_eq!(pixel(22, 57), [paper, paper, paper, 255]);
            if let Some(path) = std::env::var_os("FC_WINDOW_PICTURES") {
                let path = std::path::PathBuf::from(path).join(format!("{name}-{s}.png"));
                let mut encoder = png::Encoder::new(std::fs::File::create(path).unwrap(), w, h);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&bytes)
                    .unwrap();
            }
        }
        let bytes = capture(&mut gpu, 100, 116, Alpha::PostMultiplied, 1., &[MENU]);
        assert_eq!(&bytes[..4], &[16, 32, 64, 128]);
        let opaque = capture(&mut gpu, 100, 116, Alpha::Opaque, 1., &[MENU]);
        assert_eq!(&opaque[..4], &[33, 53, 89, 255]);
    }
}

#[test]
fn a_small_update_keeps_the_rest_of_the_texture() {
    let Some(mut gpu) = open() else { return };
    let size = Size { w: 256, h: 256 };
    let mut picture = Picture::default();
    fill(
        &mut picture,
        Area {
            x: 0,
            y: 0,
            w: 256,
            h: 256,
        },
        [1, 2, 3, 255],
    );
    gpu.update(&picture.finish(1, 1, size, size));
    fill(
        &mut picture,
        Area {
            x: 127,
            y: 255,
            w: 2,
            h: 1,
        },
        [8, 9, 10, 255],
    );
    gpu.update(&picture.finish(1, 2, size, size));
    let data = capture(&mut gpu, 256, 256, Alpha::Opaque, 1., &[MAIN]);
    let start = (255 * 256 + 126) * 4;
    assert_eq!(
        &data[start..start + 16],
        &[3, 2, 1, 255, 10, 9, 8, 255, 10, 9, 8, 255, 3, 2, 1, 255]
    );
}

#[test]
#[ignore = "measures a local graphics device"]
fn time_to_update_a_retina_picture() {
    let mut gpu = open().unwrap();
    let size = Size { w: 2400, h: 1600 };
    let logical = Size { w: 1200, h: 800 };
    let mut picture = Picture::default();
    for (w, h) in [(2400, 1600), (256, 256)] {
        fill(&mut picture, Area { x: 0, y: 0, w, h }, [91, 65, 34, 255]);
        let frame = picture.finish(1, 1, size, logical);
        let mut times = Vec::new();
        for _ in 0..31 {
            let start = Instant::now();
            gpu.update(&frame);
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            times.push(start.elapsed());
        }
        times.remove(0);
        times.sort();
        println!(
            "{w}x{h} texture upload and GPU wait, 30 samples, median {:?}, p95 {:?}",
            times[14], times[28]
        );
    }
}
#[test]
#[ignore = "needs local recordings and their reference PNGs"]
fn replay_guest_recordings() {
    use crate::appwin::link::{Message, Stream};
    use fc_wire::Guest;
    use std::fs::File;
    use std::io::BufReader;
    let dir = std::path::PathBuf::from(std::env::var_os("FC_WINDOW_RECORDINGS").unwrap());
    let mut gpu = open().unwrap();
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "wire") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        let mut expected = HashMap::new();
        let mut matching = HashMap::new();
        let mut reference = HashMap::new();
        // Recording the pipe continues while the viewer saves its PNGs.
        // Find their exact frame numbers with an independent, flat copy.
        let mut input = BufReader::new(File::open(&path).unwrap());
        while let Ok(packet) = Guest::read(&mut input) {
            match packet {
                Guest::Window { id, .. } | Guest::Popup { id, .. } => {
                    let png = path.with_file_name(format!("{name}-{id}.png"));
                    let image =
                        podbag_ui::ImageData::from_png(&std::fs::read(png).unwrap()).unwrap();
                    reference.insert(id, vec![0; image.rgba.len()]);
                    expected.insert(id, image);
                }
                Guest::Rect {
                    id,
                    x,
                    y,
                    w,
                    mut bgra,
                    ..
                } => {
                    let stride = expected[&id].width as usize * 4;
                    for px in bgra.chunks_exact_mut(4) {
                        px.swap(0, 2)
                    }
                    for (line, row) in bgra.chunks_exact(usize::from(w) * 4).enumerate() {
                        let at = (usize::from(y) + line) * stride + usize::from(x) * 4;
                        reference.get_mut(&id).unwrap()[at..at + row.len()].copy_from_slice(row);
                    }
                }
                Guest::Show { id, seq, .. } if reference[&id] == expected[&id].rgba => {
                    matching.insert(id, seq);
                }
                _ => {}
            }
        }
        assert_eq!(matching.len(), expected.len());
        let mut input = BufReader::new(File::open(&path).unwrap());
        let mut stream = Stream::default();
        let mut layers = vec![];
        let mut sizes = HashMap::new();
        let mut frames = 0;
        loop {
            match stream.read(&mut input).unwrap() {
                Message::End => break,
                Message::Control(Guest::Window { id, .. }) if layers.is_empty() => {
                    layers.push(Layer { id, ..MAIN })
                }
                Message::Control(Guest::Popup {
                    id, parent, x, y, ..
                }) => layers.push(Layer {
                    crop: (0, 0),
                    id,
                    x,
                    y,
                    parent: Some(parent),
                }),
                Message::Picture(frame) => {
                    gpu.update(&frame);
                    let id = frame.id;
                    if matching[&id] == frame.seq {
                        let png = &expected[&id];
                        let result = capture(
                            &mut gpu,
                            png.width,
                            png.height,
                            Alpha::PreMultiplied,
                            1.,
                            &[Layer {
                                id,
                                parent: Some(id),
                                ..MAIN
                            }],
                        );
                        assert!(result == png.rgba);
                        println!("{name} window {id} matched saved PNG at SHOW {}", frame.seq);
                    }
                    sizes.insert(frame.id, frame.pixels);
                    frames += 1;
                }
                _ => {}
            }
        }
        for layer in &layers {
            let id = layer.id;
            let (w, h) = (expected[&id].width, expected[&id].height);
            let result = capture(
                &mut gpu,
                w,
                h,
                Alpha::PreMultiplied,
                1.,
                &[Layer {
                    parent: Some(id),
                    ..*layer
                }],
            );
            let different = result
                .chunks_exact(4)
                .zip(reference[&id].chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            println!(
                "{name} {frames} frames, window {id}: {different} different pixels out of {}",
                w * h
            );
            assert_eq!(different, 0);
        }
        let Size { w, h } = sizes[&layers[0].id];
        let data = capture(&mut gpu, w.into(), h.into(), Alpha::Opaque, 1., &layers);
        let target = File::create(path.with_extension("replay.png")).unwrap();
        let mut encoder = png::Encoder::new(target, w.into(), h.into());
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&data)
            .unwrap();
        for id in sizes.keys() {
            gpu.remove(*id);
        }
    }
}

#[test]
fn the_swapchain_of_every_window_counts_toward_the_same_pixel_budget() {
    let limit = fc_wire::MAX_TOTAL_PIXELS;
    assert!(surface_pixels(4000, 2000, limit - 8_000_000).is_ok());
    assert!(matches!(
        surface_pixels(4000, 2000, limit - 7_999_999),
        Err(Failure::Limit)
    ));
}

#[test]
fn a_validation_error_while_acquiring_a_frame_allows_device_recovery() {
    let mut configure = false;
    assert!(matches!(
        acquire(CurrentSurfaceTexture::Validation, &mut configure),
        Err(Failure::Graphics)
    ));
    assert!(
        acquire(CurrentSurfaceTexture::Lost, &mut configure)
            .unwrap()
            .is_none()
    );
    assert!(configure);
}
