use super::{colour::ink, marks, visibility::seen_parts};
use crate::scene::Texts;
use crate::scene::{Kind, Point, Shape, fit};
use podbag_ui::ui::Ui;
use podbag_ui::{Color, Image, ImageData, Rect, TextStyle};
use std::sync::OnceLock;

pub(super) struct Stage<T> {
    pub area: Rect,
    pub words: T,
    pub dark: bool,
    pub ai: bool,
}

fn crab(density: f32, opacity: f32) -> Option<Image> {
    const PNG: [&[u8]; 3] = [
        include_bytes!("../../../assets/scene/crab@1.png"),
        include_bytes!("../../../assets/scene/crab@2.png"),
        include_bytes!("../../../assets/scene/crab@3.png"),
    ];
    static IMAGES: [[OnceLock<Option<Image>>; 10]; 3] =
        [const { [const { OnceLock::new() }; 10] }; 3];
    let size = density.ceil().clamp(1., 3.) as usize - 1;
    let tenth = (opacity.clamp(0., 1.) * 10.).round() as usize;
    if tenth == 0 {
        return None;
    }
    *IMAGES[size][tenth - 1].get_or_init(|| {
        let mut data = ImageData::from_png(PNG[size]).ok()?;
        if tenth < 10 {
            for pixel in data.rgba.as_chunks_mut::<4>().0 {
                pixel[3] = ((usize::from(pixel[3]) * tenth + 5) / 10) as u8;
            }
        }
        Some(Image::register(data))
    })
}

pub(super) fn install() {
    crab(1., 1.);
}

fn font(name: &str, scale: f64) -> TextStyle {
    let size = match name {
        "h" => 16.,
        "s" => 11.,
        "tiny" => 10.,
        "m" => 11.5,
        "m2" | "t" | "t2" => 10.5,
        _ => 12.5,
    };
    let style = TextStyle::new((size * scale) as f32);
    match name {
        "b" => style.weight(600),
        "h" => style.weight(650),
        "m" | "m2" => style.mono(),
        _ => style,
    }
}

pub(super) fn fitted(
    ui: &mut Ui,
    text: &str,
    style: TextStyle,
    room: f32,
) -> podbag_ui::TextLayout {
    let (value, size) = fit(text, style.size.into(), room.into(), |value, size| {
        ui.text(value, style.with_size(size as f32)).width.into()
    });
    ui.text(&crate::look::isolate(&value), style.with_size(size as f32))
}

impl<T: Texts> Stage<T> {
    pub(super) fn draw(&self, ui: &mut Ui, shapes: &[Shape]) {
        ui.clip(self.area, |ui| {
            // Boxes are batched before pictures and glyphs, even when drawn later.
            let front = |s: &Shape| match s.kind {
                Kind::Rect {
                    w,
                    h,
                    fill: "page" | "sunken" | "term",
                    ..
                } if s.opacity > 0. => Some((self.rect(s.x, s.y, w, h), s.opacity as f32)),
                _ => None,
            };
            let mut fronts = shapes.iter().rev().filter_map(front).collect::<Vec<_>>();
            for shape in shapes {
                if front(shape).is_some() {
                    fronts.pop();
                }
                self.paint(ui, shape, &fronts);
            }
        })
    }

    fn rect(&self, x: f64, y: f64, w: f64, h: f64) -> Rect {
        let k = self.area.w / 600.;
        Rect::new(
            self.area.x + x as f32 * k,
            self.area.y + y as f32 * k,
            w as f32 * k,
            h as f32 * k,
        )
    }

