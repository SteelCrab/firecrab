//! Short controls for the decisions a command asks for.

use super::*;
use crate::commands::Form;
use crate::plans::{Asked, Control, Days, Weekday, When};
use podbag_ui::widgets::checkbox::checkbox;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Controls {
    pub marks: HashMap<crate::commands::Value, HashMap<String, (crate::identity::Art, bool)>>,
    custom: HashMap<String, TextInput>,
    timing: Option<Timing>,
    pub search: images::Picker,
    pub installed: Vec<String>,
    pub invalid: bool,
}

struct Timing {
    days: Days,
    time: TextInput,
    date: TextInput,
    offset: TextInput,
}

fn edit(key: &str, value: &str, hint: &str) -> TextInput {
    let mut entry = inside::input(Id::of(("timing", key)), hint);
    entry.set_content(value);
    entry
}

impl Timing {
    fn new(form: &Form, w: Words) -> Self {
        let when = When::read(form).unwrap_or_else(|| When {
            days: Days::Daily,
            time: "09:00".into(),
        });
        let (date, offset) = match &when.days {
            Days::Once { date, offset } => (date.as_str(), offset.as_str()),
            _ => ("", "Z"),
        };
        Self {
            time: edit("time", &when.time, "HH:MM"),
            date: edit("date", date, "YYYY-MM-DD"),
            offset: edit("offset", offset, w.t("plan.when.offset")),
            days: when.days,
        }
    }

    fn show(&mut self, ui: &mut Ui, area: &mut Rect, w: Words, enabled: bool) -> Option<When> {
        let mut row = *area;
        let choices = [
            Days::Daily,
            Days::Weekdays,
            Days::Weekend,
            Days::On(vec![]),
            Days::Once {
                date: String::new(),
                offset: String::new(),
            },
        ];
        let selected = choices
            .iter()
            .position(|d| d.key() == self.days.key())
            .unwrap_or_default();
        let labels = choices.each_ref().map(|d| Item::Option(w.t(d.key())));
        let mut changed = false;
        if let Some(i) = select(
            ui,
            Id::of("when-day"),
            row.cut_left(row.w.min(220.) * 0.64),
            &labels,
            selected,
            enabled,
        ) {
            self.days = choices[i].clone();
            changed = true;
        }
        row.cut_left(8.);
        changed |= text_field(
            ui,
            &mut self.time,
            row.with_w(row.w.min(112.)),
            None,
            enabled,
        );
        match &mut self.days {
            Days::On(days) => {
                let mut row = area.translate(0., 38.);
                let count = (row.w / 72.).floor().max(1.) as usize;
                for (i, day) in Weekday::ALL.into_iter().enumerate() {
                    if i % count == 0 {
                        row = area.with_h(30.).translate(0., area.h + 4.);
                        area.h += 34.;
                    }
                    let mut yes = days.contains(&day);
                    if checkbox(
                        ui,
                        Id::of(day.key()),
                        row.cut_left(72.),
                        Some(&mut yes),
                        w.t(day.key()),
                        enabled,
                    ) {
                        if yes {
                            days.push(day);
                        } else {
                            days.retain(|d| *d != day);
                        }
                        changed = true;
                    }
                }
            }
            Days::Once { date, offset } => {
                let mut row = area.translate(0., 38.);
                changed |= text_field(
                    ui,
                    &mut self.date,
                    row.cut_left(row.w.min(320.) * 0.57),
                    None,
                    enabled,
                );
                row.cut_left(8.);
                changed |= text_field(
                    ui,
                    &mut self.offset,
                    row.with_w(row.w.min(144.)),
                    None,
                    enabled,
                );
                date.clone_from(&self.date.content().to_owned());
                offset.clone_from(&self.offset.content().to_owned());
                area.h += 38.;
            }
            _ => {}
        }
        changed.then(|| When {
            days: self.days.clone(),
            time: self.time.content().into(),
        })
    }
}

impl Controls {
    pub(super) fn clear_time(&mut self) {
        self.timing = None;
        self.invalid = false;
    }

    pub(super) fn when(
        &mut self,
        ui: &mut Ui,
        row: &mut Rect,
        form: &Form,
        w: Words,
        enabled: bool,
    ) -> Option<When> {
        let timing = self.timing.get_or_insert_with(|| Timing::new(form, w));
        let changed = timing.show(ui, row, w, enabled);
        if let Some(when) = &changed {
            self.invalid = when.cron().is_none() && when.at().is_none();
        }
        if self.invalid {
            let y = row.bottom() + 4.;
            row.h += ui.paragraph(
                row.x,
                y,
                row.w,
                w.t("plan.when.invalid"),
                ui.style(),
                ui.theme.red,
            ) + 6.;
        }
        changed
    }

