use super::question::{Gate, paragraph};
use super::*;
use crate::ai::{
    Item, Note,
    prose::{Block, Prose, Span},
};
use podbag_ui::widgets::logs::{LogView, log_view};

pub(super) enum Action {
    Answer(String, ai::Choice),
    Step(String),
    Send(usize),
    Remove(usize),
    Retry,
    GiveBack,
    Help(view::Help),
}

#[derive(Default)]
pub(super) struct History {
    scroll: ScrollState,
    heights: Vec<f32>,
    offsets: Vec<f32>,
    width: f32,
    last: usize,
    unread: bool,
    prose: HashMap<usize, Reply>,
    logs: HashMap<Id, LogView>,
    footer: f32,
    /// Why the unsent messages wait while a person holds the screen.
    pub(super) queue: Option<ai::Hold>,
}

#[derive(Default)]
struct Reply {
    source: Prose,
    blocks: Vec<Vec<Part>>,
}

struct Part {
    text: String,
    level: f32,
    bold: bool,
    code: bool,
}

fn spans(spans: &[Span]) -> String {
    let mut s = String::new();
    for span in spans {
        s.push_str(&span.text);
        if let Some(link) = &span.link
            && span.text != *link
        {
            s.push_str(" (");
            s.push_str(link);
            s.push(')');
        }
    }
    s
}

fn parts(block: &Block, level: f32, out: &mut Vec<Part>) {
    let mut push = |text: String, bold: bool, code: bool| {
        out.push(Part {
            text,
            level,
            bold,
            code,
        });
    };
    match block {
        Block::Text(line) | Block::Title(_, line) => push(
            spans(line),
            matches!(block, Block::Title(..)) || line.iter().all(|s| s.bold),
            false,
        ),
        Block::Line => push("──────".into(), false, false),
        Block::Code { text, .. } => push(text.clone(), false, true),
        Block::Quote(lines) => {
            for l in lines {
                parts(l, level + 12., out);
            }
        }
        Block::List { first, items } => {
            for (i, lines) in items.iter().enumerate() {
                let from = out.len();
                for l in lines {
                    parts(l, level + 10., out);
                }
                if let Some(start) = out.get_mut(from).filter(|s| !s.code) {
                    let prefix = first.map_or_else(
                        || "•  ".into(),
                        |n| format!("{}.  ", n.saturating_add(i as u64)),
                    );
                    start.text.insert_str(0, &prefix);
                }
            }
        }
        Block::Table { head, rows } => {
            for (i, row) in std::iter::once(head).chain(rows.iter()).enumerate() {
                push(
                    row.iter()
                        .map(|v| spans(v))
                        .collect::<Vec<_>>()
                        .join("   │   "),
                    i == 0,
                    false,
                );
            }
        }
    }
}

impl Reply {
    fn set(&mut self, text: &str) {
        let first = self.source.set(text);
        self.blocks.truncate(first);
        for block in &self.source.blocks()[first..] {
            let mut lines = Vec::new();
            parts(block, 0., &mut lines);
            self.blocks.push(lines);
        }
    }
}

fn estimate(item: &Item) -> f32 {
    match item {
        Item::Step(s) if !s.state.active() => 0.,
        Item::Note(Note::Off | Note::Exited(_) | Note::Lost) => 0.,
        Item::Ask(_) => 150.,
        Item::Agent(s) | Item::Person(s) | Item::Thought(s) => {
            40. + (s.text.len() / 64) as f32 * 19.
        }
        _ => 32.,
    }
}

fn stamp(item: Option<&Item>) -> usize {
    match item {
        Some(Item::Agent(s) | Item::Person(s) | Item::Thought(s)) => s.text.len(),
        Some(Item::Ask(a)) => a.state as usize,
        _ => 0,
    }
}

impl History {
    fn update(&mut self, items: &[Item], width: f32) {
        if self.width != width || self.heights.len() > items.len() {
            self.width = width;
            self.heights.clear();
            self.offsets.clear();
        }
        let first = self.heights.len().saturating_sub(2);
        self.heights.truncate(first);
        self.offsets.truncate(first);
        let mut y = self.offsets.last().copied().unwrap_or_default()
            + self.heights.last().copied().unwrap_or_default();
        for item in &items[first..] {
            self.offsets.push(y);
            let height = estimate(item);
            self.heights.push(height);
            y += height;
        }
    }

