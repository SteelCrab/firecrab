use std::collections::HashMap;
use std::time::Instant;

use super::*;
use crate::look::grid::Caption;
use crate::session::usage::Reading;

#[derive(Default)]
pub(super) struct Charts {
    pub hidden: bool,
    scroll: ScrollState,
    bars: HashMap<Id, Bar>,
    cursor: Option<usize>,
}

struct Bar {
    from: [f32; 2],
    to: [f32; 2],
    start: Instant,
}

impl Charts {
    fn bar(&mut self, ui: &mut Ui, id: Id, at: Rect, value: &Reading) {
        let Some(ratio) = value.ratio else {
            self.bars.remove(&id);
            return;
        };
        let to = [ratio, ratio + value.cache];
        let now = ui.now();
        let bar = self.bars.entry(id).or_insert(Bar {
            from: to,
            to,
            start: now,
        });
        if to != bar.to {
            *bar = Bar {
                from: bar.to,
                to,
                start: now,
            };
        }
        let part = if bar.from == to || crate::settings::reduced_motion() {
            1.
        } else {
            (now.saturating_duration_since(bar.start).as_secs_f32() / 0.2).min(1.)
        };
        if part < 1. {
            ui.repaint();
        }
        let rail = at.center_v(6.);
        ui.p.rounded(rail, 3., ui.theme.line);
        for (i, ink) in [(1, ui.theme.muted), (0, ui.theme.ink)] {
            let fraction = bar.from[i] + (to[i] - bar.from[i]) * part;
            if fraction > 0. {
                let fill = rail.with_w((rail.w * fraction).clamp(1., rail.w.max(1.)));
                ui.p.rounded(fill, 3., ink);
            }
        }
    }

    fn line(&mut self, ui: &mut Ui, at: Rect, data: &Reading) {
        let samples = &data.line;
        if !samples.iter().any(Option::is_some) || at.w < 2. {
            return;
        }
        let id = Id::of("usage-cpu");
        ui.p.hitbox(at, id, CursorIcon::Default);
        ui.focusable(id, FocusKind::Activate, at, 3.);
        let last = samples.len() - 1;
        let step = (at.w - 2.) / last.max(1) as f32;
        let mut selected = None;
        if ui.has_focus(id) {
            let mut cursor = self.cursor.unwrap_or(last).min(last);
            if ui.key_for(id, NamedKey::ArrowLeft) {
                cursor = (0..cursor)
                    .rev()
                    .find(|&i| samples[i].is_some())
                    .unwrap_or(cursor);
            } else if ui.key_for(id, NamedKey::ArrowRight) {
                cursor = (cursor + 1..=last)
                    .find(|&i| samples[i].is_some())
                    .unwrap_or(cursor);
            }
            self.cursor = Some(cursor);
            selected = Some(cursor);
        } else {
            self.cursor = None;
        }
        if ui.hovered(id)
            && let Some(p) = ui.pointer()
        {
            selected = Some((((p.x - at.x) / step).round() as usize).min(last));
        }
        ui.p.border_bottom(at, ui.theme.line);
        let mut previous: Option<(f32, f32)> = None;
        for (i, sample) in samples.iter().enumerate() {
            let Some(sample) = sample else {
                previous = None;
                continue;
            };
            let x = at.x + 1. + step * i as f32;
            let y = at.bottom() - 2. - sample.percent * (at.h - 4.) / 100.;
            let (px, py) = previous.unwrap_or((x, y));
            let steps = ((x - px).abs().max((y - py).abs()) * 1.5).ceil().max(1.) as usize;
            for n in 1..=steps {
                let t = n as f32 / steps as f32;
                let dot = Rect::new(px + t * (x - px) - 1., py + t * (y - py) - 1., 2., 2.);
                ui.p.rounded(dot, 1., ui.theme.ink);
            }
            if selected == Some(i) {
                ui.p.rounded(Rect::new(x - 3., y - 3., 6., 6.), 3., ui.theme.ink);
                ui.tooltip(id, at, &sample.label());
            }
            previous = Some((x, y));
        }
    }

    pub(super) fn detail(
        &mut self,
        ui: &mut Ui,
        mut at: Rect,
        id: Id,
        value: &Reading,
        cpu: bool,
        w: Words,
    ) {
        let text = value.detail(w);
        let number = at.cut_right(if at.w < 155. { 74. } else { 102. });
        fit(ui, number, &text, 12.5, true, ui.theme.ink);
        let graph = at.inset(6., 0., 4., 0.).center_v(at.h.min(26.));
        if graph.w > 2. {
            if cpu {
                self.line(ui, graph, value);
            } else {
                self.bar(ui, id, graph, value);
            }
        }
    }
}

