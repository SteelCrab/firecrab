use crate::scene::{Kind, Player, Point, Scene, Shape, Texts, fit};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const WIDTH: u16 = 76;
const HEIGHT: u16 = 17;
const INTERVAL: Duration = Duration::from_millis(100);

pub struct Card {
    pub player: Player,
    pub reduced: bool,
    pub remote: bool,
    seen: bool,
    next: Option<Instant>,
    picture: Buffer,
    step_row: Option<u16>,
}

impl Card {
    pub fn new(scene: Scene, remote: bool, reduced: bool) -> Self {
        Self {
            player: Player::new(scene),
            remote,
            reduced,
            seen: false,
            next: None,
            step_row: None,
            picture: Buffer::empty(Rect::new(0, 0, WIDTH, HEIGHT)),
        }
    }
    pub fn take_seen(&mut self) -> Option<String> {
        if !self.seen && self.player.watched() && self.player.scene.key.contains('/') {
            self.seen = true;
            return Some(self.player.scene.seen_key());
        }
        None
    }
    pub fn pause(&mut self) {
        self.step_row = None;
        self.player.pause();
        self.next = None;
    }
    pub fn seek(&mut self, step: usize) {
        self.player.seek(step);
        self.next = None
    }
    pub fn can_pause(&self) -> bool {
        self.step_row.is_some() && !self.reduced && !self.player.finished()
    }
    pub fn toggle_pause(&mut self) {
        if self.can_pause() {
            self.player.hold(!self.player.held());
            self.next = None;
        }
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.next
    }

    pub fn step_row(&self) -> Option<u16> {
        self.step_row
    }
    pub fn draw(
        &mut self,
        buf: &mut Buffer,
        area: Rect,
        words: &impl Texts,
        now: Instant,
        visible: bool,
    ) -> u16 {
        self.step_row = None;
        let area = buf.area.intersection(area);
        if area.is_empty() {
            self.pause();
            return 0;
        }
        if self.remote
            || buf.area.width < 80
            || buf.area.height < 30
            || area.width < WIDTH
            || area.height < HEIGHT + 2
            || self.player.scene.key.starts_with("use/")
        {
            self.next = None;
            self.player.frame(now, visible, self.reduced, true);
            return list(buf, area, &self.player.scene, words);
        }
        let labels = self
            .player
            .scene
            .steps
            .iter()
            .map(|&(_, key)| caption(words.t(key)))
            .collect::<Vec<_>>();
        let rows = labels.iter().map(Vec::len).max().unwrap_or(1) as u16;
        if area.height < HEIGHT + rows + 1 {
            self.next = None;
            self.player.frame(now, visible, self.reduced, true);
            return list(buf, area, &self.player.scene, words);
        }
        if !visible || self.next.is_none_or(|at| now >= at) || self.reduced {
            let moving = self.player.frame(now, visible, self.reduced, false);
            self.next = moving.then(|| now + INTERVAL);
            self.picture.reset();
            draw(
                &mut self.picture,
                &self.player.scene.at(self.player.time),
                words,
            )
        }
        let left = area.x + (area.width - WIDTH) / 2;
        for y in 0..HEIGHT {
            for x in 0..WIDTH {
                let cell = &self.picture[(x, y)];
                let dest = &mut buf[(left + x, area.y + y)];
                if dest != cell {
                    dest.clone_from(cell)
                }
            }
        }
        let scene = &self.player.scene;
        let step = scene.step(self.player.time);
        for row in 0..rows {
            let y = area.y + HEIGHT + row;
            let line = labels[step].get(row as usize).copied().unwrap_or_default();
            let (end, _) = buf.set_stringn(left, y, line, WIDTH as usize, Style::new());
            for x in end..left + WIDTH {
                buf[(x, y)].reset()
            }
        }
        let bottom = area.y + HEIGHT + rows;
        self.step_row = Some(bottom);
        let n = scene.steps.len() as u16;
        for i in 0..n {
            let start = WIDTH * i / n;
            let end = WIDTH * (i + 1) / n;
            let fill = self.player.progress(i as usize) * f64::from(end - start - 1);
            for x in start..end - 1 {
                let ch = if f64::from(x - start) < fill {
                    "━"
                } else {
                    "─"
                };
                buf.set_string(left + x, bottom, ch, Style::new());
            }
        }
        HEIGHT + rows + 1
    }
}

fn caption(mut text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    while text.width() > usize::from(WIDTH) {
        let mut columns = 0;
        let Some((end, _)) = text.grapheme_indices(true).find(|(_, g)| {
            columns += g.width();
            columns > usize::from(WIDTH)
        }) else {
            break;
        };
        if end == 0 {
            break;
        }
        let cut = text[..end].rfind(' ').filter(|&n| n != 0).unwrap_or(end);
        lines.push(&text[..cut]);
        text = text[cut..].trim_start();
    }
    lines.push(text);
    lines
}

fn clipped(text: &str, columns: u16) -> String {
    fit(text, 9.5, f64::from(columns), |s, _| s.width() as f64).0
}

