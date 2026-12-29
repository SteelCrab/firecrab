use std::time::Instant;

use ratatui::crossterm::event::{KeyCode, KeyCode::*};

use super::pictures::Picture;
use super::screen::{BOLD, DIM, NORMAL, REVERSE, Screen, Width};
use super::{Effect, Hit, Tui};
use crate::nav::{Page, Section};
use crate::session::usage::{Point, Reading};

#[derive(Default)]
pub(super) struct PageState {
    pub next: Option<Instant>,
    cursor: Option<usize>,
    at: usize,
    offset: usize,
    room: usize,
}

const COLUMNS: [&str; 3] = ["field.cpu", "field.memory", "field.disk"];

fn spark(line: &[Option<Point>], width: usize) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    if line.is_empty() || width == 0 {
        return String::new();
    }
    (0..width)
        .map(|x| {
            let index = (x + 1) * line.len() / width;
            let from = (x * line.len() / width).min(index.saturating_sub(1));
            let points = &line[from..index.max(1)];
            if points.iter().any(Option::is_none) {
                return ' ';
            }
            points
                .last()
                .copied()
                .flatten()
                .map_or(' ', |p| BLOCKS[((p.percent * 0.08) as usize).min(7)])
        })
        .collect()
}

fn cell_value(reading: &Reading, words: crate::words::Words, size: bool, room: usize) -> String {
    let text = reading.label(words, size);
    if text.width() <= room {
        return text;
    }
    let compact = text.replace(' ', "");
    if reading.full && compact.width() > room {
        return reading.label(words, false);
    }
    compact
}

fn bar(s: &mut Screen<'_>, x: usize, y: usize, width: usize, reading: &Reading) {
    let Some(ratio) = reading.ratio else { return };
    let used = (ratio * width as f32).round() as usize;
    let total = ((ratio + reading.cache) * width as f32).round() as usize;
    s.put(x, y, &"█".repeat(used), NORMAL);
    s.put(x + used, y, &"▓".repeat(total.saturating_sub(used)), DIM);
    s.put(x + total, y, &"─".repeat(width.saturating_sub(total)), DIM);
}

impl Tui {
    pub(super) fn watch_usage(&mut self, columns: usize) {
        let page = self.nav.page() == &Page::Usage
            || self.nav.page() == &Page::Sandbox
                && self.section() == Section::Overview
                && self.session.chosen().is_some();
        let shown = page
            && !self.small
            && !self.covered
            && self.dialog.is_none()
            && self.hints.guide().is_none()
            && self.edit.is_none()
            && !self.cmd.active
            && !self.work_open()
            && !(columns < 120 && self.chat_open());
        self.usage.next = self.session.poll_usage(self.now, shown);
        if !shown {
            self.usage.cursor = None;
        }
    }

    pub(super) fn open_usage_row(&mut self, id: String) {
        if self.session.vm(&id).is_some() {
            self.nav.show(&id, Section::Overview);
            self.session.choose(id);
            self.folder = None;
            self.bar.focus = None;
            self.usage.cursor = None;
        }
    }

