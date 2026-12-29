//! A demonstration advances only between adjacent, visible frames.

use super::*;
use crate::demo::{self, Stage, State, Target, ThingKind};
use std::time::{Duration, Instant};

pub(super) struct Player {
    film: demo::Film,
    seconds: f32,
    last: Option<Instant>,
    playing: bool,
    folded: bool,
    pub(super) choice: Option<bool>,
    reduced: bool,
    seen: bool,
}

impl Player {
    pub(super) fn new(
        command: &crate::commands::Command,
        w: Words,
        settings: &crate::settings::Settings,
    ) -> Self {
        let film = demo::film(command, w, |key| {
            w.lang
                .get(key)
                .or_else(|| Words::EN.lang.get(key))
                .unwrap_or_default()
        });
        let reduced = crate::settings::reduced_motion();
        let seen = settings.seen_films.contains(&command.path);
        let folded = crate::service::is_resource(&command.path)
            || settings.folded(&command.path)
            || !settings.films && !settings.open_films.contains(&command.path);
        Self {
            film,
            seconds: 0.,
            last: None,
            playing: !folded && !reduced && !seen && settings.films,
            choice: None,
            folded,
            reduced,
            seen,
        }
    }

    pub(super) fn language(&mut self, cmd: &crate::commands::Command, w: Words) {
        self.film = demo::film(cmd, w, |key| {
            w.lang
                .get(key)
                .or_else(|| Words::EN.lang.get(key))
                .unwrap_or_default()
        });
        self.seconds = self.seconds.min(self.film.length());
    }

    pub(super) fn motion(&mut self, reduced: bool) {
        self.reduced = reduced;
        if reduced {
            self.pause();
        }
    }

    pub(super) fn pause(&mut self) {
        self.playing = false;
        self.last = None;
    }

    fn tick(&mut self, now: Instant) {
        if !self.playing {
            return;
        }
        if let Some(last) = self.last.replace(now) {
            let elapsed = now.saturating_duration_since(last).as_secs_f32();
            if elapsed <= 0.5 {
                self.seconds = (self.seconds + elapsed).min(self.film.length());
            }
        }
        if self.seconds >= self.film.length() {
            self.pause();
        }
    }