    fn paint(&self, ui: &mut Ui, s: &Shape, fronts: &[(Rect, f32)]) {
        let (x, y) = (s.x, s.y);
        let k = self.area.w / 600.;
        let px = |n: f64| n as f32 * k;
        let c = |name| ink(name, self.dark, self.ai).with_alpha(s.opacity as f32);
        match s.kind {
            Kind::Rect {
                w,
                h,
                round,
                fill,
                edge,
                width,
                dashed,
            } => {
                let r = self.rect(x, y, w, h);
                if dashed.is_empty() {
                    let d = px(width);
                    ui.p.bordered(r.pad(-d / 2., -d / 2.), px(round), c(fill), d, c(edge))
                } else {
                    ui.p.rounded(r, px(round), c(fill));
                    self.line(
                        ui,
                        &[[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]],
                        1.,
                        width,
                        dashed,
                        c(edge),
                    )
                }
            }
            Kind::Line {
                ref points,
                part,
                colour,
                width,
                dashed,
            } => self.line(ui, points, part, width, dashed, c(colour)),
            Kind::Dot {
                radius,
                fill,
                edge,
                width,
            } => {
                let r = radius + width / 2.;
                ui.p.bordered(
                    self.rect(x - r, y - r, 2. * r, 2. * r),
                    px(r),
                    c(fill),
                    px(width),
                    c(edge),
                );
            }
            Kind::Text {
                style,
                colour,
                align,
                room,
                ..
            } => {
                let layout = fitted(
                    ui,
                    &s.label(&self.words),
                    font(style, s.scale * f64::from(k)),
                    px(room),
                );
                let at = self.rect(x, y, 0., 0.);
                let offset = match align {
                    "middle" => layout.width / 2.,
                    "end" => layout.width,
                    _ => 0.,
                };
                let r = Rect::new(
                    at.x - offset,
                    at.y - layout.baseline,
                    layout.width,
                    layout.height,
                );
                label(ui, r, fronts, |ui, a| {
                    ui.p.draw_text(&layout, r.x, r.y, c(colour).with_alpha(a))
                })
            }
            Kind::Crab { size } => {
                let r = self.rect(x - size / 2., y - size / 2., size, size);
                label(ui, r, fronts, |ui, a| {
                    if let Some(image) = crab(ui.p.scale() * px(size) / 40., a * s.opacity as f32) {
                        ui.p.image(image, r)
                    }
                })
            }
            Kind::Logo {
                name,
                colour,
                size,
                lit,
            } => {
                let at = self.rect(x, y, size, size);
                let draw = |ui: &mut Ui, ink: Color| {
                    if name == "podbag" {
                        crate::icons::podbag(ui.p, at, ink.a);
                    } else if let Some(mark) = crate::marks::Mark::named(name) {
                        mark.paint(ui.p, at, self.dark, ink);
                    } else if let Some(id) = marks::id(name) {
                        ui.p.icon(id, at, ink);
                    }
                };
                label(ui, at, fronts, |ui, a| {
                    if lit < 1. {
                        draw(ui, c("faint").with_alpha(a))
                    }
                    if lit > 0. {
                        draw(ui, c(colour).with_alpha(a * lit as f32))
                    }
                })
            }
            Kind::Sign {
                name,
                w,
                h,
                colour,
                stroke,
                fill,
            } => {
                let r = self.rect(x, y, w, h);
                let unit = px(s.scale);
                match name {
                    "top8" | "top10" | "top12" | "sidebar" => {
                        let radius = unit
                            * match name {
                                "top8" => 8.,
                                "top10" => 10.,
                                _ => 12.,
                            };
                        let extra = if name == "sidebar" { radius } else { 0. };
                        ui.p.clip(r, |p| {
                            p.rounded(
                                Rect::new(r.x, r.y, r.w + extra, r.h + radius),
                                radius,
                                c(fill),
                            )
                        })
                    }
                    "cylinder" => {
                        let cap = r.with_h(18. * unit);
                        ui.p.bordered(
                            r.translate(0., cap.h / 2.).with_h(r.h - cap.h / 2.),
                            cap.h / 2.,
                            c("page"),
                            unit,
                            c(colour),
                        );
                        ui.p.bordered(cap, cap.h / 2., c("page"), unit, c(colour));
                        if fill != "page" {
                            ui.p.rounded(cap, cap.h / 2., c(fill))
                        }
                    }
                    "pointer" | "arrow" => {
                        let edge = if name == "pointer" {
                            "pointer-edge"
                        } else {
                            "arrow-edge"
                        };
                        let r = self.rect(x - w / 16., y - h / 16., 1.5 * w, 1.5 * h);
                        mark(ui, fronts, edge, r, c("page"));
                        mark(ui, fronts, name, r, c(colour));
                    }
                    "tick" | "cross" | "verified" | "closeX" => mark(
                        ui,
                        fronts,
                        name,
                        r.translate(-r.w / 2., -r.h / 2.),
                        c(colour),
                    ),
                    _ => {
                        let id = match name {
                            "box" if self.ai => "ai-box",
                            "globe" if self.ai => "ai-globe",
                            "plus" if stroke == 2. => "plus-bold",
                            "doc" if stroke == 2. => "doc-bold",
                            _ => name,
                        };
                        mark(ui, fronts, id, r, c(colour))
                    }
                }
            }
            Kind::Group { .. } => {}
        }
    }

