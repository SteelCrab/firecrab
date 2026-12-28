//! The chat and At a glance answer the same request, by its original id.

use super::*;
use crate::ai::{Ask, Choice, Query, view::Body};
use podbag_ui::widgets::logs::{LogView, log_view};

#[derive(Default)]
pub(in crate::app) struct Questions {
    answers: HashMap<Id, Reply>,
    expanded: HashMap<Id, LogView>,
}

#[derive(Default)]
struct Reply {
    picked: Vec<usize>,
    other: Option<TextInput>,
}

pub(in crate::app) struct Gate<'a> {
    pub id: Id,
    pub ask: &'a Ask,
    pub vm: &'a str,
    pub words: Words,
    pub live: bool,
}

pub(in crate::app) fn paragraph(
    ui: &mut Ui,
    r: &mut Rect,
    id: Id,
    text: &str,
    style: TextStyle,
    ink: Color,
) {
    if !text.is_empty() {
        r.y += selectable_text(ui, id, Point::new(r.x, r.y), r.w, text, style, ink) + 6.;
    }
}

impl Questions {
    pub(in crate::app) fn paint(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        gate: Gate<'_>,
    ) -> (f32, Option<Choice>) {
        let Gate {
            id,
            ask,
            vm,
            words: w,
            live,
        } = gate;
        let card = view::card(ask, vm, w);
        let t = ui.theme;
        let mut r = area.pad(12., 12.);
        let style = ui.style().line_height(19.);
        let small = style.with_size(12.);
        let mut answer = None;
        let mut told = Vec::new();
        let mut complete = true;
        paragraph(
            ui,
            &mut r,
            id.with("title"),
            &card.title,
            style.weight(600),
            t.ink,
        );
        if let Some(detail) = card.detail {
            self.command(ui, &mut r, id.with("detail"), &detail, w);
        }
        if let Some(risk) = card.risk {
            paragraph(ui, &mut r, id.with("risk"), risk, style, t.amber);
        }
        match card.body {
            Body::Command { line, folder } => {
                paragraph(ui, &mut r, id.with("path"), &folder, small.mono(), t.muted);
                self.command(ui, &mut r, id, &line, w);
            }
            Body::Address(url) => self.command(ui, &mut r, id, &url, w),
            Body::Grant(lines) => {
                for (i, line) in lines.iter().enumerate() {
                    paragraph(ui, &mut r, id.with(("grant", i)), line, style, t.ink);
                }
            }
            Body::Files(files) => {
                for (i, file) in files.iter().enumerate() {
                    let file_id = id.with(("file", i));
                    paragraph(ui, &mut r, file_id, &file.folder, small.mono(), t.muted);
                    paragraph(
                        ui,
                        &mut r,
                        file_id.with("file"),
                        &file.name,
                        small.mono(),
                        t.ink,
                    );
                    if !file.lines.is_empty() {
                        let diff = file
                            .lines
                            .iter()
                            .map(|l| l.text.as_str())
                            .collect::<Vec<_>>()
                            .join("\n");
                        self.command(ui, &mut r, file_id, &diff, w);
                    }
                    if file.cut {
                        paragraph(
                            ui,
                            &mut r,
                            file_id.with("cut"),
                            w.t("ai.cut"),
                            small,
                            t.muted,
                        );
                    }
                }
            }
            Body::Choices(queries) => {
                let ai::What::Question(original) = &ask.what else {
                    return (0., None);
                };
                for (q, source) in queries.iter().zip(original) {
                    let selected = self.query(
                        ui,
                        &mut r,
                        id,
                        (q, source),
                        w,
                        live && card.answer.is_none(),
                    );
                    complete &= !selected.is_empty();
                    told.push((q.id.clone(), selected));
                }
            }
            Body::None => (),
        }
        for key in card.why {
            paragraph(ui, &mut r, id.with(key), key, small, t.muted);
        }
        if let Some(always) = card.always {
            paragraph(ui, &mut r, id.with("always"), &always, small, t.muted);
        }
        if let Some(reply) = card.answer {
            paragraph(ui, &mut r, id.with("answer"), reply, small, t.muted);
        } else if live {
            r.y += 4.;
            let mut row = r.with_h(28.);
            if !told.is_empty()
                && !card
                    .buttons
                    .iter()
                    .any(|(choice, _)| matches!(choice, Choice::Told(_)))
            {
                let send = w.t("ai.send");
                let width = look::button_width(ui, send).min(r.w);
                if look::button(
                    ui,
                    id.with("reply"),
                    row.cut_left(width),
                    send,
                    Kind::Strong,
                    complete,
                ) {
                    answer = Some(Choice::Told(told.clone()));
                }
                row.cut_left(6.);
            }
            for (i, (choice, label)) in card.buttons.iter().enumerate() {
                let width = look::button_width(ui, label).min(r.w);
                if row.w < width {
                    r.y += 34.;
                    row = r.with_h(28.);
                }
                let button = row.cut_left(width);
                row.cut_left(6.);
                let enabled = !matches!(choice, Choice::Told(_)) || complete;
                let kind = if i == 0 && told.is_empty() {
                    Kind::Strong
                } else {
                    Kind::Soft
                };
                if look::button(
                    ui,
                    id.with(("choice", i, label)),
                    button,
                    label,
                    kind,
                    enabled,
                ) {
                    answer = Some(if matches!(choice, Choice::Told(_)) {
                        Choice::Told(told.clone())
                    } else {
                        choice.clone()
                    });
                }
            }
            if !card.buttons.is_empty() || !told.is_empty() {
                r.y += 30.;
            }
        }
        if answer.is_some() || !live || card.answer.is_some() {
            for (query, _) in &told {
                self.answers.remove(&id.with(query));
            }
            self.expanded.remove(&id);
        }
        let height = r.y - area.y + 10.;
        ui.p.bordered(
            area.with_h(height),
            10.,
            Color::TRANSPARENT,
            1.,
            if card.answer.is_none() {
                t.amber
            } else {
                t.line
            },
        );
        (height + 10., answer)
    }