    pub(super) fn pick(
        &mut self,
        ui: &mut Ui,
        row: &mut Rect,
        ask: Asked<'_>,
        w: Words,
        enabled: bool,
    ) -> Option<String> {
        let field = ask.field;
        let cards = ask.control == Control::Cards;
        let dark = ui.theme.page == look::window(true).page;
        let mut line = row.with_h(if cards { 68. } else { 32. });
        let width = (row.w / (row.w / 108.).floor().max(1.)).floor() - 6.;
        let mut change = None;
        let mut choice = |ui: &mut Ui, value: &str, label: &str, selected: bool| {
            let id = Id::of(("plan", &field.name, value));
            let mark = self
                .marks
                .get(&field.kind)
                .and_then(|marks| marks.get(value));
            let mut needed = if cards {
                width
            } else {
                ui.text(label, ui.style()).width.ceil() + if mark.is_some() { 47. } else { 26. }
            };
            needed = needed.min(row.w);
            if needed > line.w {
                line = row.with_h(line.h).translate(0., line.bottom() - row.y + 6.);
            }
            let mut chip = line.cut_left(needed);
            line.cut_left(6.);
            let t = ui.theme;
            let paper = if ui.hovered(id) || selected {
                t.sunken
            } else {
                t.surface
            };
            ui.p.bordered(
                chip,
                7.,
                paper,
                if selected { 1.5 } else { 1. },
                if selected { t.ink } else { t.line },
            );
            let clicked = enabled && sidebar::hit(ui, id, chip, if cards { value } else { label });
            let distro = cards.then(|| Distro::of(value));
            let label = distro.as_ref().map_or(label, |d| d.name.as_str());
            if let Some(distro) = &distro {
                ui.p.icon(
                    Icon::logo(distro.logo),
                    chip.cut_top(40.).center(24., 24.),
                    rgb(distro.color(dark)),
                );
            }
            if let Some((art, on)) = mark {
                chip.cut_left(8.);
                art.paint(ui, chip.cut_left(17.).center_v(17.), paper, *on);
                chip.cut_right(4.);
            }
            let style = ui.style().weight(if selected { 600 } else { 400 });
            let text = cut(ui, label, chip.w - 8., style);
            let width = ui.text(&text, style).width.ceil() + 1.;
            ui.label(chip.center(width, chip.h), &text, style, t.ink);
            clicked
        };
        if cards {
            for option in &field.choices {
                if choice(ui, &option.value, &option.name, field.value == option.value) {
                    change = Some(option.value.clone());
                }
            }
        } else {
            for value in ask.of {
                let label = match (field.name.as_str(), value.as_str()) {
                    ("--ram", _) => value
                        .parse()
                        .map(|n| w.memory(n))
                        .unwrap_or_else(|_| value.clone()),
                    ("--size" | "--disk", _) => w.amount("unit.gb", value),
                    ("--action", "start") => w.of(label::TURN_ON).into(),
                    ("--action", "stop") => w.of(label::TURN_OFF).into(),
                    _ => field
                        .choices
                        .iter()
                        .find(|c| c.value == *value)
                        .map_or(value, |c| &c.name)
                        .clone(),
                };
                if choice(ui, value, &label, field.value == *value) {
                    self.custom.remove(&field.name);
                    change = Some(value.clone());
                }
            }
            if ask.other() {
                let custom = self.custom.contains_key(&field.name)
                    || (!field.value.is_empty() && !ask.of.contains(&field.value));
                let clicked = choice(ui, "other", w.t("plan.other"), custom);
                if (clicked || custom) && change.is_none() {
                    let id = Id::of(("field", &field.name));
                    let entry = self.custom.entry(field.name.clone()).or_insert_with(|| {
                        let mut field_entry = inside::input(id, "");
                        field_entry.set_content(&field.value);
                        field_entry
                    });
                    if clicked {
                        ui.focus(Some(id));
                        entry.select_all();
                    }
                    if line.w < 82. {
                        line = row.with_h(32.).translate(0., line.bottom() - row.y + 6.);
                    }
                    if text_field(ui, entry, line.with_w(line.w.min(100.)), None, enabled) {
                        change = Some(entry.content().into());
                    }
                }
            }
        }
        row.h = line.bottom() - row.y;
        change
    }
}