    pub(super) fn paint(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        h: &Head,
        shown: &Shown,
        questions: &mut Questions,
        w: Words,
    ) -> Option<Action> {
        let mut result = None;
        let action = &mut result;
        let id = Id::of(("history", &h.chat));
        let items = &shown.items;
        let changed = items.len() != self.heights.len() || self.last != stamp(items.last());
        self.last = stamp(items.last());
        if changed || self.width != area.w {
            self.update(items, area.w);
        }
        let before = self.scroll.content_height();
        let mut scroll = std::mem::take(&mut self.scroll);
        let mut follow = false;
        scroll_view(ui, id, area, &mut scroll, |ui, r| {
            follow = area.y - r.y + area.h >= before - 1.;
            let mut at = r.pad(15., 10.);
            let start = at.y;
            let first = self
                .offsets
                .partition_point(|top| start + *top < area.y)
                .saturating_sub(1);
            let mut dirty = None;
            for (i, item) in items.iter().enumerate().skip(first) {
                at.y = start + self.offsets[i];
                if at.y > area.bottom() {
                    break;
                }
                if self.heights[i] == 0. {
                    continue;
                }
                let y = at.y;
                let key = id.with(i);
                let t = ui.theme;
                let style = ui.style().line_height(20.);
                match item {
                    Item::Person(s) => {
                        let text = visible_text(&s.text);
                        let width = (at.w - 18.).min(if text.len() < 256 {
                            ui.text(&text, style).width.ceil() + 26.
                        } else {
                            at.w
                        });
                        let bubble = at.with_w(width).translate(at.w - width, 0.);
                        let height = ui.p.layout_wrapped(&text, style, width - 24.).height;
                        ui.p.rounded(bubble.with_h(height + 16.), 11., t.sunken);
                        at.y += 8.;
                        selectable_text(
                            ui,
                            key,
                            Point::new(bubble.x + 12., at.y),
                            width - 24.,
                            &text,
                            style,
                            t.ink,
                        );
                        at.y += height + 20.;
                    }
                    Item::Agent(s) | Item::Thought(s) => {
                        let reply = self.prose.entry(i).or_default();
                        reply.set(&s.text);
                        let ink = if matches!(item, Item::Thought(_)) {
                            t.muted
                        } else {
                            t.ink
                        };
                        for (j, part) in reply.blocks.iter().flatten().enumerate() {
                            let mut line = at.inset(part.level, 0., 0., 0.);
                            let block = key.with(j);
                            if part.code || part.text.len() > 4096 {
                                let height = ((part.text.lines().count() as f32 * 19. + 24.)
                                    .clamp(80., 200.))
                                .min(area.h.max(80.));
                                if line.y + height + 28. >= area.y && line.y < area.bottom() {
                                    let mut top = line.with_h(28.);
                                    if right(
                                        ui,
                                        &mut top,
                                        block.with("copy"),
                                        w.t("word.copy"),
                                        Kind::Quiet,
                                        true,
                                    ) {
                                        ui.p.clipboard().write(part.text.clone());
                                    }
                                    let log = self.logs.entry(block).or_default();
                                    if changed || log.lines.is_empty() {
                                        log.follow = false;
                                        log.lines = super::question::display_lines(&part.text);
                                        log.wrap = part.text.len() < 4096;
                                    }
                                    log_view(
                                        ui,
                                        block,
                                        line.translate(0., 28.).with_h(height),
                                        log,
                                        "",
                                    );
                                }
                                line.y += height + 36.;
                            } else {
                                paragraph(
                                    ui,
                                    &mut line,
                                    block,
                                    &part.text,
                                    if part.bold { style.weight(600) } else { style },
                                    ink,
                                );
                            }
                            at.y = line.y;
                        }
                        at.y += 5.;
                    }
                    Item::Step(step) if step.state.active() => {
                        let row = view::line(step, w);
                        let line = at.with_h(28.);
                        ui.p.icon(Icon::Again.id(), line.with_w(14.).center_v(14.), t.muted);
                        ui.label(
                            line.inset(20., 0., 0., 0.),
                            &row.label,
                            style.with_size(12.),
                            t.muted,
                        );
                        if sidebar::hit(ui, key.with(&step.id), line, &row.label) {
                            *action = Some(Action::Step(step.id.clone()));
                        }
                        at.y += 34.;
                    }
                    Item::Ask(ask) => {
                        let gate = Gate {
                            id: Id::of(("ask", &h.chat, &ask.id, i)),
                            ask,
                            vm: &h.vm,
                            words: w,
                            live: shown.following.is_none(),
                        };
                        let (height, choice) = questions.paint(ui, at, gate);
                        at.y += height;
                        if let Some(choice) = choice {
                            *action = Some(Action::Answer(ask.id.clone(), choice));
                        }
                    }
                    Item::Note(n) => paragraph(ui, &mut at, key, &n.words(w), style, t.muted),
                    Item::Plan(plan) => {
                        for (j, line) in plan.iter().enumerate() {
                            paragraph(
                                ui,
                                &mut at,
                                key.with(j),
                                &view::detail(&line.text),
                                style,
                                t.ink2,
                            );
                        }
                    }
                    _ => (),
                }
                let height = at.y - y;
                if height != self.heights[i] {
                    self.heights[i] = height;
                    dirty.get_or_insert(i);
                }
                if i + 1 < items.len() {
                    self.offsets[i + 1] = at.y - start;
                }
            }
            if let Some(first) = dirty {
                for i in first + 1..items.len() {
                    self.offsets[i] = self.offsets[i - 1] + self.heights[i - 1];
                }
                ui.repaint();
            }
            at.y = start
                + self.offsets.last().copied().unwrap_or_default()
                + self.heights.last().copied().unwrap_or_default();
            if at.y <= area.bottom() {
                let top = at.y;
                footer(ui, &mut at, h, shown, self.queue, w, action);
                self.footer = at.y - top;
            } else {
                at.y += self.footer;
            }
            at.y - r.y + 8.
        });
        if follow && before != scroll.content_height() {
            scroll.to_bottom();
            ui.repaint();
        }
        if follow {
            self.unread = false;
        } else if changed {
            self.unread = true;
        }
        if self.unread
            && look::button(
                ui,
                id.with("latest"),
                area.center(146., 28.).translate(0., area.h / 2. - 20.),
                w.t("ai.new_content"),
                Kind::Strong,
                true,
            )
        {
            self.unread = false;
            scroll.to_bottom();
            ui.repaint();
        }
        self.scroll = scroll;
        result
    }
}

