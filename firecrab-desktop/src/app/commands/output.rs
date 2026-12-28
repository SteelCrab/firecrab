use std::ops::Range;
use std::time::Duration;

use podbag_ui::selection::{Selection, TextPos};
use podbag_ui::ui::Ui;
use podbag_ui::{
    Color, CursorIcon, FocusKind, Id, NamedKey, Point, Rect, TextStyle, VirtualList, rgb,
};

use crate::commands::{Form, Run};
use crate::icons::Icon;
use crate::look::{self, Kind};
use crate::session::Session;
use crate::words::label;

const STEP: f32 = 19.;
const ERROR: Color = rgb(0xf2938c);

pub(super) struct Output {
    text: String,
    rows: Vec<Range<usize>>,
    list: VirtualList,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            text: String::new(),
            rows: Vec::new(),
            list: VirtualList::variable(STEP, STEP),
        }
    }
}

impl Output {
    pub(super) fn card(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        session: &Session,
        form: &Form,
        dark: bool,
        show: &mut bool,
    ) -> (f32, bool, bool) {
        let mut copied = false;
        let words = session.words;
        let t = look::screen(dark);
        let window = std::mem::replace(&mut ui.theme, t);
        let line = form.line();
        let run = session
            .commands
            .run(&line.path)
            .filter(|run| run.line == line);
        let running = run.is_some_and(Run::running);
        let end = run.and_then(|run| run.end.as_ref());
        let failed = end.is_some_and(|end| !end.exit.success());
        let issue = run.and_then(|run| session.command_issue(run));
        let text = issue.as_ref().map_or_else(
            || run.map_or("", |run| run.output.text.as_str()),
            |issue| issue.text.as_str(),
        );
        let shown = line.shown();
        let mono = ui.style().mono().line_height(20.);
        let toggle = words.t(if *show {
            "command.hide_line"
        } else {
            "command.show_line"
        });
        let toggle_width = look::button_width(ui, toggle);
        let compact = run.is_none()
            && area.w > toggle_width + look::button_width(ui, form.run_label(words, false)) + 80.;
        let space = if compact {
            look::button_width(ui, form.run_label(words, false)) + 8.
        } else {
            0.
        };
        let preview = show.then(|| preview(ui, &shown, area.w - 40., mono));
        let typed = area.with_h(50. + preview.as_ref().map_or(0., |p| p.height + 12.));
        let mut y = typed.bottom();
        let removed = run.is_some_and(|run| run.output.removed);
        if removed {
            y += 24.;
        }
        let mut output = Rect::new(area.x + 20., y + 15., area.w - 40., 0.);
        if !text.is_empty() {
            let room = area.bottom() - output.y - 16. - 53.;
            let cap = (ui.bounds().h * 0.42).max(300.) - 31.;
            let height = if room >= 6. * STEP {
                room.min(cap)
            } else {
                cap
            };
            output.h = self.layout(ui, output.with_h((height / STEP).floor() * STEP), text);
            y = output.bottom() + 16.;
        }
        if running {
            ui.repaint_at(ui.now() + Duration::from_millis(250));
        }
        let status = run
            .filter(|_| issue.is_none())
            .map(|r| r.status(words))
            .unwrap_or_default();
        let fallback = run.is_some_and(Run::failed_to_start);
        let button = if fallback {
            words.t("term.window")
        } else if running && line.needs_terminal() {
            words.t("ai.stop")
        } else if running {
            words.of(label::STOP)
        } else {
            form.run_label(words, end.is_some())
        };
        let width = look::button_width(ui, button).min(area.w - 56.);
        let room = area.w - width - if text.is_empty() { 44. } else { 80. };
        let note =
            ui.p.layout_wrapped(&status, ui.style().line_height(19.), room);
        let footer = if compact {
            typed.with_h(50.)
        } else {
            Rect::new(area.x, y, area.w, 53_f32.max(note.height + 24.))
        };
        let height = footer.bottom().max(typed.bottom()) - area.y;
        ui.p.rounded(area.with_h(height), 10., t.page);
        let at = Rect::new(typed.x + 12., typed.y + 11., toggle_width, 28.);
        if look::button(ui, Id::of("command-line"), at, toggle, Kind::Soft, true) {
            *show = !*show;
        }
        if let Some(preview) = preview {
            ui.p.draw_text(&preview, typed.x + 20., typed.y + 50., t.ink);
            ui.label(
                Rect::new(typed.x + 20., typed.y + 50., 14., 20.),
                "$",
                mono,
                t.muted,
            );
        }
        let copy = Rect::new(typed.right() - 38. - space, typed.y + 11., 28., 28.);
        if look::icon_button(
            ui,
            Id::of("copy-line"),
            copy,
            Icon::Copy,
            words.of(label::COPY),
            false,
            true,
        ) {
            ui.p.clipboard().write(shown);
            copied = true;
        }
        if removed {
            let at = Rect::new(typed.x + 20., typed.bottom(), typed.w - 40., 24.);
            ui.label(at, words.of(label::OUTPUT_REMOVED), ui.style(), t.amber);
        }
        if !text.is_empty() {
            ui.p.fill(Rect::new(typed.x, typed.bottom(), typed.w, 1.), t.line);
            self.paint(ui, output, if failed { ERROR } else { t.ink2 });
        }
        if !compact {
            ui.p.fill(footer.with_h(1.), t.line);
        }
        let mut row = footer.inset(20., 1., 12., 0.).center_v(28.);
        let at = row.cut_right(width);
        if !text.is_empty() {
            row.cut_right(8.);
            if look::icon_button(
                ui,
                Id::of("copy-result"),
                row.cut_right(28.),
                Icon::Copy,
                words.of(label::COPY_RESULT),
                false,
                true,
            ) {
                ui.p.clipboard().write(text.to_owned());
                copied = true;
            }
        }
        ui.p.draw_text(
            &note,
            row.x,
            row.center_v(note.height).y,
            if failed { ERROR } else { t.muted },
        );
        let kind = if running {
            Kind::Soft
        } else if form.warning(words).is_some() {
            Kind::Danger
        } else {
            Kind::Strong
        };
        let enabled = running
            || (session.commands.can_run(&line.path)
                && form.command.error.is_none()
                && form
                    .fields()
                    .iter()
                    .all(|f| !f.loading && f.problem.is_none()));
        let id = if fallback { "command-window" } else { "run" };
        let clicked = look::button(ui, Id::of(id), at, button, kind, enabled);
        ui.theme = window;
        (height, clicked, copied)
    }

