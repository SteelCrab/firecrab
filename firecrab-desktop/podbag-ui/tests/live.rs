use podbag_ui::testing::Harness;
use podbag_ui::ui::{Theme, Ui, UiApp, UiView};
use podbag_ui::{Cx, Image, ImageData, LiveImage, PixelFormat, Rect};

struct Picture {
    image: LiveImage,
    still: Image,
}

impl UiApp for Picture {
    type Message = ();
    fn ui(&mut self, ui: &mut Ui) {
        let rect = Rect::new(1.25, 1., 4., 4.);
        ui.p.live_image(&self.image, rect);
        ui.p.image(self.still, Rect::new(7.25, 1., 4., 4.));
        ui.p.image(self.still, Rect::new(1., 7., 4., 4.));
        ui.p.clip(Rect::new(2., 8., 2., 2.), |p| {
            p.live_image(&self.image, Rect::new(1., 7., 4., 4.));
        });
        ui.p.live_image(&self.image, Rect::new(7., 7., 4., 4.));
        ui.p.image(self.still, Rect::new(7., 7., 4., 4.));
    }

    fn message(&mut self, _: (), _: &mut Cx) {}
    fn theme(&self, _: bool) -> Theme {
        Theme::light()
    }
}

#[test]
fn updates_clip_and_layer_order_survive_a_second_frame() -> Result<(), String> {
    for scale in [1, 2] {
        let image = LiveImage::new(4, 4)?;
        let mut px = [0, 0, 0, 255].repeat(16);
        for y in 1..3 {
            px[y * 16 + 4..y * 16 + 12].copy_from_slice(&[23, 71, 230, 255].repeat(2));
        }
        let still = Image::register(ImageData::new(4, 4, px)?);
        image.write(
            1,
            1,
            2,
            2,
            8,
            PixelFormat::Bgrx,
            &[230, 71, 23, 0].repeat(4),
        )?;
        let app = Picture {
            image: image.clone(),
            still,
        };
        let mut h = Harness::new(UiView::new(app), 12., 12.);
        let Some((w, _, first)) = h.capture(scale as f32) else {
            return Ok(());
        };
        let at = |x: u32, y: u32| ((y * w + x) * 4) as usize;
        let left = (1.25 * scale as f32).round() as u32;
        for y in scale..5 * scale {
            for x in left..left + 4 * scale {
                let a = at(x, y);
                let b = at(x + 6 * scale, y);
                assert_eq!(&first[a..a + 4], &first[b..b + 4]);
            }
        }
        if scale == 1 {
            let a = at(2, 2);
            assert_eq!(&first[a..a + 4], &[23, 71, 230, 255]);
        }
        image.write(
            0,
            0,
            4,
            4,
            16,
            PixelFormat::Rgba,
            &[200, 13, 60, 255].repeat(16),
        )?;
        let (_, _, second) = h.capture(scale as f32).expect("the same adapter");
        for (x, y) in [(left, scale), (2 * scale, 8 * scale)] {
            let a = at(x, y);
            assert_eq!(&second[a..a + 4], &[200, 13, 60, 255]);
        }
        for (x, y) in [
            (scale, 7 * scale),
            (4 * scale, 9 * scale),
            (8 * scale, 8 * scale),
        ] {
            let a = at(x, y);
            assert_eq!(&first[a..a + 4], &second[a..a + 4]);
        }
    }
    Ok(())
}
