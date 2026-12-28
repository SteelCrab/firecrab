use super::{KeyCode, Target, Tui};
use crate::demo::{self, Film, LinkState, Stage, State};
use crate::distro::{Distro, Logo};
use crate::tui::input::Hit;
use crate::tui::pictures::Picture;
use crate::tui::screen::{BOLD, DIM, NORMAL, REVERSE, Screen, Width, prefix, wrap};
use crate::tui::sidebar::middle;
use crate::words::{Words, label};
use std::time::{Duration, Instant};

const INTERVAL: Duration = Duration::from_nanos(83_333_334);

#[derive(Clone, Copy)]
pub(in crate::tui) enum Control {
    Play,
    Again,
    Focus,
    Seek(u16),
}

pub(super) struct Player {
    film: Film,
    time: f32,
    last: Option<Instant>,
    pub playing: bool,
    pub open: bool,
    pub choice: Option<bool>,
    reduced: bool,
    pub focus: bool,
    pub dragging: bool,
    pub seen: bool,
}

impl Player {
    pub fn new(form: &crate::commands::Form, w: Words, auto: bool, reduced: bool) -> Self {
        let film = demo::film(&form.command, w, |key| {
            w.lang
                .get(key)
                .or_else(|| Words::EN.lang.get(key))
                .unwrap_or_default()
        });
        Self {
            film,
            time: 0.,
            last: None,
            playing: auto && !reduced,
            open: auto || reduced,
            choice: None,
            reduced,
            focus: false,
            dragging: false,
            seen: false,
        }
    }

    fn advance(&mut self, now: Instant) {
        if !self.playing {
            return;
        }
        if let Some(last) = self.last {
            let delta = now.saturating_duration_since(last);
            if delta < INTERVAL {
                return;
            }
            if delta <= Duration::from_millis(500) {
                self.time = (self.time + delta.as_secs_f32()).min(self.film.length());
            }
        }
        self.last = Some(now);
        if self.time >= self.film.length() {
            self.pause();
        }
    }

    pub fn watched(&self) -> bool {
        self.time >= self.film.length()
            || self.reduced && self.film.at(self.time).step + 1 == self.film.steps().len()
    }

    pub fn pause(&mut self) {
        self.last = None;
        self.playing = false;
    }

    pub fn activate(&mut self, control: Control) {
        self.focus = true;
        let was_open = self.open;
        if !was_open {
            self.choice = Some(false);
        }
        self.open = true;
        match control {
            Control::Focus => {}
            Control::Play | Control::Again => {
                if self.reduced {
                    self.step(true);
                } else if self.playing && matches!(control, Control::Play) && was_open {
                    self.pause();
                } else {
                    if self.time >= self.film.length() || matches!(control, Control::Again) {
                        self.time = 0.;
                    }
                    self.playing = true;
                    self.last = None;
                }
            }
            Control::Seek(fraction) => {
                self.dragging = true;
                self.pause();
                self.time = self.film.length() * f32::from(fraction) / 65535.;
            }
        }
    }

    fn step(&mut self, forward: bool) {
        self.pause();
        let at = self.film.at(self.time).step;
        let next = if forward {
            (at + 1).min(self.film.steps().len() - 1)
        } else {
            at.saturating_sub(1)
        };
        self.time = self.film.steps()[next].from;
        self.open = true;
    }

    pub fn key(&mut self, key: KeyCode) {
        use KeyCode::*;
        match key {
            Left | Up => self.step(false),
            Right | Down => self.step(true),
            Char(' ') | Enter => self.activate(Control::Play),
            Char('r') => self.activate(Control::Again),
            Esc => {
                self.pause();
                self.open = false;
                self.choice = Some(true);
                self.focus = false
            }
            _ => {}
        }
    }

