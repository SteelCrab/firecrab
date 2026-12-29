use super::*;
use crate::look::grid::Caption;
use crate::sizes::{self, Rule, Rules};
use podbag_ui::widgets::text_field::plain_field;
use std::time::{Duration, Instant};

pub(super) struct Number {
    pub input: TextInput,
    exact: Option<u32>,
    focused: bool,
    repeat: Option<(Id, Instant)>,
}

impl Number {
    pub fn new(id: Id, n: Option<u32>, rule: Rule, w: Words) -> Self {
        let input = TextInput::new(
            id,
            "",
            TextStyle::new(13.).weight(600),
            look::window(false).ink,
        );
        let mut field = Self {
            input,
            exact: None,
            focused: false,
            repeat: None,
        };
        if let Some(n) = n {
            field.set(n, rule, w);
        }
        field
    }

    pub fn set(&mut self, n: u32, rule: Rule, w: Words) {
        self.exact = Some(n);
        self.input.set_content(&rule.display(n, w.lang));
    }

    pub fn value(&self, rule: Rule, w: Words) -> Option<u32> {
        rule.read(self.input.content(), w.lang, self.exact)
    }

    fn button(&mut self, ui: &mut Ui, at: Rect, up: bool, available: bool) -> bool {
        let id = self.input.id.with(up);
        let t = ui.theme;
        let ink = if available {
            t.ink
        } else {
            t.muted.with_alpha(0.45)
        };
        if available && ui.hovered(id) {
            ui.p.rounded(at, 6., t.hover);
        }
        ui.label(
            at.center_h(11.),
            if up { "+" } else { "−" },
            ui.style().with_size(15.),
            ink,
        );
        if !available {
            return false;
        }
        ui.p.hitbox(at, id, CursorIcon::Pointer);
        ui.focusable(id, FocusKind::Activate, at, 6.);
        let click = ui.clicked(id);
        if ui.pressed(id).is_some() {
            self.repeat = Some((id, ui.now() + Duration::from_millis(400)));
        }
        if let Some((held, due)) = self.repeat
            && held == id
        {
            if !ui.is_active(id) {
                self.repeat = None;
            } else if ui.now() >= due {
                let next = ui.now() + Duration::from_millis(85);
                self.repeat = Some((id, next));
                ui.repaint_at(next);
                return true;
            } else {
                ui.repaint_at(due);
            }
        }
        click
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        mut row: Rect,
        rule: Rule,
        w: Words,
        error: Option<&str>,
        enabled: bool,
    ) -> (Option<u32>, bool) {
        let mut edited = false;
        let t = ui.theme;
        let id = self.input.id;
        let old = self.value(rule, w);
        let frame = row.cut_left(120.).center_v(32.);
        let focused = enabled && ui.has_focus(id);
        if self.focused
            && !focused
            && let Some(n) = old
        {
            self.set(n, rule, w);
        }
        self.focused = focused;
        let bad = rule.invalid(self.input.content(), old) || error.is_some();
        let border = if bad {
            t.red
        } else if focused {
            t.accent
        } else {
            t.line
        };
        ui.p.bordered(frame, 8., t.surface, if focused { 1.5 } else { 1. }, border);
        let mut middle = frame.pad(1., 1.);
        for up in [false, true] {
            let at = if up {
                middle.cut_right(30.)
            } else {
                middle.cut_left(30.)
            };
            let next = old.and_then(|n| rule.step(n, up));
            let key = if up {
                NamedKey::ArrowUp
            } else {
                NamedKey::ArrowDown
            };
            if (self.button(ui, at, up, enabled && next.is_some())
                || enabled && ui.key_for(id, key))
                && let Some(n) = next
            {
                self.set(n, rule, w);
                edited = true;
                ui.repaint();
            }
        }
        ui.p.fill(middle.with_w(1.), t.line);
        ui.p.fill(middle.with_w(1.).translate(middle.w - 1., 0.), t.line);
        let width = ui.text(self.input.content(), self.input.style).width;
        let pad = ((middle.w - width) / 2.).clamp(3., 23.);
        if plain_field(
            ui,
            &mut self.input,
            middle.inset(pad, 0., 2., 0.),
            None,
            enabled,
        ) {
            edited = true;
            ui.repaint();
        }
        let n = self.value(rule, w);
        let unit = rule.unit(w);
        let style = ui.style().with_size(12.);
        row.cut_left(8.);
        let width = ui.text(&unit, style).width.ceil() + 10.;
        ui.label(row.cut_left(width).with_w(width - 9.), &unit, style, t.ink2);
        let hint = error
            .map(str::to_owned)
            .unwrap_or_else(|| rule.hint(self.input.content(), n, w));
        let ink = if rule.invalid(self.input.content(), n) || error.is_some() {
            t.red
        } else if n.is_some_and(|v| rule.warning(v)) {
            t.amber
        } else {
            t.muted
        };
        if ui.text(&hint, style).width <= row.w {
            ui.caption(row, &hint, style, ink);
        } else if row.w > 0. {
            ui.tooltip(id.with("hint"), row, &hint);
            let area = row.center_v(32.);
            ui.clip(area, |ui| {
                ui.paragraph(area.x, area.y, area.w, &hint, style.line_height(16.), ink);
            });
        }
        (n, edited)
    }
}

