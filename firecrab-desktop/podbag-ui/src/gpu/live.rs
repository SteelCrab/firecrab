//! Offscreen checks for the two surface formats and long-running updates.
use super::Gpu;
use crate::scene::ImageDraw;
use crate::{Fonts, Image, ImageData, LiveImage, PixelFormat, Rect, Scene, TextSystem, rgb};
use wgpu::TextureFormat;

fn put(scene: &mut Scene, image: LiveImage, rect: Rect) {
    let layer = &mut scene.layers[0];
    layer.live.push((
        layer.images.len(),
        ImageDraw {
            image,
            rect,
            clip: rect,
            tint: None,
        },
    ));
}

#[test]
fn a_faded_colour_glyph_matches_a_mask_on_both_surface_formats() {
    use crate::icons::{IconDef, register};
    use crate::scene::IconDraw;

    let square = |gradient| IconDef {
        fill: "M0 0H24V24H0Z",
        stroke: "",
        width: 0.,
        gradient,
    };
    register(vec![
        square(Some(Box::new(|w, h| {
            Some([226, 22, 126, 255].repeat((w * h) as usize))
        }))),
        square(None),
    ]);
    let mut scene = Scene::default();
    for (x, icon, color) in [
        (0., 0, rgb(0)),
        (5., 0, rgb(0).with_alpha(0.45)),
        (10., 1, rgb(0xe2167e).with_alpha(7. / 15.)),
    ] {
        let rect = Rect::new(x, 0., 5., 5.);
        scene.layers[0].icons.push(IconDraw {
            icon,
            rect,
            clip: rect,
            color,
        });
    }
    let mut text = TextSystem::new(Fonts::empty());
    for format in [TextureFormat::Rgba8Unorm, TextureFormat::Rgba8UnormSrgb] {
        let Some(mut gpu) = Gpu::headless_format(15, 5, format) else {
            return;
        };
        let frame = gpu.capture(&scene, &mut text.fonts, 1., rgb(0x24231f));
        let middle = &frame[2 * 15 * 4..][..60];
        assert_eq!(middle[..4], [226, 22, 126, 255]);
        assert_ne!(middle[..20], middle[20..40]);
        assert_eq!(middle[20..40], middle[40..60]);
    }
}

#[test]
fn alpha_matches_the_atlas_on_both_surface_formats() -> Result<(), String> {
    let pixels = [
        200, 70, 10, 128, 100, 235, 91, 72, 0, 0, 255, 255, 255, 23, 100, 0,
    ];
    let still = Image::register(ImageData::new(2, 2, pixels.to_vec())?);
    let image = LiveImage::new(2, 2)?;
    image.write(0, 0, 2, 2, 8, PixelFormat::Rgba, &pixels)?;
    let mut scene = Scene::default();
    let rect = Rect::new(0., 0., 4., 4.);
    scene.layers[0].images.push(ImageDraw {
        image: still,
        rect,
        clip: rect,
        tint: None,
    });
    put(&mut scene, image.clone(), Rect::new(4., 0., 4., 4.));
    let mut text = TextSystem::new(Fonts::empty());
    for format in [TextureFormat::Rgba8Unorm, TextureFormat::Rgba8UnormSrgb] {
        let Some(mut gpu) = Gpu::headless_format(8, 4, format) else {
            return Ok(());
        };
        let frame = gpu.capture(&scene, &mut text.fonts, 1., rgb(0x234567));
        assert_eq!(frame.len(), 8 * 4 * 4);
        for row in frame.as_chunks::<32>().0 {
            assert_eq!(row[..16], row[16..]);
        }
    }
    Ok(())
}

#[test]
fn a_small_upload_and_a_resize_reach_the_same_renderer() -> Result<(), String> {
    let Some(mut gpu) = Gpu::headless(8, 8) else {
        return Ok(());
    };
    let mut text = TextSystem::new(Fonts::empty());
    let image = LiveImage::new(8, 8)?;
    let mut scene = Scene::default();
    put(&mut scene, image.clone(), Rect::new(0., 0., 8., 8.));
    let mut frame = || gpu.capture(&scene, &mut text.fonts, 1., rgb(0xffffff));
    let mut expected = [0, 0, 0, 255].repeat(64);
    assert_eq!(frame(), expected);
    image.write(6, 3, 1, 1, 4, PixelFormat::Bgrx, &[2, 7, 81, 0])?;
    expected[120..124].copy_from_slice(&[81, 7, 2, 255]);
    assert_eq!(frame(), expected);
    image.resize(1, 1)?;
    image.write(0, 0, 1, 1, 4, PixelFormat::Rgba, &[99, 11, 200, 255])?;
    assert_eq!(frame(), [99, 11, 200, 255].repeat(64));
    Ok(())
}