    pub(super) fn title_button(&mut self, ui: &mut Ui, head: &mut Rect, w: Words) {
        if !self.folded {
            return;
        }
        let duration = w.count("unit.seconds", self.film.length().ceil() as u64);
        let label = format!("{} · {duration}", w.t("demo.title"));
        if look::icon_button(
            ui,
            Id::of("film-open"),
            head.cut_right(36.).center(28., 28.),
            Icon::Play,
            &label,
            false,
            true,
        ) {
            self.folded = false;
            self.choice = Some(false);
            self.playing = !self.reduced;
            ui.repaint();
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        at: &mut Rect,
        w: Words,
        dark: bool,
        visible: bool,
    ) -> bool {
        let t = ui.theme;
        let length = self.film.length();
        if self.folded {
            return false;
        }
        let panel = at.with_h(206.);
        at.y += panel.h + 16.;
        ui.p.rounded(panel, 10., t.sunken);
        let shown = visible && ui.p.current_clip().intersect(&panel).h > 0.;
        if !shown {
            self.pause();
            return false;
        }
        self.tick(ui.now());
        let frame = self.film.at(self.seconds);
        let mut inner = panel.pad(14., 8.);
        let mut controls = inner.cut_bottom(28.);
        let caption = inner.cut_bottom(38.);
        paint(ui, inner, &frame, w, dark);
        let steps = self.film.steps();
        let label = &steps[frame.step].caption;
        let layout = ui.p.layout_wrapped(
            label,
            ui.style().with_size(12.5).line_height(17.),
            caption.w,
        );
        ui.p.draw_text(
            &layout,
            caption.x + (caption.w - layout.width) / 2.,
            caption.y + (caption.h - layout.height) / 2.,
            t.ink2,
        );
        if look::icon_button(
            ui,
            Id::of("film-fold"),
            controls.cut_right(28.),
            Icon::Close,
            w.t("scene.card.fold"),
            false,
            true,
        ) {
            self.folded = true;
            self.choice = Some(true);
            self.pause();
            ui.repaint();
            return false;
        }
        if self.reduced {
            let index = frame.step;
            let previous = index.saturating_sub(1);
            let next = (index + 1).min(steps.len() - 1);
            for (n, icon, key, button) in [
                (previous, Icon::Left, "guide.back", controls.cut_left(28.)),
                (next, Icon::Right, "guide.next", controls.cut_right(28.)),
            ] {
                if look::icon_button(
                    ui,
                    Id::of(("step", key)),
                    button,
                    icon,
                    w.t(key),
                    false,
                    n != index,
                ) {
                    self.seconds = steps.get(n + 1).map_or(length, |step| step.from - 0.001);
                    ui.repaint();
                }
            }
            let text = format!("{} / {}", index + 1, steps.len());
            ui.label(controls.center(50., 28.), &text, ui.style(), t.muted);
        } else {
            let (icon, key) = if self.playing {
                (Icon::Pause, "film.pause")
            } else if self.seconds >= length {
                (Icon::Again, "scene.card.again")
            } else {
                (Icon::Play, "film.play")
            };
            if look::icon_button(
                ui,
                Id::of("film-play"),
                controls.cut_left(28.),
                icon,
                w.t(key),
                false,
                true,
            ) {
                if self.playing {
                    self.pause();
                } else {
                    if self.seconds >= length {
                        self.seconds = 0.;
                    }
                    self.playing = true;
                }
                ui.repaint();
            }
            let clock = |n: f32| format!("{}:{:02}", n as u32 / 60, n as u32 % 60);
            let text = format!("{} / {}", clock(self.seconds), clock(length));
            ui.label(
                controls.cut_right(88.),
                &text,
                ui.style().with_size(11.5).mono(),
                t.muted,
            );
            self.seek(ui, controls.pad(10., 0.), w);
        }
        if self.playing {
            ui.repaint_at(ui.now() + Duration::from_micros(16667));
        }
        if !self.seen && self.seconds >= length {
            self.seen = true;
            return true;
        }
        false
    }

    fn seek(&mut self, ui: &mut Ui, row: Rect, w: Words) {
        let id = Id::of("film-seek");
        let length = self.film.length();
        ui.p.hitbox(row, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Group, row, 5.);
        ui.tooltip(id, row, w.t("film.seek"));
        let mut to = None;
        if (ui.is_active(id) || ui.released(id))
            && let Some(point) = ui.pointer()
        {
            to = Some((point.x - row.x) / row.w * length);
        }
        for (key, seconds) in [
            (NamedKey::ArrowLeft, self.seconds - 1.),
            (NamedKey::ArrowRight, self.seconds + 1.),
            (NamedKey::Home, 0.),
            (NamedKey::End, length),
        ] {
            if ui.key_for(id, key) {
                to = Some(seconds);
            }
        }
        if let Some(seconds) = to {
            self.pause();
            self.seconds = seconds.clamp(0., length);
            ui.repaint();
        }
        let bar = row.center_v(3.);
        let played = bar.with_w(bar.w * self.seconds / length);
        ui.p.rounded(bar, 1.5, ui.theme.line);
        ui.p.rounded(played, 1.5, ui.theme.ink);
        ui.p.rounded(
            Rect::new(played.right() - 4., bar.y - 2.5, 8., 8.),
            4.,
            ui.theme.ink,
        );
    }
}

fn paint(ui: &mut Ui, area: Rect, frame: &demo::Frame, w: Words, dark: bool) {
    let t = ui.theme;
    match &frame.stage {
        Stage::Terminal { line, out } => {
            let screen = look::screen(dark);
            let width = area.w.min(570.);
            let style = ui.style().mono().with_size(11.5).line_height(17.);
            let command =
                ui.p.layout_wrapped(&format!("$ {line}"), style, width - 32.);
            let height = (command.height + 24. + out.len().min(3) as f32 * 17.).min(area.h);
            let mut card = area.center(width, height);
            ui.p.rounded(card, 8., screen.page);
            card = card.pad(16., 12.);
            ui.clip(card, |ui| {
                ui.p.draw_text(&command, card.x, card.y, screen.ink);
                card.cut_top(command.height);
                for text in out.iter().take(3) {
                    ui.label(card.cut_top(17.), text, style, screen.muted);
                }
            });
        }
        Stage::Form { fields, run } => {
            let mut body = area.center(area.w.min(400.), area.h - 6.);
            let active = fields.iter().position(|f| f.active).unwrap_or(fields.len());
            let first = active.saturating_sub(2).min(fields.len().saturating_sub(3));
            let mut spots = Vec::new();
            for field in fields.iter().skip(first).take(3) {
                let mut row = body.cut_top(29.).center_v(25.);
                ui.label(
                    row.cut_left(92.),
                    &field.label,
                    ui.style().with_size(12.),
                    t.ink2,
                );
                spots.push(row);
                let edge = if field.active { t.accent } else { t.line };
                let chips = matches!(
                    field.control,
                    crate::plans::Control::Chips | crate::plans::Control::Cards
                );
                if chips && !field.choices.is_empty() {
                    for (i, choice) in field.choices.iter().enumerate() {
                        let style = ui.style().with_size(12.);
                        let width = ui.text(choice, style).width + 20.;
                        if width > row.w {
                            break;
                        }
                        let chip = row.cut_left(width);
                        let chosen = Some(i) == field.selected;
                        ui.p.bordered(chip, 6., t.surface, 1., if chosen { t.ink } else { t.line });
                        ui.label(chip.pad(9., 0.), choice, style, t.ink);
                        row.cut_left(5.);
                    }
                } else {
                    ui.p.bordered(row, 6., t.surface, 1., edge);
                    row = row.pad(9., 0.);
                    if let Some(logo) = &field.logo {
                        images::mark(ui, row.cut_left(18.).center_v(18.), logo, dark);
                        row.cut_left(6.);
                    }
                    ui.label(row, &field.value, ui.style().with_size(12.), t.ink);
                }
            }
            let text = w.t("command.run");
            let button = body.cut_right(look::button_width(ui, text)).center_v(26.);
            ui.p.rounded(
                button,
                6.,
                if *run == demo::Press::Down {
                    t.muted
                } else {
                    t.ink
                },
            );
            ui.label(button.pad(10., 0.), text, ui.style(), t.page);
            if let Some(pointer) = frame.pointer {
                let spot = |target| match target {
                    Target::Start => area.with_w(24.).center_v(24.),
                    Target::Field(i) => spots
                        .get(i.saturating_sub(first))
                        .copied()
                        .unwrap_or(button),
                    Target::Run => button,
                };
                let from = spot(pointer.from);
                let to = spot(pointer.to);
                let mix = |a, b| a + (b - a) * pointer.progress;
                let x = mix(from.x + from.w * 0.65, to.x + to.w * 0.65);
                let y = mix(from.y + from.h * 0.65, to.y + to.h * 0.65);
                let d = if pointer.pressed { 9. } else { 13. };
                ui.p.bordered(
                    Rect::new(x - d / 2., y - d / 2., d, d),
                    d / 2.,
                    t.ink,
                    2.,
                    t.surface,
                );
            }
        }
        Stage::Scene(scene) => things(ui, area, scene, dark),
    }
}

fn things(ui: &mut Ui, area: Rect, scene: &demo::Scene, dark: bool) {
    let t = ui.theme;
    let count = scene.things.len().max(1) as f32;
    let width = (area.w / count).min(220.);
    let place = |i: usize| area.x + area.w / 2. + (i as f32 - (count - 1.) / 2.) * width;
    let y = area.y + 42.;
    for link in &scene.links {
        let a = place(link.from);
        let b = place(link.to);
        let length = (b - a).abs() * scene.progress;
        let left = if a < b { a } else { a - length };
        if matches!(link.state, demo::LinkState::Dashed | demo::LinkState::Cut) {
            for i in 0..(length / 9.) as i32 {
                ui.p.fill(Rect::new(left + i as f32 * 9., y, 5., 1.), t.muted);
            }
        } else {
            ui.p.fill(Rect::new(left, y, length, 2.), t.ink2);
        }
    }
    for (i, thing) in scene.things.iter().enumerate() {
        let x = place(i);
        let square = Rect::new(x - 26., y - 26., 52., 52.);
        let muted = matches!(thing.state, State::Off | State::Gone);
        let ink = if muted { t.muted } else { t.ink };
        ui.p.bordered(square, 12., t.surface, 1., t.line);
        let icon = match thing.kind {
            ThingKind::Folder => Icon::Folder,
            ThingKind::Volume => Icon::Disk,
            ThingKind::Internet | ThingKind::Network => Icon::Net,
            ThingKind::Clock => Icon::Clock,
            ThingKind::Host | ThingKind::Computer => Icon::Host,
            ThingKind::Service => Icon::Gear,
            ThingKind::Terminal => Icon::Prompt,
            ThingKind::Image => Icon::Image,
            ThingKind::Container => Icon::Box,
            _ => Icon::Win,
        };
        let mark = square.center(26., 26.);
        if thing.logo.is_empty() {
            ui.p.icon(icon.id(), mark, ink);
        } else if muted {
            ui.p.icon(crate::icons::image(&thing.logo), mark, ink);
        } else {
            images::mark(ui, mark, &thing.logo, dark);
        }
        if thing.state == State::On {
            sidebar::dot(
                ui,
                Rect::new(square.right() - 6., square.bottom() - 6., 8., 8.),
                dark,
            );
        }
        for (n, label) in [&thing.name, &thing.note].into_iter().enumerate() {
            let style = ui
                .style()
                .with_size(12.)
                .weight(if n == 0 { 600 } else { 400 });
            let shown = cut(ui, label, width - 6., style);
            let text = ui.text(&shown, style);
            ui.p.draw_text(
                &text,
                x - text.width / 2.,
                y + 31. + n as f32 * 17.,
                if n == 0 { ink } else { t.muted },
            );
        }
    }
    if !scene.table.is_empty() {
        let mut table = if scene.things.is_empty() {
            area.pad(32., 8.)
        } else {
            area.with_h(20.).translate(0., area.h - 20.)
        };
        for row in scene
            .table
            .iter()
            .take(if scene.things.is_empty() { 5 } else { 1 })
        {
            ui.label(
                table.cut_top(20.),
                &row.join("    "),
                ui.style().mono().with_size(12.),
                t.ink2,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_after_a_long_gap_continue_where_the_window_was_covered() {
        let catalog = crate::mock::Mock::sample().catalog().unwrap();
        let mut player = Player::new(
            catalog.command("volume attach").unwrap(),
            Words::EN,
            Store::sample().get(),
        );
        player.playing = true;
        let start = Instant::now();
        player.tick(start);
        player.tick(start + Duration::from_millis(300));
        player.tick(start + Duration::from_secs(3));
        assert_eq!(player.seconds, 0.3);
        player.tick(start + Duration::from_millis(3200));
        assert_eq!(player.seconds, 0.5);
        player.motion(true);
        player.tick(start + Duration::from_millis(3300));
        assert_eq!(player.seconds, 0.5);
    }
}