    pub fn draw(&mut self, s: &mut Screen<'_>, y: usize, w: Words, now: Instant) -> usize {
        let length = self.film.length();
        let seconds = w.count("unit.seconds", length.ceil() as u64);
        let title = w.t("demo.title");
        let style = if self.focus { REVERSE } else { BOLD };
        if !self.open || s.h < y + 14 && !self.focus {
            self.last = None;
            let x = s.w.saturating_sub(4);
            s.put(x, s.top(), "▷", style);
            s.hit(
                x - 1,
                s.top(),
                s.w - 1,
                Hit::Command(Target::Film(Control::Play)),
            );
            return y;
        }
        self.advance(now);
        let frame = self.film.at(self.time);
        let steps = self.film.steps();
        let step = &steps[frame.step];
        let height = 9.min(s.h.saturating_sub(y + 3)).max(3);
        for line in y..y + height {
            s.hit(2, line, s.w - 2, Hit::Command(Target::Film(Control::Focus)));
        }
        let play = if self.reduced {
            "← →"
        } else if self.playing {
            "Ⅱ"
        } else {
            "▶"
        };
        let end = s.put(2, y, &format!("{play} {title}"), style);
        s.hit(2, y, end, Hit::Command(Target::Film(Control::Play)));
        let count = format!("{}/{}  {seconds}", frame.step + 1, steps.len());
        s.put(s.w.saturating_sub(count.width() + 2), y, &count, DIM);
        if s.w >= 58 && !self.reduced {
            let verb = w.t(if self.playing {
                "film.pause"
            } else {
                "film.play"
            });
            let x = s.put(end + 3, y, &format!("Space {verb}"), DIM);
            s.hit(end + 2, y, x, Hit::Command(Target::Film(Control::Play)));
            let right = s.put(x + 2, y, "r ↻", BOLD);
            s.hit(x + 1, y, right, Hit::Command(Target::Film(Control::Again)));
        }
        let bottom = y + height - 1;
        let caption = wrap(&step.caption, s.w - 5);
        let count = caption.len().min(2).min(height - 2);
        for (i, line) in caption.iter().take(count).enumerate() {
            s.put(3, bottom - count + i, line, NORMAL);
        }
        let room = height - count - 2;
        if room > 0 {
            draw_stage(s, y + 1, room, frame.stage, w);
        }
        let width = s.w - 4;
        let done = (self.time / length * width as f32).round() as usize;
        s.put(2, bottom, &"━".repeat(done), BOLD);
        s.put(
            2 + done,
            bottom,
            &"─".repeat(width.saturating_sub(done)),
            DIM,
        );
        for i in 0..width {
            let point = ((i as u32) * 65535 / (width as u32 - 1)) as u16;
            s.hit(
                i + 2,
                bottom,
                i + 3,
                Hit::Command(Target::Film(Control::Seek(point))),
            );
        }
        bottom + 1
    }
}

fn logo(s: &Screen<'_>, name: &str) -> Option<Picture> {
    let logo = Distro::of(name).logo;
    (s.pictures.is_some() && logo != Logo::Linux).then_some(Picture::Tab(logo, true))
}

fn draw_stage(s: &mut Screen<'_>, y: usize, room: usize, stage: Stage, w: Words) {
    match stage {
        Stage::Scene(scene) => {
            if !scene.table.is_empty() {
                for (i, line) in scene.table.iter().take(room).enumerate() {
                    s.fit(
                        4,
                        y + i,
                        s.w - 8,
                        &line.join("   "),
                        if i == 0 { BOLD } else { NORMAL },
                    );
                }
                return;
            }
            let n = scene.things.len().max(1);
            let span = (s.w - 4) / n;
            if span < 5 {
                return;
            }
            let width = span.saturating_sub(3).clamp(3, 22);
            let center = y + room.saturating_sub(3) / 2;
            for (i, thing) in scene.things.iter().enumerate() {
                let x = 2 + i * span + (span - width) / 2;
                let ink = match thing.state {
                    State::Gone | State::Off => DIM,
                    State::New | State::Busy => REVERSE,
                    _ => BOLD,
                };
                let line = "─".repeat(width - 2);
                let framed = room >= 3 && width >= 5;
                let (start, row, cap) = if framed {
                    s.put(x, center, &format!("╭{line}╮"), ink);
                    s.put(x, center + 1, &format!("│{}│", " ".repeat(width - 2)), ink);
                    s.put(x, center + 2, &format!("╰{line}╯"), ink);
                    (x + 1, center + 1, width - 2)
                } else {
                    (3 + i * span, center, span - 2)
                };
                let picture = logo(s, &thing.logo).filter(|_| cap >= 7);
                let indent = if picture.is_some() { 3 } else { 0 };
                let name = middle(&thing.name, cap - indent);
                let left = start + cap.saturating_sub(name.width() + indent) / 2;
                if let Some(pic) = picture {
                    s.picture(left, row, pic);
                }
                s.put(left + indent, row, &name, ink);
            }
            if room >= 3 && width >= 5 {
                for link in scene.links {
                    let a = link.from.min(link.to);
                    let b = link.from.max(link.to);
                    if a >= b || b >= n {
                        continue;
                    }
                    let x = 2 + a * span + (span - width) / 2 + width;
                    let gap = span - width;
                    let amount = (scene.progress * gap as f32).round() as usize;
                    let text = match link.state {
                        LinkState::Cut => "─".repeat(gap.saturating_sub(amount)),
                        LinkState::Dashed => "┄".repeat(gap),
                        _ => "─".repeat(amount),
                    };
                    s.put(x, center + 1, &text, DIM);
                }
            }
        }
        Stage::Form { fields, run } => {
            let active = fields.iter().position(|f| f.active).unwrap_or(fields.len());
            let start = (active + 1).saturating_sub(room);
            for (i, f) in fields.iter().skip(start).take(room).enumerate() {
                let mut x = s.fit(4, y + i, s.w / 3, &f.label, DIM) + 2;
                if let Some(pic) = f.logo.as_deref().and_then(|name| logo(s, name))
                    && s.picture(x, y + i, pic)
                {
                    x += 3;
                }
                if f.choices.is_empty() {
                    s.fit(
                        x,
                        y + i,
                        s.w.saturating_sub(x + 2),
                        &f.value,
                        if f.active { REVERSE } else { NORMAL },
                    );
                }
                for (j, value) in f.choices.iter().enumerate() {
                    let chip = format!("[{}]", prefix(value, 16));
                    if x + chip.width() + 2 > s.w {
                        break;
                    }
                    x = s.put(
                        x,
                        y + i,
                        &chip,
                        if f.selected == Some(j) { REVERSE } else { DIM },
                    ) + 1;
                }
            }
            if fields.len() - start < room {
                s.put(
                    4,
                    y + fields.len() - start,
                    w.of(label::RUN),
                    if run == demo::Press::Idle {
                        DIM
                    } else {
                        REVERSE
                    },
                );
            }
        }
        Stage::Terminal { line, out } => {
            s.fit(3, y, s.w - 6, &format!("$ {line}"), BOLD);
            for (i, line) in out.iter().take(room - 1).enumerate() {
                s.fit(3, y + i + 1, s.w - 6, &line.replace('\t', "  "), NORMAL);
            }
        }
    }
}

