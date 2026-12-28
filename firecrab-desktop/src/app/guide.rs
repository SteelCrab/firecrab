//! The first steps and the strip of tips, in the window.

use podbag_ui::ui::Ui;
use podbag_ui::{CursorIcon, FocusKind, Id, NamedKey, Rect, TextStyle};

use super::{Desktop, Dialog, INSET, art, column};
use crate::create::Size;
use crate::guide::Page;
use crate::icons::Icon;
use crate::look::{self, Kind};
use crate::tips::{Face, Place};
use crate::words::{Words, label};

impl Desktop {
    pub(super) fn paint_guide(&mut self, ui: &mut Ui, area: Rect) {
        let Some(guide) = self.hints.guide() else {
            return;
        };
        let (page, step) = (guide.page(), guide.step());
        let mut size = guide.size;
        let dark = self.dark(ui);
        let folder = self.session.snapshot().is_some_and(|s| s.abilities.folder);
        let t = ui.theme;
        let scale = if area.w < 760. { 0.8 } else { 1. };
        let width = (area.w - 2. * INSET).min(760.);
        let mut left = area.center(width, 300.).translate(0., -12.);
        let right = (area.w >= 680.).then(|| {
            let right = left.cut_right(340. * scale).center_v(300. * scale);
            left.cut_right(44.);
            right
        });
        let buttons = left.cut_bottom(30.);
        let number = left.cut_top(20.);
        if let Some((i, count)) = step {
            let text = format!("{i} / {count}");
            ui.label(number, &text, TextStyle::new(12.).line_height(20.), t.muted);
        }
        let (title, text) = self.words.page(page, Face::Window, folder);
        let heading = TextStyle::new(21.).weight(600).line_height(28.);
        let mut y = left.y + 10.;
        let width = heading_width(ui, title, heading, left.w);
        y += look::paragraph(ui, (left.x, y), width, title, heading, t.ink) + 8.;
        y += look::paragraph(
            ui,
            (left.x, y),
            left.w,
            &text,
            ui.style().line_height(20.),
            t.ink2,
        );

        let active = self.dialog.is_none() && !self.quitting;
        let enter = active && self.guide_enter(ui);
        if page == Page::Size {
            let rows = Rect::new(left.x, y + 14., left.w, 114.);
            size = sizes(ui, rows, self.words, size, dark, active);
            if right.is_none() {
                let facts = self.words.size_facts(Size::ALL[size]);
                ui.label(
                    Rect::new(left.x, rows.bottom() + 4., left.w, 20.),
                    &look::isolate(&facts),
                    ui.style(),
                    t.ink2,
                );
            }
            if let Some(guide) = self.hints.guide_mut() {
                guide.size = size;
            }
        } else if page == Page::Places {
            let at = Rect::new(left.x, y + 16., left.w, 20.);
            self.check_tips(ui, at, false);
            if right.is_none() {
                let mut row = at.translate(0., 32.);
                for face in [Face::Window, Face::Terminal, Face::Browser] {
                    let (name, way) = self.words.face(face, Face::Window);
                    ui.label(
                        row.with_w(112.),
                        &look::isolate(name),
                        ui.style().weight(500),
                        t.ink,
                    );
                    ui.label(
                        row.inset(112., 0., 0., 0.),
                        &look::isolate(way),
                        ui.style(),
                        t.muted,
                    );
                    row.y += 22.;
                }
            }
        }
        if let Some(right) = right {
            art::draw(ui, right, page, self, size, dark, folder);
        }

        self.guide_buttons(ui, buttons, enter);
        if page == Page::Welcome {
            let name = self.words.lang.name();
            let width = look::button_width(ui, name);
            let at = Rect::new(area.right() - INSET - width, area.y + 8., width, 28.);
            if look::button(ui, Id::of("guide-language"), at, name, Kind::Quiet, active) {
                self.dialog = Some(Dialog::Language);
            }
        }
    }