fn fit(ui: &mut Ui, area: Rect, text: &str, size: f32, right: bool, ink: podbag_ui::Color) {
    if text.is_empty() {
        return;
    }
    let mut style = ui.style().mono().with_size(size);
    let width = ui.text(text, style).width.ceil();
    if width > area.w {
        style = style.with_size((size * area.w / width).max(9.));
    }
    let shown = cut(ui, text, area.w, style);
    let mut at = area;
    if right {
        at = at.cut_right(ui.text(&shown, style).width.ceil());
    }
    ui.caption(at, &shown, style, ink);
    if shown != text {
        ui.tooltip(
            Id::of(("usage-value", area.x.to_bits(), area.y.to_bits())),
            area,
            text,
        );
    }
}

impl Desktop {
    pub(super) fn usage_link(&mut self, ui: &mut Ui, list: &mut Rect, narrow: bool) {
        if self.session.snapshot().is_none() {
            return;
        }
        let id = Id::of("all-sandboxes");
        let at = if narrow {
            list.with_h(38.).center(36., 34.)
        } else {
            list.with_h(30.).pad(10., 0.)
        };
        list.y += if narrow { 38. } else { 31. };
        let selected = self.nav.page() == &Page::Usage;
        let ink = sidebar::highlight(ui, id, at, selected, self.dark(ui));
        let mut line = at.pad(10., 0.);
        let icon = line.cut_left(15.).center_v(15.);
        for y in [1., 9.] {
            for x in [1., 9.] {
                ui.p.bordered(
                    Rect::new(icon.x + x, icon.y + y, 5.5, 5.5),
                    1.5,
                    ink.with_alpha(0.),
                    1.3,
                    ink,
                );
            }
        }
        line.cut_left(9.);
        let label = self.words.t("usage.all");
        let tip = sidebar::row_label(
            ui,
            (!narrow).then_some(line),
            label,
            ui.style().weight(if selected { 500 } else { 400 }),
            ink,
        );
        if sidebar::hit(ui, id, at, tip) {
            self.nav.usage();
            self.usage.scroll.to_top();
            ui.repaint();
        }
    }

    pub(super) fn watch_usage(&mut self, ui: &mut Ui) {
        let page = self.nav.page() == &Page::Usage
            || (self.nav.page() == &Page::Sandbox
                && self.edit.is_none()
                && !self.work_open()
                && self
                    .session
                    .chosen()
                    .is_some_and(|vm| self.nav.section(&vm.id) == Section::Overview));
        let visible = page
            && !self.hidden
            && !self.usage.hidden
            && !self.quitting
            && self.dialog.is_none()
            && self.hints.guide().is_none();
        if let Some(next) = self.session.poll_usage(ui.now(), visible) {
            ui.repaint_at(next);
        }
    }