    fn layout(&mut self, ui: &mut Ui, r: Rect, text: &str) -> f32 {
        let id = Id::of("command-output");
        let changed = text != self.text;
        let resized = r.w != self.list.viewport().w;
        let dy = ui.take_scroll(id, 3. * STEP);
        self.list.scroll_px(dy);
        if ui.has_focus(id) {
            if ui.key_for(id, NamedKey::PageUp) {
                self.list.scroll_px(self.list.viewport().h);
            } else if ui.key_for(id, NamedKey::PageDown) {
                self.list.scroll_px(-self.list.viewport().h);
            } else if ui.key_for(id, NamedKey::Home) {
                self.list.set_offset(0.);
            } else if ui.key_for(id, NamedKey::End) {
                self.list.scroll_to_end();
            }
        }
        let follow = self.list.at_end();
        if changed {
            if !text.starts_with(&self.text) && ui.selection(id).is_some() {
                ui.clear_selection();
            }
            self.text.clear();
            self.text.push_str(text);
        }
        if changed || resized {
            self.rows.clear();
            let mut start = 0;
            // Limit the cost of shaping a long line. Break unspaced ASCII on a full row.
            let cell = ui.text("0", output_style()).width.max(1.);
            let columns = (r.w / cell).clamp(1., 1024.) as usize;
            let block = (1024 / columns) * columns;
            for line in text.split_inclusive('\n') {
                let end = start + line.strip_suffix('\n').unwrap_or(line).len();
                while end - start > block {
                    let next = text.floor_char_boundary(start + block);
                    self.rows.push(start..next);
                    start = next;
                }
                self.rows.push(start..end);
                start = end + 1;
            }
            self.list.invalidate();
        }
        let style = output_style();
        self.list.layout_measured(r, self.rows.len(), follow, |i| {
            ui.p.layout_wrapped(&text[self.rows[i].clone()], style, r.w)
                .height
                .max(STEP)
        });
        self.list.content_height().min(r.h)
    }

