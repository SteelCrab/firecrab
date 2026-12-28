use super::question::{Gate, paragraph};
use super::*;
use crate::ai::{
    Item, Note,
    prose::{Block, Prose, Span},
};
use podbag_ui::widgets::logs::{LogView, log_view};

pub(super) enum Action {
    Answer(String, ai::Choice),
    Screen(Option<ai::screen::WindowTarget>),
    Send(usize),
    Remove(usize),
    Retry,
    Help(view::Help),
}

#[derive(Default)]
pub(super) struct History {
    scroll: ScrollState,
    heights: Vec<f32>,
    offsets: Vec<f32>,
    width: f32,
    revision: Option<u64>,
    groups: Vec<view::StepGroup>,
    expanded: std::collections::HashSet<usize>,
    selected: Option<usize>,
    detail: super::detail::Detail,
    keep: bool,
    unread: bool,
    prose: HashMap<usize, Reply>,
    logs: HashMap<Id, LogView>,
    footer: f32,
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
        Item::Step(_) => 28.,
        Item::Note(Note::Off | Note::Exited(_) | Note::Lost) => 0.,
        Item::Ask(_) => 150.,
        Item::Agent(s) | Item::Person(s) | Item::Thought(s) => {
            40. + (s.text.len() / 64) as f32 * 19.
        }
        _ => 32.,
    }
}

impl History {
    pub(super) fn container(&self, items: &[Item]) -> bool {
        self.selected.is_some_and(|i| {
            matches!(items.get(i), Some(Item::Step(step)) if matches!(step.what,
                ai::What::Container {kind: ai::ContainerKind::Container, ..}))
        })
    }

    pub(super) fn show(&mut self, index: usize) {
        self.selected = Some(index);
        self.detail = super::detail::Detail::default();
        self.revision = None;
    }

    fn update(&mut self, ui: &mut Ui, items: &[Item], width: f32, w: Words) {
        if width != self.width || self.heights.len() > items.len() {
            self.heights.clear();
            self.offsets.clear();
            self.width = width;
        }
        let first = self.heights.len().saturating_sub(2);
        self.heights.truncate(first);
        self.heights.extend(items[first..].iter().map(estimate));
        self.groups = view::step_groups(items, &self.expanded);
        self.offsets.clear();
        let mut y = 0.;
        for (i, item) in items.iter().enumerate() {
            self.offsets.push(y);
            if let Item::Step(step) = item {
                let group = self.groups[i];
                let mut height = if group.earlier > 0 { 28. } else { 0. };
                if !group.hidden {
                    height += 28.;
                    if self.selected == Some(i) {
                        height +=
                            super::detail::Detail::height(ui, width - 2. * EDGE, step, w) + 6.;
                    }
                }
                self.heights[i] = height;
            }
            y += self.heights[i];
        }
    }

    pub(super) fn paint(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        h: &Head,
        shown: &Shown,
        questions: &mut Questions,
        (w, dark, revision, containers): (Words, bool, u64, super::detail::Containers<'_>),
    ) -> Option<Action> {
        let mut result = None;
        let action = &mut result;
        let id = Id::of(("history", &h.chat));
        let items = &shown.items;
        let changed = self.revision != Some(revision) || items.len() != self.heights.len();
        self.revision = Some(revision);
        let mut keep = std::mem::take(&mut self.keep);
        let mut reveal = 0f32;
        let mut removed = 0.;
        if changed || self.width != area.w {
            self.update(ui, items, area.w, w);
        }
        let before = self.scroll.content_height();
        let mut scroll = std::mem::take(&mut self.scroll);
        let mut follow = false;
        scroll_view(ui, id, area, &mut scroll, |ui, r| {
            follow = area.y - r.y + area.h >= before - 1.;
            let mut at = r.pad(EDGE, 10.);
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
                    Item::Step(step) => {
                        let group = self.groups[i];
                        if group.earlier > 0 {
                            let expanded = self.expanded.contains(&i);
                            let mut line = at.with_h(28.);
                            let label = view::earlier(group.earlier, w);
                            let clicked = sidebar::press(ui, key.with("earlier"), line);
                            let arrow = if expanded { Icon::Down } else { Icon::Right };
                            ui.p.icon(
                                arrow.id(),
                                line.cut_left(21.).with_w(15.).center_v(15.),
                                t.muted,
                            );
                            ui.caption(line, &label, style.with_size(12.), t.muted);
                            if clicked {
                                if expanded {
                                    self.expanded.remove(&i);
                                } else {
                                    self.expanded.insert(i);
                                }
                                self.revision = None;
                                self.keep = true;
                                keep = true;
                                ui.repaint();
                            }
                            at.y += 28.;
                        }
                        if !group.hidden {
                            let selected = self.selected == Some(i);
                            let clicked = work::step_row(
                                ui,
                                at.with_h(28.),
                                &h.chat,
                                step,
                                w,
                                dark,
                                selected,
                            );
                            at.y += 28.;
                            if clicked && let ai::What::Screen(act) = &step.what {
                                *action = Some(Action::Screen(act.window()));
                            } else if clicked {
                                if selected {
                                    self.selected = None;
                                } else {
                                    // Compensate for closing a detail above the clicked row.
                                    if let Some(old) = self.selected.filter(|&old| old < i)
                                        && !self.groups[old].hidden
                                        && let Item::Step(previous) = &items[old]
                                    {
                                        removed =
                                            super::detail::Detail::height(ui, at.w, previous, w)
                                                + 6.;
                                    }
                                    self.show(i);
                                }
                                self.revision = None;
                                self.keep = true;
                                keep = true;
                                ui.repaint();
                            }
                            if self.selected == Some(i) {
                                let height = super::detail::Detail::height(ui, at.w, step, w);
                                self.detail.paint(
                                    ui,
                                    at.with_h(height),
                                    step,
                                    &containers,
                                    w,
                                    dark,
                                );
                                at.y += height + 6.;
                                if clicked {
                                    reveal =
                                        (at.y - area.bottom()).max(0.).min((y - area.y).max(0.));
                                }
                            }
                        }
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
                footer(ui, &mut at, h, shown, w, action);
                self.footer = at.y - top;
            } else {
                at.y += self.footer;
            }
            at.y - r.y + 8.
        });
        if reveal > 0. || removed > 0. {
            scroll.offset = (scroll.offset + reveal - removed).max(0.);
            ui.repaint();
        } else if follow && !keep && before != scroll.content_height() {
            scroll.to_bottom();
            ui.repaint();
        }
        if follow {
            self.unread = false;
        } else if changed && !keep {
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
                if shown.phase.running()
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
        if shown.unsent && live {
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
            Action::Screen(target) => {
                self.chats.screen.show_picture(&h.vm, target);
                self.show_work(&h.vm);
                if self.chats.covered {
                    self.toggle_chat(ui);
                }
            }
            Action::Help(view::Help::Login | view::Help::Install) => self.nav.manage("ai.accounts"),
            Action::Help(view::Help::Folder) => self.open_chat(ui, &h.vm, None),
            Action::Help(_) => self.resume_chat(ui, h),
        }
        ui.repaint();
    }
}
