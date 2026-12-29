use super::*;

pub(super) fn line(ui: &mut Ui, at: Rect, line: &crate::guest::apps::install::Progress) {
    let style = ui.style().with_size(12.);
    let text = cut(ui, &line.text, at.w, style);
    ui.label(at, &text, style, ui.theme.ink2);
    if line.fraction.is_some() {
        bar(ui, at, line.fraction, false);
    }
}

pub(super) fn bar(ui: &mut Ui, at: Rect, fraction: Option<f32>, working: bool) {
    let h = if at.h >= 36. { 6. } else { 3. };
    let rail = Rect::new(at.x, at.bottom() - h, at.w, h);
    let fill = rail.with_w(rail.w * fraction.unwrap_or(1.).clamp(0., 1.));
    ui.p.rounded(rail, h / 2., ui.theme.line);
    ui.p.rounded(fill, h / 2., ui.theme.ink);
    if (working || fraction.is_none()) && !crate::settings::reduced_motion() {
        use std::time::Instant;
        static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        let t = ui
            .now()
            .saturating_duration_since(*START.get_or_init(|| ui.now()))
            .as_secs_f32();
        let band = Rect::new(
            fill.x + fill.w * ((t / 1.4).fract() * 1.3 - 0.3),
            fill.y,
            fill.w * 0.3,
            h,
        );
        ui.clip(fill, |ui| ui.p.rounded(band, h / 2., ui.theme.muted));
        ui.repaint();
    }
}

pub(super) fn compact(ui: &mut Ui, at: Rect, name: &str, line: &crate::session::imports::Meter) {
    use crate::look::grid::Caption;
    let small = ui.style().with_size(11.5);
    let body = at.inset(0., 0., 0., 4.);
    let detail = if line.percent.is_empty() {
        &line.text
    } else {
        &line.percent
    };
    let full = format!("{name} · {} {}", line.text, line.percent);
    let short = format!("{name} · {detail}");
    let text = if ui.text(&full, small).width <= body.w {
        full
    } else {
        short
    };
    let cropped = cut(ui, &text, body.w, small);
    ui.caption(body, &cropped, small, ui.theme.ink2);
    bar(ui, at, line.fraction, line.working);
}

pub(super) fn logo(ui: &mut Ui, at: Rect, distro: &Distro, dark: bool, fraction: f32) {
    let id = if distro.logo == crate::distro::Logo::Linux {
        Icon::Box.id()
    } else {
        Icon::logo(distro.logo)
    };
    if fraction < 1. {
        ui.p.icon(id, at, ui.theme.line);
    }
    if fraction > 0. {
        let mut clip = at;
        let clip = clip.cut_bottom(at.h * fraction);
        ui.clip(clip, |ui| ui.p.icon(id, at, rgb(distro.color(dark))));
    }
}