fn list(buf: &mut Buffer, area: Rect, scene: &Scene, words: &impl Texts) -> u16 {
    let mut y = area.y;
    for (i, &(_, key)) in scene.steps.iter().enumerate() {
        if y >= area.bottom() {
            break;
        }
        let label = words.t(match key {
            "scene.use.all.step1" => "scene.use.all.terminal",
            "scene.use.work.step2" => "scene.use.work.terminal_take",
            "scene.use.work.step4" => "scene.use.work.terminal_back",
            _ => key,
        });
        let mut x = area.x;
        for ch in format!("{}. {label}", i + 1).graphemes(true) {
            let w = ch.width() as u16;
            if x + w > area.right() {
                x = area.x + 3.min(area.width.saturating_sub(w));
                y += 1;
                if y >= area.bottom() {
                    return area.height;
                }
            }
            if w <= area.width {
                buf.set_string(x, y, ch, Style::new());
                x += w
            }
        }
        y += 1
    }
    y - area.y
}

fn cell([x, y]: Point) -> (u16, u16) {
    (
        ((x / 7.9).floor() as u16).min(WIDTH - 1),
        ((y / 17.).floor() as u16).min(HEIGHT - 1),
    )
}

fn draw(buf: &mut Buffer, shapes: &[Shape], words: &impl Texts) {
    for s in shapes.iter().filter(|s| s.main && s.opacity >= 0.35) {
        let (x, y) = cell([s.x, s.y]);
        let mut style = Style::new();
        if s.opacity < 0.75 {
            style = style.add_modifier(Modifier::DIM)
        }
        match &s.kind {
            Kind::Rect {
                w,
                h,
                edge,
                fill,
                dashed,
                ..
            } => {
                let (right, bottom) = cell([s.x + w, s.y + h]);
                if *edge == "hold" {
                    style = style.fg(Color::Red)
                }
                if *edge == "amber" {
                    style = style.fg(Color::Yellow)
                }
                if !dashed.is_empty() {
                    style = style.add_modifier(Modifier::DIM)
                }
                let width = right - x + 1;
                if *fill != "none" {
                    let spaces = " ".repeat(usize::from(width));
                    for row in y..=bottom {
                        buf.set_string(x, row, &spaces, style)
                    }
                }
                if *edge == "none" || bottom <= y + 1 || width < 3 {
                    if *fill == "wire" {
                        buf.set_string(x, y, "━".repeat(usize::from(width)), style)
                    }
                    continue;
                }
                let line = "─".repeat(usize::from(width - 2));
                buf.set_string(x, y, format!("╭{line}╮"), style);
                buf.set_string(x, bottom, format!("╰{line}╯"), style);
                for row in y + 1..bottom {
                    buf.set_string(x, row, "│", style);
                    buf.set_string(right, row, "│", style);
                }
            }
            Kind::Sign {
                name: "cylinder",
                w,
                h,
                ..
            } => {
                let (right, bottom) = cell([s.x + w, s.y + h]);
                let line = "─".repeat(usize::from((right - x).saturating_sub(1)));
                buf.set_string(x, y, format!("╭{line}╮"), style);
                buf.set_string(x, bottom, format!("╰{line}╯"), style);
                for row in y + 1..bottom {
                    buf.set_string(x, row, "│", style);
                    buf.set_string(right, row, "│", style);
                }
            }
            Kind::Line { points, part, .. } => wire(buf, points, *part, style),
            Kind::Dot { fill, .. } => {
                if *fill == "hold" {
                    style = style.fg(Color::Red)
                }
                buf.set_string(x, y, "●", style)
            }
            Kind::Crab { .. } => {
                buf.set_string(
                    x.saturating_sub(1).min(WIDTH - 3),
                    y,
                    "⢿⣶⡴",
                    style.fg(Color::Rgb(240, 64, 48)),
                );
            }
            Kind::Text { align, room, .. } => {
                let width = ((room / 7.9).round() as u16).max(1);
                let text = clipped(&s.label(words), width);
                let n = text.width() as u16;
                let x = match *align {
                    "middle" => x.saturating_sub(n / 2),
                    "end" => x.saturating_sub(n),
                    _ => x,
                };
                let y = cell([s.x, s.y - 5.]).1;
                buf.set_stringn(
                    x,
                    y,
                    text,
                    usize::from(width.min(WIDTH - x)),
                    style.add_modifier(Modifier::BOLD),
                );
            }
            _ => {}
        }
    }
}

fn wire(buf: &mut Buffer, points: &[Point], part: f64, style: Style) {
    let distance = |p: &[Point]| (p[1][0] - p[0][0]).abs() + (p[1][1] - p[0][1]).abs();
    let mut left = points.windows(2).map(distance).sum::<f64>() * part;
    for pair in points.windows(2) {
        if left <= 0. {
            break;
        }
        let len = distance(pair);
        if len == 0. {
            continue;
        }
        let [a, b] = [pair[0], pair[1]];
        let k = (left / len).min(1.);
        let (x, y) = cell(a);
        let (x2, y2) = cell([a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k]);
        for row in y.min(y2)..=y.max(y2) {
            for col in x.min(x2)..=x.max(x2) {
                let ch = match (a[1] == b[1], buf[(col, row)].symbol()) {
                    (true, "│") | (false, "─") => "┼",
                    (_, c) if !matches!(c, " " | "─" | "│") => continue,
                    (true, _) => "─",
                    _ => "│",
                };
                buf.set_string(col, row, ch, style)
            }
        }
        left -= len
    }
}