impl Tui {
    pub(in crate::tui) fn film_tick(&self, now: Instant) -> bool {
        self.in_form()
            && self.cmd.film.as_ref().is_some_and(|p| {
                p.playing
                    && p.open
                    && p.last
                        .is_some_and(|t| now.saturating_duration_since(t) >= INTERVAL)
            })
    }
    pub(in crate::tui) fn update_motion(&mut self, reduced: bool) {
        if let Some(player) = &mut self.cmd.film {
            player.pause();
            player.reduced = reduced;
        }
    }

    pub(in crate::tui) fn pause_film(&mut self) {
        if let Some(p) = &mut self.cmd.film {
            p.pause();
            p.dragging = false;
        }
    }
    pub(in crate::tui) fn film_drag(&mut self, x: u16, release: bool) -> bool {
        let Some(player) = self.cmd.film.as_mut().filter(|p| p.dragging) else {
            return false;
        };
        let width = self.bar.cols.saturating_sub(self.bar.width + 5).max(1);
        let at = usize::from(x).saturating_sub(self.bar.width + 2).min(width);
        player.activate(Control::Seek((at * 65535 / width) as u16));
        player.dragging = !release;
        true
    }
    pub(super) fn film_focus(&self) -> bool {
        self.in_form() && self.cmd.film.as_ref().is_some_and(|f| f.focus)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{commands::Form, host::Host, mock::Mock};

    fn player(reduced: bool) -> Player {
        let catalog = Mock::sample().catalog().unwrap();
        let form = Form::new(catalog.command("pool create").unwrap());
        Player::new(&form, Words::EN, true, reduced)
    }

    #[test]
    fn a_covered_terminal_never_skips_to_the_end_of_the_film() {
        let mut p = player(false);
        let now = Instant::now();
        p.advance(now);
        p.advance(now + Duration::from_millis(80));
        assert_eq!(p.time, 0.);
        p.advance(now + Duration::from_millis(100));
        let time = p.time;
        assert!(time > 0.);
        p.advance(now + Duration::from_secs(20));
        assert_eq!(p.time, time);
        p.advance(now + Duration::from_millis(20100));
        assert!(p.time > time);
    }

    #[test]
    fn reduced_motion_uses_only_still_steps() {
        let mut p = player(true);
        assert!(!p.playing);
        p.key(KeyCode::Right);
        assert!(p.time > 0.);
        p.key(KeyCode::Left);
        assert_eq!(p.time, 0.);
        p.key(KeyCode::Char(' '));
        assert!(!p.playing);
    }
}