    pub(super) fn usage_page(&mut self, ui: &mut Ui, mut area: Rect) {
        let t = ui.theme;
        let mut title = column(area.cut_top(TABS));
        if title.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
            title.cut_right(CAPTION * 3.);
        }
        let mut r = column(area);
        let count = self.session.usage_count();
        let width = ui.text(&count, ui.style()).width.ceil();
        ui.caption(title.cut_right(width), &count, ui.style(), t.muted);
        ui.caption(
            title,
            self.words.t("usage.all"),
            ui.style().with_size(14.).weight(600),
            t.ink,
        );
        r.cut_top(6.);
        let headings = ["field.cpu", "field.memory", "field.disk"];
        let gap = if r.w < 560. { 12. } else { 22. };
        let mut tiles = r.cut_top(110.);
        let width = (tiles.w - 2. * gap) / 3.;
        for (i, reading) in self.session.host_usage().iter().enumerate() {
            let mut tile = tiles.cut_left(width);
            tiles.cut_left(gap);
            ui.caption(
                tile.cut_top(18.),
                self.words.t(headings[i]),
                ui.style().with_size(12.),
                t.muted,
            );
            let mut value = tile.cut_top(31.);
            let size = if reading.size.is_empty() {
                String::new()
            } else {
                format!("/ {}", reading.size)
            };
            let warning = if reading.full {
                self.words.t("usage.high")
            } else {
                ""
            };
            let mut style = ui.style().mono().with_size(19.).weight(600);
            let small = ui.style().mono().with_size(12.);
            // Keep the warning in a separate run so RTL text cannot split the fraction.
            let suffix = [size.as_str(), warning].map(|text| {
                let width = if text.is_empty() {
                    0.
                } else {
                    ui.text(text, small).width.ceil() + 5.
                };
                (text, width)
            });
            let room = value.w - suffix[0].1 - suffix[1].1;
            let needed = ui.text(&reading.now, style).width;
            if needed > room && needed > 0. {
                style = style.with_size((room * 19. / needed).max(10.));
            }
            let width = ui.text(&reading.now, style).width.ceil();
            ui.caption(value.cut_left(width), &reading.now, style, t.ink);
            for (text, width) in suffix {
                if !text.is_empty() {
                    let mut part = value.cut_left(width);
                    part.cut_left(5.);
                    fit(ui, part, text, 12., false, t.muted);
                }
            }
            let graph = tile.cut_top(30.);
            if i == 0 {
                self.usage.line(ui, graph.center_v(26.), reading);
            } else {
                self.usage.bar(ui, Id::of(("host", i)), graph, reading);
            }
            if i == 1 {
                let mut key = tile.cut_top(21.);
                for (label, ink) in [("usage.programs", t.ink), ("usage.cache", t.muted)] {
                    let label = self.words.t(label);
                    let small = ui.style().with_size(11.);
                    ui.p.rounded(key.cut_left(8.).center_v(8.), 2., ink);
                    key.cut_left(4.);
                    let width = ui.text(label, small).width.ceil();
                    ui.caption(key.cut_left(width), label, small, t.muted);
                    key.cut_left(10.);
                }
            }
        }
        let header = r.cut_top(30.);
        ui.p.fill(header.with_h(1.), t.line);
        let (_, name, cells) = columns(header);
        let small = ui.style().with_size(12.);
        ui.caption(name, self.words.t("field.name"), small, t.muted);
        for (i, cell) in cells.into_iter().enumerate() {
            let id = Id::of(("usage-sort", i));
            let sorted = self.session.usage.sort == Some(i);
            let label = format!(
                "{}{}",
                self.words.t(headings[i]),
                if sorted { " ↓" } else { "" }
            );
            ui.caption(cell, &label, small, if sorted { t.ink } else { t.muted });
            if sidebar::hit(ui, id, cell, self.words.t("usage.sort")) {
                self.session.sort_usage(i);
                ui.repaint();
            }
        }
        let mut scroll = std::mem::take(&mut self.usage.scroll);
        let mut open = None;
        let rows = self.session.usage_rows();
        scroll_view(ui, Id::of("usage-table"), r, &mut scroll, |ui, mut list| {
            for vm in &rows {
                let row = list.with_h(44.);
                list.y += 44.;
                ui.p.fill(row.with_h(1.), t.line);
                let id = Id::of(("usage-row", &vm.id));
                if ui.hovered(id) {
                    ui.p.rounded(row.pad(0., 1.), 6., t.hover);
                }
                let (logo, name, cells) = columns(row);
                let ink = if vm.state.can_start() { t.muted } else { t.ink };
                self.hints
                    .icons()
                    .get(&crate::identity::Target::sandbox(vm))
                    .paint(ui, logo, t.page, lit(vm));
                let tip = sidebar::row_label(ui, Some(name), &vm.name, ui.style().weight(500), ink);
                if sidebar::hit(ui, id, row, tip) {
                    open = Some(vm.id.clone());
                }
                for (i, (cell, reading)) in
                    cells.into_iter().zip(self.session.vm_usage(vm)).enumerate()
                {
                    let mut at = cell.center_v(28.);
                    let number = if reading.ratio.is_some() {
                        at.cut_top(19.)
                    } else {
                        at
                    };
                    fit(
                        ui,
                        number,
                        &reading.label(self.words, i != 0),
                        12.,
                        false,
                        ink,
                    );
                    self.usage.bar(ui, id.with(i), at, &reading);
                }
            }
            rows.len() as f32 * 44. + self.foot
        });
        self.usage.scroll = scroll;
        if let Some(vm) = open {
            self.nav.show(&vm, Section::Overview);
            self.choose(vm);
            ui.repaint();
        }
    }
}

fn columns(mut row: Rect) -> (Rect, Rect, [Rect; 3]) {
    let gap = if row.w < 560. { 8. } else { 14. };
    let icon = row.cut_left(18.).center_v(18.);
    row.cut_left(gap);
    let width = (row.w - 3. * gap) / 4.1;
    let name = row.cut_left(1.1 * width);
    let cells = std::array::from_fn(|_| {
        row.cut_left(gap);
        row.cut_left(width)
    });
    (icon, name, cells)
}

#[cfg(test)]
mod tests;
