use super::keys::Keyboard;
use super::*;
use podbag_ui::winit::event::Ime;
use podbag_ui::{LiveImage, PixelFormat, Raw, RawButton};

#[derive(Default)]
pub(super) struct Device {
    image: Option<LiveImage>,
    updated: Option<Instant>,
    pending: Vec<screen::Rect>,
    keys: Keyboard,
    wheel: (f32, f32),
    point: Option<(u16, u16)>,
    last_point: Option<(u16, u16)>,
    moved: Option<Instant>,
    preedit: String,
    pub paste: usize,
}

fn pixel(area: Rect, pos: Point, size: (u16, u16)) -> (u16, u16) {
    let axis = |offset: f32, span: f32, n: u16| {
        ((offset / span * f32::from(n)) as u16).min(n.saturating_sub(1))
    };
    (
        axis(pos.x - area.x, area.w, size.0),
        axis(pos.y - area.y, area.h, size.1),
    )
}

impl Device {
    pub fn release(&mut self, screens: &mut Screens, vm: &str) {
        screens.release_where(vm, |tab| tab.is_none());
        screens.stop_paste(vm);
        self.keys = Keyboard::default();
        self.wheel = (0., 0.);
        self.preedit.clear();
        self.point = None;
        self.last_point = None;
        self.moved = None;
        self.paste = 0;
    }

    pub fn upload(&mut self, picture: &Picture, now: Instant) -> Result<Option<Instant>, String> {
        let (w, h) = (u32::from(picture.w), u32::from(picture.h));
        let resize = self.image.as_ref().is_none_or(|im| im.size() != (w, h));
        if !resize {
            for rect in &picture.changed {
                if self.pending.len() > 600 {
                    break;
                }
                if !self.pending.contains(rect) {
                    self.pending.push(*rect);
                }
            }
            if self.pending.is_empty() {
                return Ok(None);
            }
            if let Some(last) = self.updated
                && now < last + FRAME
            {
                return Ok(Some(last + FRAME));
            }
        }
        let surface = match &self.image {
            Some(image) => {
                if resize {
                    image.resize(w, h)?;
                }
                image
            }
            None => self.image.insert(LiveImage::new(w, h)?),
        };
        let stride = w as usize * 4;
        if resize || self.pending.len() > 600 {
            surface.write(0, 0, w, h, stride, PixelFormat::Bgrx, &picture.bgrx)?;
            self.pending.clear();
        } else {
            for r in self.pending.drain(..) {
                let start = usize::from(r.y) * stride + usize::from(r.x) * 4;
                let bytes = picture.bgrx.get(start..).unwrap_or_default();
                surface.write(
                    r.x.into(),
                    r.y.into(),
                    r.w.into(),
                    r.h.into(),
                    stride,
                    PixelFormat::Bgrx,
                    bytes,
                )?;
            }
        }
        self.updated = Some(now);
        Ok(None)
    }

    pub fn size(&self) -> Option<(u16, u16)> {
        let (w, h) = self.image.as_ref()?.size();
        Some((w as u16, h as u16))
    }

    pub fn paint(&self, ui: &mut Ui, at: Rect) {
        if let Some(image) = &self.image {
            ui.p.live_image(image, at);
        }
    }

    fn flush(&mut self, screens: &mut Screens, vm: &str, now: Instant) {
        if let Some((x, y)) = self.point.take() {
            self.last_point = Some((x, y));
            screens.point(vm, x, y);
            self.moved = Some(now);
        }
    }