    fn line(
        &self,
        ui: &mut Ui,
        points: &[Point],
        part: f64,
        width: f64,
        dashed: &str,
        colour: Color,
    ) {
        let len =
            |pair: &[Point]| (pair[1][0] - pair[0][0]).abs() + (pair[1][1] - pair[0][1]).abs();
        let mut left = points.windows(2).map(len).sum::<f64>() * part;
        let mut pattern = dashed
            .split_whitespace()
            .filter_map(|s| s.parse::<f64>().ok());
        let dash = if part >= 1. {
            pattern.next().unwrap_or(f64::INFINITY)
        } else {
            f64::INFINITY
        };
        let gap = pattern.next().unwrap_or_default();
        let d = width / 2.;
        for pair in points.windows(2) {
            let [x, y] = pair[0];
            let length = len(pair);
            let end = left.min(length);
            let mut start = 0.;
            while start < end {
                let point = |i: usize, n: f64| (pair[1][i] - pair[0][i]) * n / length;
                let stop = (start + dash).min(end);
                let a = point(0, start);
                let b = point(1, start);
                let dx = point(0, stop) - a;
                let dy = point(1, stop) - b;
                let r = self.rect(
                    x + a + dx.min(0.) - d,
                    y + b + dy.min(0.) - d,
                    dx.abs() + width,
                    dy.abs() + width,
                );
                ui.p.rounded(r, r.w.min(r.h) / 2., colour);
                start = stop + gap;
            }
            left -= length;
            if left <= 0. {
                break;
            }
        }
    }
}

fn mark(ui: &mut Ui, fronts: &[(Rect, f32)], name: &str, r: Rect, colour: Color) {
    if let Some(id) = marks::id(name) {
        label(ui, r, fronts, |ui, a| {
            ui.p.icon(id, r, colour.with_alpha(a))
        })
    }
}

fn label(ui: &mut Ui, r: Rect, fronts: &[(Rect, f32)], draw: impl Fn(&mut Ui, f32)) {
    if !fronts.iter().any(|(front, _)| {
        let cut = r.intersect(front);
        cut.w > 0. && cut.h > 0.
    }) {
        draw(ui, 1.);
        return;
    }
    for (piece, strength) in seen_parts(r, fronts) {
        ui.clip(piece, |ui| draw(ui, strength));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;
    use crate::scene::{KEYS, Scene};
    use podbag_ui::{TextSystem, load_fonts};

    #[test]
    fn a_faded_crab_keeps_the_colour_of_its_eyes_and_shell() {
        let image = crab(1., 0.3).unwrap().data();
        let pixel = |x: usize, y: usize| {
            let i = (y * image.width as usize + x) * 4;
            &image.rgba[i..i + 4]
        };
        let eye = pixel(17, 19);
        let shell = pixel(20, 24);
        assert_ne!(&eye[..3], &shell[..3]);
        assert_eq!((eye[3], shell[3]), (76, 76));
        assert_eq!(crab(1., 0.34), crab(1., 0.3));
    }

    #[test]
    fn every_label_fits_at_the_narrowest_width_in_each_available_language() {
        let mut fonts = TextSystem::new(load_fonts());
        for lang in Lang::available() {
            let words = crate::words::Words { lang };
            for key in KEYS {
                let scene = Scene::new(key).unwrap();
                for step in 0..scene.steps.len() {
                    let first = f64::from(scene.steps[step].0);
                    let last = scene.still(step);
                    for t in [(first + last) / 2., last] {
                        for s in scene.at(t) {
                            let Kind::Text { style, room, .. } = s.kind else {
                                continue;
                            };
                            let label = s.label(&words);
                            assert!(!label.starts_with("scene."), "{key} {label}");
                            let k = 330. / 600.;
                            let style = font(style, s.scale * k);
                            let measure = |text: &str, size: f64| {
                                f64::from(
                                    fonts.layout(text, style.with_size(size as f32), None).width,
                                )
                            };
                            let (short, size) = fit(&label, style.size.into(), room * k, measure);
                            assert!(size >= 9.5);
                            let width = fonts
                                .layout(&short, style.with_size(size as f32), None)
                                .width;
                            assert!(
                                f64::from(width) <= room * k + 0.01,
                                "{lang:?} {key} {short}"
                            );
                        }
                    }
                }
            }
        }
    }
}
