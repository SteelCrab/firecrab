use super::*;
use podbag_ui::Color;

#[derive(Default)]
pub(super) struct Arrow {
    from: Option<Point>,
    target: Option<Point>,
    started: Option<Instant>,
    click: Option<Instant>,
    down: bool,
}

fn ease(t: f32) -> f32 {
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..12 {
        let a = (lo + hi) * 0.5;
        let b = 1. - a;
        let x = 3. * a * b * (0.23 * b + 0.32 * a) + a * a * a;
        if x < t {
            lo = a;
        } else {
            hi = a;
        }
    }
    1. - (1. - hi).powi(3)
}

impl Arrow {
    fn position(&self, now: Instant, target: Point) -> Point {
        if let (Some(old), Some(start)) = (self.from, self.started) {
            let elapsed = now.saturating_duration_since(start).as_secs_f32();
            if elapsed < 0.12 {
                let p = ease(elapsed / 0.12);
                return Point::new(
                    old.x + (target.x - old.x) * p,
                    old.y + (target.y - old.y) * p,
                );
            }
        }
        target
    }
    pub fn show(
        &mut self,
        ui: &mut Ui,
        r: Rect,
        picture: &Picture,
        cursor: screen::Pointer,
        name: &str,
        color: Color,
    ) {
        let goal = Point::new(
            r.x + f32::from(cursor.x) * r.w / f32::from(picture.w),
            r.y + f32::from(cursor.y) * r.h / f32::from(picture.h),
        );
        let now = ui.now();
        let reduced = crate::settings::reduced_motion();
        if self.target != Some(goal) {
            self.from = self.target.map(|p| self.position(now, p));
            self.target = Some(goal);
            self.started = (!reduced && self.from.is_some()).then_some(now);
        }
        let p = self.position(now, goal);
        if p != goal {
            ui.repaint_at(now + FRAME);
        }
        if cursor.pressed && !self.down {
            self.click = Some(now);
        }
        self.down = cursor.pressed;
        ui.on_layer(layer::POPUP, |ui| {
            ui.clip(r, |ui| {
                if let Some(start) = self.click {
                    let t = now.saturating_duration_since(start).as_secs_f32() / 0.2;
                    if t < 1. {
                        let alpha = if reduced { 1. } else { 1. - t };
                        ui.p.bordered(
                            Rect::new(p.x - 12., p.y - 12., 24., 24.),
                            12.,
                            Color::TRANSPARENT,
                            2.,
                            color.with_alpha(alpha),
                        );
                        ui.repaint_at(if reduced {
                            start + Duration::from_millis(200)
                        } else {
                            now + FRAME
                        });
                    } else {
                        self.click = None;
                    }
                }
                let arrow = Rect::new(p.x - 1., p.y - 1., 21., 21.);
                ui.p.icon(Icon::AgentPointer.id(), arrow.expand(1.5), rgb(0xffffff));
                ui.p.icon(Icon::AgentPointer.id(), arrow, color);
                let style = ui.style().with_size(11.5).weight(500);
                let width = ui.text(name, style).width.ceil() + 14.;
                let x = if p.x + width + 16. > r.right() {
                    p.x - width - 5.
                } else {
                    p.x + 15.
                };
                let y = if p.y + 36. > r.bottom() {
                    p.y - 22.
                } else {
                    p.y + 16.
                };
                let tag = Rect::new(x, y, width, 19.);
                ui.p.rounded(tag, 5., color);
                ui.label(tag.pad(7., 0.), name, style, rgb(0x151414));
            })
        });
    }
}