    pub fn input(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        vm: &str,
        area: Rect,
        size: (u16, u16),
    ) -> bool {
        let id = frame_id(vm);
        let now = ui.now();
        let mut valid = true;
        let focused = ui.has_focus(id);
        if focused {
            ui.p.scroll_region(area, id);
        }
        for event in ui.raw_input(id, area) {
            match event {
                Raw::Blur => self.release(screens, vm),
                Raw::Move(pos) => {
                    if focused {
                        self.point = Some(pixel(area, pos, size));
                    }
                }
                Raw::Button { button, down, pos } => {
                    // A drag ends at its last coordinate, also outside the picture.
                    let point = pixel(area, pos, size);
                    if down || self.last_point != Some(point) {
                        self.point = Some(point);
                        self.flush(screens, vm, now);
                    } else {
                        self.point = None;
                    }
                    let name = match button {
                        RawButton::Primary => "left",
                        RawButton::Secondary => "right",
                        RawButton::Middle => "middle",
                    };
                    screens.button(vm, name, down);
                }
                Raw::Key { key, down } => {
                    if down && let Some(text) = self.keys.composed(&key) {
                        self.keys
                            .release_modifiers(|sym, pressed| screens.key(vm, sym, pressed));
                        screens.text(vm, text);
                        continue;
                    }
                    if down
                        && !key.mods.alt_key()
                        && key.letter == Some('v')
                        && podbag_ui::shortcut_modifier(key.mods)
                        && let Some(value) = ui.p.clipboard().read().filter(|s| !s.is_empty())
                    {
                        if screens.paste(vm, &value) {
                            self.keys
                                .release_modifiers(|sym, pressed| screens.key(vm, sym, pressed));
                            self.paste = value.replace("\r\n", "\n").chars().count().div_ceil(2000);
                        } else {
                            valid = false;
                        }
                        continue;
                    }
                    self.keys
                        .stroke(&key, down, cfg!(target_os = "macos"), |sym, pressed| {
                            screens.key(vm, sym, pressed)
                        });
                }
                Raw::Ime(Ime::Preedit(value, _)) => self.preedit = value,
                Raw::Ime(Ime::Commit(value)) => {
                    self.preedit.clear();
                    screens.text(vm, &value);
                }
                Raw::Ime(Ime::Disabled) => self.preedit.clear(),
                Raw::Ime(Ime::Enabled) => (),
            }
        }
        if !focused {
            self.point = None;
            return valid;
        }
        if self.point.is_some() {
            if let Some(last) = self.moved
                && now < last + FRAME
            {
                ui.repaint_at(last + FRAME);
            } else {
                self.flush(screens, vm, now);
            }
        }
        // The toolkit combines wheel lines and trackpad pixels in one pixel delta.
        const NOTCH: f32 = 36.;
        let (dx, dy) = ui.take_scroll_xy(id, NOTCH);
        if dx != 0. || dy != 0. {
            self.wheel.0 -= dx;
            self.wheel.1 -= dy;
            let mut x = (self.wheel.0 / NOTCH).clamp(-6400., 6400.) as i32;
            let mut y = (self.wheel.1 / NOTCH).clamp(-6400., 6400.) as i32;
            self.wheel.0 %= NOTCH;
            self.wheel.1 %= NOTCH;
            while x != 0 || y != 0 {
                let (a, b) = (x.clamp(-100, 100), y.clamp(-100, 100));
                screens.scroll(vm, a, b);
                x -= a;
                y -= b;
            }
        }
        if !self.preedit.is_empty() {
            let p = ui
                .pointer()
                .unwrap_or(Point::new(area.x + area.w / 2., area.y + area.h / 2.));
            let style = ui.style();
            let width = (ui.text(&self.preedit, style).width.ceil() + 20.).min(area.w);
            let x = (p.x + 6.).min(area.right() - width).max(area.x);
            let y = (p.y + 12.).min(area.bottom() - 27.).max(area.y);
            let field = Rect::new(x, y, width, 27.);
            ui.on_layer(layer::POPUP, |ui| {
                ui.p.bordered(field, 6., ui.theme.surface, 1., ui.theme.line);
                ui.label(field.pad(8., 0.), &self.preedit, style, ui.theme.ink);
            });
        }
        valid
    }
}

pub(super) fn window(cx: &Cx) -> (bool, bool) {
    (cx.window_seen(), cx.window_focused())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_past_the_edges_stays_on_the_last_pixel() {
        let r = Rect::new(10., 30., 400., 250.);
        assert_eq!(pixel(r, Point::new(-10., 300.), (1280, 800)), (0, 799));
        assert_eq!(pixel(r, Point::new(410., 30.), (1280, 800)), (1279, 0));
        assert_eq!(pixel(r, Point::new(210., 155.), (1280, 800)), (640, 400));
    }

    #[test]
    fn thirty_seconds_of_changes_reuse_one_image_and_unchanged_frames_need_no_wake() {
        let mut d = Device::default();
        let mut picture = Picture {
            w: 32,
            h: 16,
            bgrx: Arc::from(vec![0; 32 * 16 * 4]),
            changed: vec![],
        };
        let start = Instant::now();
        assert!(d.upload(&picture, start).unwrap().is_none());
        let handle = d.image.as_ref().unwrap().clone();
        for i in 1..=1800 {
            let now = start + FRAME * i;
            let patch = screen::Rect {
                x: 1,
                y: 2,
                w: 3,
                h: 4,
            };
            picture.changed = vec![patch];
            assert_eq!(d.upload(&picture, now - FRAME / 2).unwrap(), Some(now));
            picture.changed.clear();
            assert_eq!(d.upload(&picture, now).unwrap(), None);
            assert!(d.pending.is_empty());
            assert!(d.pending.capacity() <= 4);
            assert_eq!(d.upload(&picture, now).unwrap(), None);
        }
        picture.w = 16;
        d.upload(&picture, start + FRAME * 1801).unwrap();
        assert_eq!(handle.size(), (16, 16));
    }
}