    pub(super) fn usage_key(&mut self, key: KeyCode) -> Option<Effect> {
        let all = self.nav.page() == &Page::Usage;
        if self.cmd.active
            || self.edit.is_some()
            || !(all || self.nav.page() == &Page::Sandbox && self.section() == Section::Overview)
        {
            return None;
        }
        match (key, self.usage.cursor) {
            (F(9) | Esc, Some(_)) => self.usage.cursor = None,
            (F(9), None) => {
                let [cpu, ..] = if all {
                    self.session.host_usage()
                } else {
                    self.session.vm_usage(self.session.chosen()?)
                };
                self.usage.cursor = cpu.line.len().checked_sub(1);
            }
            (Left, Some(i)) => self.usage.cursor = Some(i.saturating_sub(1)),
            (Right, Some(i)) => self.usage.cursor = Some((i + 1).min(59)),
            _ if !all => return None,
            (Char(n @ '1'..='3'), _) => {
                self.session.sort_usage(n as usize - '1' as usize);
                self.usage.at = 0;
            }
            (Enter, _) => {
                let id = self.session.usage_rows().get(self.usage.at)?.id.clone();
                self.open_usage_row(id);
            }
            (Up, _) => self.usage.at = self.usage.at.saturating_sub(1),
            (Down, _) => self.usage.at += 1,
            (PageUp, _) => self.usage.at = self.usage.at.saturating_sub(self.usage.room),
            (PageDown, _) => self.usage.at += self.usage.room,
            (Home, _) => self.usage.at = 0,
            (End, _) => self.usage.at = self.session.usage_rows().len().saturating_sub(1),
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    fn cpu_line(&self, s: &mut Screen<'_>, x: usize, y: usize, width: usize, r: &Reading) {
        if r.line.is_empty() || width == 0 {
            return;
        }
        if let Some(index) = self.usage.cursor
            && (width >= 22 || self.nav.page() != &Page::Usage)
        {
            let label = r
                .line
                .get(index)
                .copied()
                .flatten()
                .map(Point::label)
                .unwrap_or_default();
            s.fit(x, y, width, &label, REVERSE);
        } else {
            s.put(x, y, &spark(&r.line, width), NORMAL);
        }
        s.hit(x, y, x + width, Hit::Key(F(9)));
    }

    pub(super) fn usage_detail(
        &self,
        s: &mut Screen<'_>,
        x: usize,
        y: usize,
        r: &Reading,
        cpu: bool,
    ) {
        let value = r.detail(self.words);
        if value.is_empty() {
            return;
        }
        let width = s.w.saturating_sub(x + 2);
        if cpu && self.usage.cursor.is_some() {
            self.cpu_line(s, x, y, width, r);
            return;
        }
        let graph = width.saturating_sub(16);
        if cpu {
            self.cpu_line(s, x, y, graph, r);
        } else {
            bar(s, x, y, graph, r);
        }
        s.fit(
            x + width.saturating_sub(value.width()),
            y,
            width,
            &value,
            NORMAL,
        );
    }

    pub(super) fn draw_usage(&mut self, s: &mut Screen<'_>) {
        let w = self.words;
        let host = self.session.host_usage();
        let tile = (s.w - 1) / 3;
        let count = self
            .usage
            .cursor
            .filter(|_| tile < 24)
            .and_then(|i| *host[0].line.get(i)?)
            .map_or_else(|| self.session.usage_count(), Point::label);
        let end = s.w.saturating_sub(count.width() + 1);
        s.fit(1, 2, end.saturating_sub(2), w.t("usage.all"), BOLD);
        s.put(end, 2, &count, DIM);

        let narrow = s.w < 70;
        for (i, r) in host.iter().enumerate() {
            let x = 1 + i * tile;
            let width = tile - 1;
            s.fit(x, 3, width, w.t(COLUMNS[i]), DIM);
            let label = cell_value(r, w, true, width);
            s.fit(x, 4, width, &label, BOLD);
            if i == 0 {
                self.cpu_line(s, x, 5, width, r);
            } else {
                bar(s, x, 5, width, r);
            }
        }
        let key = format!("█ {}  ", w.t("usage.programs"));
        let cache = format!("▓ {}", w.t("usage.cache"));
        let x = (tile + 1).min(s.w.saturating_sub(key.width() + cache.width() + 1));
        s.put(x, 6, &key, NORMAL);
        s.put(x + key.width(), 6, &cache, DIM);

        let name = if narrow { 0 } else { (s.w / 4).min(30) };
        let cell = (s.w - 1 - name) / 3;
        if !narrow {
            s.fit(1, 7, name - 1, w.t("field.name"), DIM);
        }
        for (i, key) in COLUMNS.iter().enumerate() {
            let x = 1 + name + i * cell;
            let arrow = if self.session.usage.sort == Some(i) {
                "↓"
            } else {
                ""
            };
            s.fit(
                x,
                7,
                cell - 1,
                &format!("{}{arrow} {}", i + 1, w.t(key)),
                DIM,
            );
            s.hit(x, 7, x + cell, Hit::Key(Char((b'1' + i as u8) as char)));
        }
        let rows = self.session.usage_rows();
        let height = if narrow { 3 } else { 2 };
        let page = &mut self.usage;
        page.room = (s.h - 8) / height;
        page.at = page.at.min(rows.len().saturating_sub(1));
        page.offset = page
            .offset
            .min(page.at)
            .max((page.at + 1).saturating_sub(page.room));
        for (i, vm) in rows.iter().enumerate().skip(page.offset).take(page.room) {
            let y = 8 + (i - page.offset) * height;
            let style = if i == page.at { REVERSE } else { NORMAL };
            let on = !vm.state.can_start();
            if !s.picture(1, y, Picture::sandbox(self.hints.icons(), vm, on, false)) {
                s.put(1, y, if on { "●" } else { "○" }, DIM);
            }
            s.fit(
                4,
                y,
                if narrow { s.w - 5 } else { name - 4 },
                &vm.name,
                style,
            );
            for (j, r) in self.session.vm_usage(vm).iter().enumerate() {
                let x = 1 + name + j * cell;
                let top = y + usize::from(narrow);
                s.fit(x, top, cell - 1, &cell_value(r, w, j > 0, cell - 1), NORMAL);
                bar(s, x, top + 1, cell - 1, r);
            }
            for line in y..y + height {
                s.hit(0, line, s.w, Hit::Usage(vm.id.clone()));
            }
        }
    }
}

#[cfg(test)]
mod tests;