    fn guide_enter(&mut self, ui: &mut Ui) -> bool {
        // A terminal can send one Enter back on close. Any other input takes over.
        if ui.p.focused().is_some() || ui.keys().any(|(_, k)| !k.is(NamedKey::Enter)) {
            self.ignore_guide_enter = false;
        }
        // The framework already gave Enter to the focused control.
        let Some(i) = ui
            .keys()
            .find(|(_, k)| k.is(NamedKey::Enter) && k.plain() && !k.repeat)
            .map(|(i, _)| i)
        else {
            return false;
        };
        ui.consume_key(i);
        !std::mem::take(&mut self.ignore_guide_enter)
    }

    fn guide_buttons(&mut self, ui: &mut Ui, mut row: Rect, enter: bool) {
        let Some(guide) = self.hints.guide() else {
            return;
        };
        let create = guide.chosen_size().is_some();
        let (back, last) = (guide.can_go_back(), guide.is_last());
        let step = guide.step();
        let next = match guide.page() {
            Page::Welcome => label::START_GUIDE,
            Page::Places if create => label::CREATE_SANDBOX,
            Page::Places => label::BEGIN,
            _ => label::NEXT,
        };
        let mut button = |ui: &mut Ui, key: &str, text, kind, enabled| {
            let label = self.words.of(text);
            let width = look::button_width(ui, label);
            let at = if kind == Kind::Quiet {
                row.cut_right(width)
            } else {
                row.cut_left(width)
            };
            row.cut_left(8.);
            look::button(ui, Id::of(key), at, label, kind, enabled)
        };
        let go = button(ui, "guide-next", next, Kind::Strong, true);
        let prev = step.is_some() && button(ui, "guide-back", label::BACK, Kind::Soft, back);
        let skip = if step.is_none() {
            button(ui, "guide-skip", label::SKIP, Kind::Soft, true)
        } else {
            (!last || create) && button(ui, "guide-skip", label::SKIP, Kind::Quiet, true)
        };

        if self.dialog.is_some() || self.quitting {
            return;
        }
        if skip || ui.key_pressed(NamedKey::Escape).is_some() {
            self.hints.end_guide();
            ui.focus(None);
        } else if prev || ui.key_pressed(NamedKey::ArrowLeft).is_some() {
            if let Some(guide) = self.hints.guide_mut() {
                guide.back();
            }
        } else if go || enter || ui.key_pressed(NamedKey::ArrowRight).is_some() {
            if last {
                ui.focus(None);
            }
            if let Some(size) = self.hints.next_page() {
                self.open_new(size);
            }
        }
    }

    pub(super) fn paint_tip(&mut self, ui: &mut Ui, area: &mut Rect) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        let place = Place {
            face: Face::Window,
            abilities: snapshot.abilities,
            tray: self.has_tray(),
        };
        let Some(text) = self.hints.tip(&place) else {
            return;
        };
        let shown = *self.shown_tip.get_or_insert(text);
        let tip = self.words.tip(shown, false);
        let text = tip.as_str();
        let t = ui.theme;
        let heading = self.words.of(label::TIP);
        let bold = TextStyle::new(12.).weight(600);
        let style = TextStyle::new(12.5).line_height(18.);
        let title_width = ui.text(heading, bold).width.ceil() + 1.;
        let check_width = ui
            .text(self.words.of(label::SHOW_AT_START), TextStyle::new(12.))
            .width
            .ceil()
            + 23.;
        let mut row = column(*area).inset(0., 0., -6., 0.);
        let mut nav = row.cut_right(84.);
        row.cut_right(12.);
        let check = row.cut_right(check_width);
        row.cut_right(12.);
        let title = row.cut_left(title_width);
        row.cut_left(12.);
        let two = ui.text(text, style).width > row.w;
        let strip = area.cut_bottom(if two { 58. } else { 40. });
        self.messages.tip_height = strip.h;
        ui.p.fill(strip, t.sunken);
        ui.p.fill(strip.with_h(1.), t.line);
        let at = |r: Rect| Rect::new(r.x, strip.y, r.w, strip.h);
        ui.label(at(title), &look::isolate(heading), bold, t.muted);
        let text_at = at(row).center_v(if two { 36. } else { 18. });
        look::paragraph(ui, (row.x, text_at.y), row.w, text, style, t.ink2);
        self.check_tips(ui, at(check).center_v(28.), true);
        for (key, icon, label) in [
            ("tip-before", Icon::Left, label::TIP_BEFORE),
            ("tip-after", Icon::Right, label::TIP_AFTER),
            ("tip-close", Icon::Close, label::CLOSE),
        ] {
            let button = at(nav.cut_left(28.)).center_v(28.);
            let tip = self.words.of(label);
            if look::icon_button(ui, Id::of(key), button, icon, tip, false, true) {
                self.shown_tip = None;
                if icon == Icon::Close {
                    self.hints.show_tips(false);
                } else {
                    self.hints.next_tip_from(&place, shown, icon == Icon::Left);
                }
            }
        }
    }

    fn check_tips(&mut self, ui: &mut Ui, at: Rect, small: bool) {
        let t = ui.theme;
        let (size, style, ink, text) = if small {
            (14., TextStyle::new(12.), t.muted, label::SHOW_AT_START)
        } else {
            (16., ui.style(), t.ink, label::TIPS_AT_START)
        };
        let label = self.words.of(text);
        let width = ui.text(label, style).width.ceil() + size + 9.;
        let hit = at.with_w(width.min(at.w));
        let mut line = hit;
        let mark = line.cut_left(size).center_v(size);
        let checked = self.hints.tips_at_start();
        if checked {
            ui.p.rounded(mark, 4., ink);
            ui.p.icon(Icon::Check.id(), mark.expand(1.), t.page);
        } else {
            ui.p.bordered(mark, 4., t.page, 1., look::faint(self.dark(ui)));
        }
        line.cut_left(8.);
        ui.label(line, &look::isolate(label), style, ink);
        let id = Id::of("tips-at-start");
        ui.p.hitbox(hit, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Activate, hit, 4.);
        if self.dialog.is_none() && ui.clicked(id) {
            self.hints.set_tips_at_start(!checked);
        }
    }
}