pub(super) struct Fields(pub [Number; 3]);

impl Fields {
    pub fn new(ids: [&str; 3], values: [u32; 3], rules: Rules, w: Words) -> Self {
        Self(std::array::from_fn(|i| {
            Number::new(Id::of(ids[i]), Some(values[i]), rules[i], w)
        }))
    }
    pub fn values(&self, rules: Rules, w: Words) -> [Option<u32>; 3] {
        std::array::from_fn(|i| self.0[i].value(rules[i], w))
    }
    pub fn enter(&self, ui: &mut Ui) -> bool {
        self.0
            .iter()
            .any(|n| ui.key_for(n.input.id, NamedKey::Enter))
    }

    pub fn size(
        &mut self,
        ui: &mut Ui,
        group: Id,
        row: Rect,
        rules: Rules,
        w: Words,
        active: bool,
    ) {
        let [cpu, ram, _] = self.values(rules, w);
        let service = rules[0].service;
        let on = cpu
            .zip(ram)
            .and_then(|(c, m)| sizes::selected(c, m, service));
        let t = ui.theme;
        let area = row.with_w(row.w.min(398.)).center_v(row.h.min(50.));
        ui.p.rounded(area, 9., t.sunken);
        let mut buttons = area.pad(3., 3.);
        let width = buttons.w / 4.;
        let mut choice = None;
        let mut focus = on;
        for (i, key) in sizes::NAMES.iter().enumerate() {
            let id = group.with(i);
            let at = buttons.cut_left(width).pad(1., 0.);
            let selected = on == Some(i);
            let enabled = active && sizes::fits(i, &rules);
            if selected {
                ui.p.rounded(at, 7., t.page);
            } else if enabled && ui.hovered(id) {
                ui.p.rounded(at, 7., t.hover);
            }
            if enabled {
                ui.p.hitbox(at, id, CursorIcon::Pointer);
                ui.focus_alias(id, group);
                if focus.is_none() {
                    focus = Some(i)
                }
                if ui.clicked(id) {
                    ui.focus(Some(group));
                    choice = Some(i);
                }
            } else if active {
                ui.p.hitbox(at, id, CursorIcon::Default);
                ui.tooltip(id, at, w.t("edit.limit"));
            }
            if enabled && focus == Some(i) {
                ui.focusable(group, FocusKind::Group, at, 7.);
            }
            let (cpu, ram) = sizes::preset(i, service);
            let detail = format!("{} {} · {}", cpu, w.t("field.cpu"), w.gb(ram / 1024));
            let half = at.h / 2.;
            for (text, y, size, ink) in [
                (w.t(key), 0., 13., t.ink),
                (&detail[..], half, 11., t.muted),
            ] {
                let mut style =
                    ui.style()
                        .with_size(size)
                        .weight(if selected && y == 0. { 600 } else { 400 });
                let mut len = ui.text(text, style).width;
                if len > at.w - 2. {
                    style = style.with_size((size * (at.w - 2.) / len).max(8.));
                    len = ui.text(text, style).width;
                }
                let r = at
                    .with_h(half)
                    .translate(0., y)
                    .center_h(len.ceil().min(at.w));
                ui.label(
                    r,
                    text,
                    style,
                    if enabled { ink } else { ink.with_alpha(0.45) },
                );
            }
        }
        if !active {
            return;
        }
        let back = ui.key_for(group, NamedKey::ArrowLeft) || ui.key_for(group, NamedKey::ArrowUp);
        if back || ui.key_for(group, NamedKey::ArrowRight) || ui.key_for(group, NamedKey::ArrowDown)
        {
            choice = (1..=4)
                .map(|n| {
                    (on.unwrap_or(if back { 0 } else { 3 }) + if back { 4 - n } else { n }) % 4
                })
                .find(|&i| sizes::fits(i, &rules));
        }
        if let Some(i) = choice {
            let (cpu, ram) = sizes::preset(i, service);
            self.0[0].set(cpu, rules[0], w);
            self.0[1].set(ram, rules[1], w);
            ui.repaint();
        }
    }
}