#[test]
fn a_full_atlas_does_not_hide_a_live_picture() -> Result<(), String> {
    let Some(mut gpu) = Gpu::headless(2, 2) else {
        return Ok(());
    };
    let mut scene = Scene::default();
    let still = Image::register(ImageData::new(513, 513, vec![255; 513 * 513 * 4])?);
    for side in [513., 514.] {
        let rect = Rect::new(0., 0., side, side);
        scene.layers[0].images.push(ImageDraw {
            image: still,
            rect,
            clip: rect,
            tint: None,
        });
    }
    put(&mut scene, LiveImage::new(2, 2)?, Rect::new(0., 0., 2., 2.));
    let mut text = TextSystem::new(Fonts::empty());
    let frame = gpu.capture(&scene, &mut text.fonts, 1., rgb(0xffffff));
    assert_eq!(frame, [0, 0, 0, 255].repeat(4));
    Ok(())
}

#[test]
fn frames_stay_whole_while_another_thread_replaces_the_picture() -> Result<(), String> {
    let Some(mut gpu) = Gpu::headless(64, 64) else {
        return Ok(());
    };
    let mut text = TextSystem::new(Fonts::empty());
    let image = LiveImage::new(64, 64)?;
    let mut scene = Scene::default();
    put(&mut scene, image.clone(), Rect::new(0., 0., 64., 64.));
    let (send, receive) = std::sync::mpsc::sync_channel(0);
    let writer = std::thread::spawn(move || {
        for n in receive {
            let pixels = [n, n, n, 255].repeat(64 * 64);
            image.write(0, 0, 64, 64, 256, PixelFormat::Rgba, &pixels)?;
        }
        Ok::<_, String>(())
    });
    for n in 1..=24 {
        send.send(n).map_err(|e| e.to_string())?;
        let frame = gpu.capture(&scene, &mut text.fonts, 1., rgb(0xffffff));
        assert_eq!(frame.len(), 64 * 64 * 4);
        let shade = frame[0];
        assert!((n - 1..=n).contains(&shade));
        assert!(
            frame
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| *p == [shade, shade, shade, 255])
        );
    }
    drop(send);
    writer.join().expect("picture writer")
}

#[cfg(unix)]
fn memory() -> Result<String, String> {
    let output = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!("ps failed: {}", output.status));
    }
    Ok(format!(
        "{} KiB",
        String::from_utf8_lossy(&output.stdout).trim()
    ))
}

#[cfg(unix)]
#[test]
#[ignore = "measures a minute of GPU updates"]
fn live_frame_cost_and_memory() -> Result<(), String> {
    use std::time::{Duration, Instant};
    let (w, h) = (1920, 1200);
    let Some(mut gpu) = Gpu::headless(w, h) else {
        return Err("no headless adapter".into());
    };
    let image = LiveImage::new(w, h)?;
    let mut scene = Scene::default();
    put(
        &mut scene,
        image.clone(),
        Rect::new(0., 0., w as f32, h as f32),
    );
    let mut text = TextSystem::new(Fonts::empty());
    let view = gpu
        .device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("timing target"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.config.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        })
        .create_view(&wgpu::TextureViewDescriptor::default());
    let mut pixels = [12u8, 65, 90, 0].repeat((w * h) as usize);
    let mut frame = |width, height| -> Result<(), String> {
        pixels[0] = pixels[0].wrapping_add(1);
        image.write(
            0,
            0,
            width,
            height,
            width as usize * 4,
            PixelFormat::Bgrx,
            &pixels,
        )?;
        gpu.draw(&view, &scene, &mut text.fonts, 1., rgb(0));
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|e| e.to_string())?;
        Ok(())
    };
    frame(w, h)?;
    for (width, height) in [(w, h), (200, 200)] {
        let start = Instant::now();
        for _ in 0..30 {
            frame(width, height)?;
        }
        println!(
            "{width}x{height} BGRX write and completed frame: {:?} mean",
            start.elapsed() / 30
        );
    }
    let start = Instant::now();
    for seconds in [5, 60] {
        while start.elapsed() < Duration::from_secs(seconds) {
            let tick = Instant::now();
            frame(200, 200)?;
            std::thread::sleep(Duration::from_millis(33).saturating_sub(tick.elapsed()));
        }
        println!("RSS at {seconds}s: {}", memory()?);
    }
    Ok(())
}