    fn position(&mut self, ui: &mut Ui, p: Point) -> TextPos {
        let Some(i) = self.list.row_near(p.y) else {
            return TextPos::default();
        };
        let r = self.list.row_rect(i);
        let bytes = self.rows[i].clone();
        let layout =
            ui.p.layout_wrapped(&self.text[bytes.clone()], output_style(), r.w);
        let local = Point::new(p.x - r.x, p.y - r.y);
        TextPos::new(0, bytes.start + layout.index_at(local))
    }

    fn select(&mut self, ui: &mut Ui, id: Id, area: Rect) {
        let old = ui.selection(id);
        let mut sel = old;
        if let Some(press) = ui.pressed(id) {
            ui.focus(Some(id));
            let at = self.position(ui, press.pos);
            if press.shift
                && let Some(s) = &mut sel
            {
                s.extend(self.text.as_str(), at);
            } else {
                sel = Some(Selection::begin(self.text.as_str(), at, press.clicks));
            }
        } else if ui.is_active(id)
            && let Some(point) = ui.pointer()
            && let Some(s) = &mut sel
        {
            let by = point.y.clamp(area.y, area.bottom()) - point.y;
            if by != 0. && self.list.scroll_px(by.clamp(-40., 40.)) {
                ui.repaint_at(ui.now() + Duration::from_millis(16));
            }
            let pos = self.position(ui, point);
            s.extend(self.text.as_str(), pos);
        }
        if ui.has_focus(id) && ui.shortcut('a', false) {
            sel = Some(Selection::all(self.text.as_str()));
        }
        if let Some(s) = sel
            && (sel != old || ui.released(id))
        {
            let text = (!ui.is_active(id)).then(|| s.text(self.text.as_str()));
            ui.set_selection(id, s, text);
        }
    }

    fn paint(&mut self, ui: &mut Ui, r: Rect, ink: Color) {
        let id = Id::of("command-output");
        let entire = self.list.content_height();
        if entire > r.h {
            ui.p.scroll_region(r.pad(-20., -14.), id);
        }
        ui.p.hitbox(r, id, CursorIcon::Text);
        ui.focusable(id, FocusKind::Group, r, 4.);
        self.select(ui, id, r);
        let selected = ui.selection(id);
        ui.clip(r, |ui| {
            for i in self.list.visible() {
                let at = self.list.row_rect(i);
                let bytes = self.rows[i].clone();
                let layout =
                    ui.p.layout_wrapped(&self.text[bytes.clone()], output_style(), at.w);
                if let Some(s) = selected {
                    let from = s.start().index.max(bytes.start);
                    let to = s.end().index.min(bytes.end);
                    if from < to {
                        for mark in layout.selection_rects(from - bytes.start..to - bytes.start) {
                            ui.p.fill(mark.translate(at.x, at.y), ui.theme.selection());
                        }
                    }
                }
                ui.p.draw_text(&layout, at.x, at.y, ink);
            }
        });
        if entire > r.h {
            let h = (r.h * r.h / entire).max(20.);
            let y = r.y + (r.h - h) * self.list.offset() / (entire - r.h);
            ui.p.rounded(
                Rect::new(r.right() + 10., y, 4., h),
                2.,
                ui.theme.muted.with_alpha(0.45),
            );
        }
    }
}

fn output_style() -> TextStyle {
    TextStyle::new(12.5).mono().line_height(STEP)
}

/// Keep the hyphens of an option together, and leave room for the prompt.
fn preview(ui: &mut Ui, line: &str, width: f32, style: TextStyle) -> podbag_ui::TextLayout {
    let mut wrapped = String::from("  ");
    let mut start = 0;
    for word in line.split(' ') {
        let before = wrapped.len();
        if before > 2 {
            wrapped.push(' ');
        }
        wrapped.push_str(word);
        if before > 2 && ui.text(&wrapped[start..], style).width > width {
            wrapped.replace_range(before..=before, "\n");
            start = before + 1;
        }
    }
    ui.p.layout_wrapped(&wrapped, style, width)
}