fn visible_text(text: &str) -> String {
    text.split('\n')
        .map(view::detail)
        .collect::<Vec<_>>()
        .join("\n")
}

fn footer(
    ui: &mut Ui,
    at: &mut Rect,
    h: &Head,
    shown: &Shown,
    queue: Option<ai::Hold>,
    w: Words,
    action: &mut Option<Action>,
) {
    let t = ui.theme;
    let id = Id::of(("history", &h.chat));
    let style = ui.style().line_height(19.);
    let live = shown.following.is_none();
    if shown.unsaved {
        paragraph(
            ui,
            at,
            id.with("unsaved"),
            w.t("ai.storage"),
            style,
            t.amber,
        );
    }
    if let Some(end) = view::end(shown, h, w) {
        paragraph(ui, at, id.with("end"), &end.text, style, t.ink);
        if let Some(detail) = end.detail {
            paragraph(ui, at, id.with("detail"), &detail, style, t.muted);
        }
        if let Some(help) = end.help
            && live
        {
            if look::button(
                ui,
                id.with("help"),
                at.with_h(30.),
                help.label(w),
                Kind::Soft,
                true,
            ) {
                *action = Some(Action::Help(help));
            }
            at.y += 38.;
        }
    }
    if !shown.waiting.is_empty() {
        paragraph(
            ui,
            at,
            id.with("waiting"),
            w.t(if shown.unsent {
                "ai.unsent"
            } else {
                "ai.waiting"
            }),
            style,
            t.muted,
        );
        for (i, text) in shown.waiting.iter().enumerate() {
            let key = id.with((i, text));
            paragraph(ui, at, key, &visible_text(text), style, t.ink);
            if live {
                let mut row = at.with_h(28.);
                if right(
                    ui,
                    &mut row,
                    key.with("remove"),
                    w.t("ai.remove_waiting"),
                    Kind::Quiet,
                    true,
                ) {
                    *action = Some(Action::Remove(i));
                }
                if shown.holder == ai::Holder::Agent
                    && !shown.unsent
                    && right(
                        ui,
                        &mut row,
                        key.with("now"),
                        w.t("ai.send_now"),
                        Kind::Soft,
                        true,
                    )
                {
                    *action = Some(Action::Send(i));
                }
                at.y += 34.;
            }
        }
        if shown.unsent && live && queue.is_some() {
            if super::compose::blocked(ui, at, id.with("queue"), queue, w) {
                *action = Some(Action::GiveBack);
            }
        } else if shown.unsent && live {
            if look::button(
                ui,
                id.with("retry"),
                at.with_h(30.),
                w.t("ai.send"),
                Kind::Soft,
                true,
            ) {
                *action = Some(Action::Retry);
            }
            at.y += 36.;
        }
    }
}

impl Desktop {
    pub(super) fn chat_action(&mut self, ui: &mut Ui, h: &Head, action: Action) {
        let id = &h.chat;
        match action {
            Action::Answer(ask, choice) => self.tell(|d| d.answer(id, &ask, choice)),
            Action::Send(index) => self.tell(|d| d.add(id, index)),
            Action::Remove(index) => self.tell(|d| d.remove_waiting(id, index)),
            Action::Retry => self.tell(|d| d.send_waiting(id)),
            Action::GiveBack => self.tell(|d| {
                let Some(first) = d.shown(id).and_then(|s| s.waiting.first().cloned()) else {
                    return vec![];
                };
                d.give_back(&ai::Draft::Queue(id.clone()), &first)
            }),
            Action::Step(step) => {
                self.show_work(&h.vm);
                self.chats
                    .rooms
                    .entry(h.vm.clone())
                    .or_default()
                    .activity
                    .selected = Some(step);
            }
            Action::Help(view::Help::Login | view::Help::Install) => self.nav.manage("ai.accounts"),
            Action::Help(view::Help::Folder) => self.open_chat(ui, &h.vm, None),
            Action::Help(_) => self.resume_chat(ui, h),
        }
        ui.repaint();
    }
}