/// Balance a long heading over two lines instead of leaving one word on its own.
fn heading_width(ui: &mut Ui, title: &str, style: TextStyle, width: f32) -> f32 {
    if ui.text(title, style).width <= width {
        return width;
    }
    let mut best = width;
    for (at, _) in title.match_indices(' ') {
        let first = ui.text(&title[..at], style).width;
        let last = ui.text(&title[at + 1..], style).width;
        best = best.min(first.max(last).ceil() + 1.);
    }
    best
}

fn sizes(
    ui: &mut Ui,
    mut rows: Rect,
    words: Words,
    mut chosen: usize,
    dark: bool,
    active: bool,
) -> usize {
    let count = Size::ALL.len();
    let before = chosen;
    if active && ui.key_pressed(NamedKey::ArrowDown).is_some() {
        chosen = (chosen + 1) % count;
    } else if active && ui.key_pressed(NamedKey::ArrowUp).is_some() {
        chosen = (chosen + count - 1) % count;
    }
    if chosen != before && ui.focus_visible() {
        ui.focus(Some(Id::of(("guide-size", chosen))));
    }
    let t = ui.theme;
    let style = ui.style().weight(500);
    let small = TextStyle::new(12.);
    ui.p.fill(rows.with_h(1.), t.line);
    for i in 0..count {
        let id = Id::of(("guide-size", i));
        let mut row = rows.cut_top(38.);
        ui.p.hitbox(row, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Activate, row.pad(0., 5.), 4.);
        if active && ui.clicked(id) {
            chosen = i;
        }
        ui.p.fill(row.with_h(1.).translate(0., row.h), t.line);
        let mark = row.cut_left(16.).center_v(16.);
        if i == chosen {
            ui.p.rounded(mark, 8., t.ink);
            ui.p.rounded(mark.center(6., 6.), 3., t.page);
        } else {
            ui.p.bordered(mark, 8., t.page, 1., look::faint(dark));
        }
        row.cut_left(10.);
        let (name, text) = words.size(i);
        let width = ui.text(name, style).width.ceil() + 1.;
        ui.label(row.cut_left(width), &look::isolate(name), style, t.ink);
        row.cut_left(8.);
        if i == Size::MEDIUM {
            let hint = words.of(label::RECOMMENDED);
            let width = ui.text(hint, small).width.ceil() + 1.;
            ui.label(row.cut_right(width), &look::isolate(hint), small, t.muted);
            row.cut_right(10.);
        }
        ui.label(row, &look::isolate(text), small, t.muted);
    }
    chosen
}