    fn command(&mut self, ui: &mut Ui, r: &mut Rect, id: Id, line: &str, w: Words) {
        let style = ui.style().mono().with_size(12.).line_height(18.);
        let text = id.with("command");
        if line.len() <= 1024 && line.lines().count() <= 8 {
            paragraph(ui, r, text, line, style, ui.theme.ink);
            return;
        }
        if let Some(log) = self.expanded.get_mut(&id) {
            if right(
                ui,
                &mut r.with_h(28.),
                text.with("copy"),
                w.t("word.copy"),
                Kind::Quiet,
                true,
            ) {
                ui.p.clipboard().write(line.into());
            }
            r.y += 30.;
            log_view(ui, text, r.with_h(192.), log, "");
            r.y += 198.;
            return;
        }
        let preview = &line[..line.floor_char_boundary(80)];
        paragraph(ui, r, text, &format!("{preview}…"), style, ui.theme.ink);
        if look::button(
            ui,
            id.with("expand"),
            r.with_h(28.),
            w.t("word.more"),
            Kind::Soft,
            true,
        ) {
            let mut log = LogView::default();
            log.wrap = true;
            log.follow = false;
            log.lines = display_lines(line);
            self.expanded.insert(id, log);
            ui.repaint();
        }
        r.y += 34.;
    }

    fn query(
        &mut self,
        ui: &mut Ui,
        r: &mut Rect,
        id: Id,
        (q, source): (&Query, &Query),
        w: Words,
        live: bool,
    ) -> Vec<String> {
        let id = id.with(&q.id);
        let t = ui.theme;
        let style = ui.style().line_height(19.);
        paragraph(ui, r, id.with("head"), &q.head, style.weight(600), t.ink);
        paragraph(ui, r, id.with("text"), &q.text, style, t.ink);
        if !live {
            self.answers.remove(&id);
            return vec![];
        }
        let reply = self.answers.entry(id).or_default();
        for (i, (label, detail)) in q.options.iter().enumerate() {
            let chosen = reply.picked.contains(&i);
            let key = id.with(("option", i, label));
            let at = r.with_h(30.);
            let h = ui.p.layout_wrapped(label, style, at.w - 20.).height + 12.;
            let at = at.with_h(h);
            ui.p.bordered(
                at,
                6.,
                if chosen { t.accent_soft } else { t.surface },
                1.,
                if chosen { t.accent } else { t.line },
            );
            look::paragraph(ui, (r.x + 10., r.y + 6.), at.w - 20., label, style, t.ink);
            if sidebar::hit(ui, key, at, detail) {
                if !q.many {
                    reply.picked.clear();
                }
                if chosen {
                    reply.picked.retain(|n| *n != i);
                } else {
                    reply.picked.push(i);
                }
                if !q.many
                    && let Some(field) = &mut reply.other
                {
                    field.set_content("");
                }
                ui.repaint();
            }
            r.y += h + 4.;
            paragraph(
                ui,
                r,
                key.with("description"),
                detail,
                style.with_size(12.),
                t.muted,
            );
        }
        if q.free {
            let field = reply.other.get_or_insert_with(|| {
                TextInput::new(id.with("own"), w.t("ai.other_answer"), style, t.ink)
            });
            let changed = if q.secret {
                private_field(ui, field, r.with_h(32.))
            } else {
                text_field(ui, field, r.with_h(32.), None, true)
            };
            if changed && !q.many {
                reply.picked.clear();
            }
            r.y += 38.;
        }
        let mut values = source
            .options
            .iter()
            .enumerate()
            .filter(|(i, _)| reply.picked.contains(i))
            .map(|(_, o)| o.0.clone())
            .collect::<Vec<_>>();
        if let Some(text) = reply
            .other
            .as_ref()
            .map(TextInput::content)
            .filter(|s| !s.trim().is_empty())
        {
            values.push(text.into());
        }
        values
    }
}

// Keep the input itself out of the display list and the clipboard.
pub(in crate::app) fn private_field(ui: &mut Ui, field: &mut TextInput, at: Rect) -> bool {
    let id = field.id;
    let t = ui.theme;
    ui.focusable(id, FocusKind::Input, at, 7.);
    if ui.pressed(id).is_some() {
        ui.focus(Some(id));
    }
    let mut changed = false;
    let focused = ui.has_focus(id);
    if focused {
        for letter in ['c', 'x'] {
            ui.shortcut(letter, false);
        }
        let keys: Vec<_> = ui.keys().map(|(i, k)| (i, k.clone())).collect();
        for (i, key) in keys {
            if let Some(edit) = field.key(&key, ui.p.clipboard()) {
                changed |= edit;
                ui.consume_key(i);
            }
        }
        for event in ui.take_ime() {
            changed |= field.ime(&event);
        }
    }
    ui.p.bordered(
        at,
        7.,
        t.surface,
        1.,
        if focused { t.accent } else { t.line },
    );
    let mut dots = TextInput::new(id, "", field.style, t.ink);
    dots.set_content(&"•".repeat(field.content().chars().take(32).count()));
    dots.paint(ui.p, at.pad(10., 0.).center_v(field.style.line_height), at);
    changed
}

// Keep even the start of a command with more lines than a log normally retains.
pub(super) fn display_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for mut line in text.split('\n') {
        while line.len() > 1024 {
            let split = line.floor_char_boundary(1024);
            lines.push(line[..split].to_string());
            line = &line[split..];
        }
        lines.push(line.into());
    }
    lines
}
