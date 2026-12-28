use super::*;
use crate::tui::screen::wrap;
use ai::prose::{Block, Prose, Span};
use ratatui::style::Modifier;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct History {
    anchor: Option<(usize, usize)>,
    offset: usize,
    width: usize,
    cache: HashMap<usize, Message>,
    pub codes: Vec<(usize, usize)>,
    expanded: std::collections::HashSet<usize>,
    actions: Vec<((usize, bool), Act)>,
    selected: Option<(usize, bool)>,
    #[cfg(test)]
    measured: usize,
}
#[derive(Default)]
struct Message {
    source: String,
    prose: Prose,
    blocks: Vec<usize>,
    lines: Vec<Line>,
    code: Vec<String>,
}
#[derive(Default)]
struct Line {
    parts: Vec<(String, Style)>,
    width: usize,
    copy: Option<usize>,
    action: Option<Act>,
    right: bool,
}

impl Line {
    fn action(text: String, style: Style, action: Act, room: usize) -> Self {
        Self {
            parts: vec![(middle(&text, room), style)],
            action: Some(action),
            ..Self::default()
        }
    }
    fn push(&mut self, text: &str, style: Style, width: usize) {
        if let Some((old, ink)) = self.parts.last_mut()
            && *ink == style
        {
            old.push_str(text);
        } else {
            self.parts.push((text.into(), style));
        }
        self.width += width;
    }
    fn draw(&self, s: &mut Screen<'_>, i: usize, y: usize, w: Words) {
        let mut x = if self.right {
            s.w.saturating_sub(self.width + 3).max(2)
        } else {
            2
        };
        if self.right {
            s.put(x - 1, y, " ", REVERSE);
        }
        for (part, ink) in &self.parts {
            x = s.put(x, y, part, *ink);
        }
        if self.right {
            s.put(x, y, " ", REVERSE);
        }
        if let Some(code) = self.copy {
            button(s, 2, y, w.t("word.open"), BOLD, Act::Read(i, code));
            let label = w.t("word.copy");
            button(
                s,
                s.w.saturating_sub(label.width() + 2),
                y,
                label,
                BOLD,
                Act::Code(i, code),
            );
        }
    }
}

// Keep spaces in command lines and file contents, including before a newline.
pub(super) fn exact(text: &str, room: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut width = 0;
    for part in text.graphemes(true) {
        let n = part.width();
        if part == "\n" || width + n > room {
            rows.push(String::new());
            width = 0;
            if part == "\n" {
                continue;
            }
        }
        if let Some(last) = rows.last_mut() {
            last.push_str(part);
        }
        width += n;
    }
    rows
}

impl Code {
    pub(super) fn draw(&mut self, s: &mut Screen<'_>, w: Words) {
        s.cursor = None;
        s.hits.clear();
        if let Some(p) = &mut s.pictures {
            p.clear();
        }
        let rows = exact(&self.text, s.w - 4);
        let room = s.h - 3;
        self.at = self.at.min(rows.len().saturating_sub(room));
        let blank = " ".repeat(s.w);
        for y in 0..s.h {
            s.put(0, y, &blank, NORMAL);
        }
        for (i, line) in rows.iter().skip(self.at).take(room).enumerate() {
            s.put(2, i + 1, line, NORMAL);
        }
        s.line(s.h - 2);
        let x = button(
            s,
            2,
            s.h - 1,
            &format!("c {}", w.t("word.copy")),
            BOLD,
            Act::CopyCode,
        );
        let x = button(
            s,
            x,
            s.h - 1,
            &format!("Esc {}", w.of(crate::words::label::CLOSE)),
            BOLD,
            Act::CloseCode,
        );
        s.fit(
            x,
            s.h - 1,
            s.w.saturating_sub(x + 1),
            &format!("↑↓ {}/{}", self.at + 1, rows.len()),
            DIM,
        );
    }
}

impl Message {
    fn line(&mut self, text: &str, room: usize, ink: Style) {
        for part in exact(text, room) {
            let mut line = Line::default();
            line.push(&part, ink, part.width());
            self.lines.push(line);
        }
    }

    fn spans(&mut self, parts: &[Span], room: usize, base: Style) {
        let mut text = String::new();
        let mut styles = Vec::new();
        for span in parts {
            let mut ink = base;
            if span.bold {
                ink = ink.patch(BOLD);
            }
            if span.italic {
                ink = ink.add_modifier(Modifier::ITALIC);
            }
            if span.code {
                ink = ink.add_modifier(Modifier::UNDERLINED);
            }
            if span.gone {
                ink = ink.add_modifier(Modifier::CROSSED_OUT);
            }
            text.push_str(&span.text);
            if let Some(url) = span.link.as_ref().filter(|url| **url != span.text) {
                text.push_str(&format!(" ({url})"));
            }
            styles.push((text.len(), ink));
        }
        // Wrap the complete sentence first. A style change can be in the middle of a word.
        let mut runs = styles.into_iter().peekable();
        for (start, part) in crate::tui::screen::wrapped(&text, room) {
            let mut line = Line::default();
            for (i, g) in part.grapheme_indices(true) {
                while runs.peek().is_some_and(|(end, _)| *end <= start + i) {
                    runs.next();
                }
                if g != "\u{200b}" {
                    line.push(g, runs.peek().map_or(base, |(_, style)| *style), g.width());
                }
            }
            self.lines.push(line);
        }
    }

    fn block(&mut self, block: &Block, room: usize, ink: Style, w: Words) {
        match block {
            Block::Title(_, v) => self.spans(v, room, BOLD),
            Block::Text(v) => self.spans(v, room, ink),
            Block::Quote(v) => {
                for b in v {
                    self.block(b, room, DIM, w)
                }
            }
            Block::List { first, items } => {
                for (idx, blocks) in items.iter().enumerate() {
                    let prefix = first.map_or_else(
                        || "• ".to_owned(),
                        |n| format!("{}. ", n.saturating_add(idx as u64)),
                    );
                    let start = self.lines.len();
                    for b in blocks {
                        self.block(b, room.saturating_sub(prefix.width()).max(1), ink, w);
                    }
                    if let Some(line) = self.lines.get_mut(start) {
                        line.parts.insert(0, (prefix, DIM));
                    }
                }
            }
            Block::Code { lang, text, .. } => {
                let mut label = Line {
                    copy: Some(self.code.len()),
                    ..Line::default()
                };
                label.push(
                    &format!(
                        "{}── {}",
                        " ".repeat(w.t("word.open").width() + 1),
                        middle(lang, room.saturating_sub(17))
                    ),
                    DIM,
                    0,
                );
                self.lines.push(label);
                self.code.push(text.clone());
                self.line(text, room, ink);
            }
            Block::Table { head, rows } => {
                for (i, row) in std::iter::once(head).chain(rows).enumerate() {
                    let mut parts = Vec::new();
                    for (col, cell) in row.iter().enumerate() {
                        if col > 0 {
                            parts.push(Span {
                                text: " │ ".into(),
                                ..Default::default()
                            });
                        }
                        parts.extend(cell.iter().cloned());
                    }
                    self.spans(&parts, room, if i == 0 { BOLD } else { ink });
                }
            }
            Block::Line => self.line(&"─".repeat(room), room, DIM),
        }
    }

    fn update(&mut self, said: &ai::Said, room: usize, person: bool, w: Words) {
        if self.source == said.text && !self.lines.is_empty() {
            return;
        }
        self.source.clone_from(&said.text);
        if person {
            self.lines.clear();
            for line in said.text.split('\n') {
                for part in wrap(&view::detail(line), room.saturating_sub(2)) {
                    let mut row = Line {
                        right: true,
                        ..Line::default()
                    };
                    row.push(&part, REVERSE, part.width());
                    self.lines.push(row);
                }
            }
        } else {
            let mut prose = std::mem::take(&mut self.prose);
            let first = prose.set(&said.text);
            self.blocks.truncate(first);
            self.lines
                .truncate(self.blocks.last().copied().unwrap_or_default());
            self.code
                .truncate(self.lines.iter().filter(|line| line.copy.is_some()).count());
            for block in prose.blocks().iter().skip(first) {
                self.block(block, room, NORMAL, w);
                self.blocks.push(self.lines.len());
            }
            self.prose = prose;
        }
        if said.cut > 0 {
            self.line(w.t("ai.cut"), room, DIM);
        }
        self.lines.push(Line::default());
    }
}

impl History {
    pub fn toggle(&mut self, i: usize) {
        if !self.expanded.remove(&i) {
            self.expanded.insert(i);
        }
    }
    pub fn unselect(&mut self) {
        self.selected = None;
    }
    pub fn selected(&self) -> Option<Act> {
        self.actions
            .iter()
            .find(|(key, _)| Some(*key) == self.selected)
            .map(|(_, act)| act.clone())
    }
    pub fn move_to_step(&mut self, up: bool) -> bool {
        if self.actions.is_empty() {
            return false;
        }
        let at = self
            .actions
            .iter()
            .position(|(key, _)| Some(*key) == self.selected);
        self.selected = match (at, up) {
            (None, true) => self.actions.first(),
            (None, false) => self.actions.last(),
            (Some(i), true) => self.actions.get((i + 1).min(self.actions.len() - 1)),
            (Some(i), false) => i.checked_sub(1).and_then(|i| self.actions.get(i)),
        }
        .map(|(key, _)| *key);
        true
    }
    pub fn scroll(&mut self, up: bool, n: usize) {
        self.unselect();
        self.offset = if up {
            self.offset.saturating_add(n)
        } else {
            self.offset.saturating_sub(n)
        };
        if self.offset == 0 {
            self.anchor = None;
        }
    }

    pub fn end(&mut self) {
        self.anchor = None;
        self.offset = 0;
    }

    pub fn code(&self, i: usize, code: usize) -> Option<&str> {
        self.cache.get(&i)?.code.get(code).map(String::as_str)
    }

    pub fn draw(&mut self, s: &mut Screen<'_>, top: usize, bottom: usize, shown: &Shown, w: Words) {
        if bottom <= top {
            return;
        }
        if self.width != s.w {
            self.width = s.w;
            self.cache.clear();
        }
        self.codes.clear();
        self.actions.clear();
        let groups = view::step_groups(&shown.items, &self.expanded);
        let mut skip = self.offset;
        let mut y = bottom;
        let len = shown.items.len();
        let end = self
            .anchor
            .filter(|_| self.offset != 0)
            .map_or(len, |(i, _)| i.min(len));
        if end < len || self.offset > 0 {
            y -= 1;
            button(s, 2, y, w.t("ai.new_content"), BOLD, Act::End);
        }
        let mut start = end;
        if self.offset == 0 {
            self.anchor = None;
        }
        let mut available = 0;
        #[cfg(test)]
        {
            self.measured = 0;
        }
        for (idx, item) in shown.items[..end].iter().enumerate().rev() {
            if y <= top {
                break;
            }
            #[cfg(test)]
            {
                self.measured += 1;
            }
            start = idx;
            let room = s.w - 5;
            let mut note = Message::default();
            let lines = match item {
                Item::Step(step) => {
                    let group = &groups[idx];
                    if group.earlier > 0 {
                        let arrow = if self.expanded.contains(&idx) {
                            "▾"
                        } else {
                            "▸"
                        };
                        note.lines.push(Line::action(
                            format!("{arrow} {}", view::earlier(group.earlier, w)),
                            DIM,
                            Act::Earlier(idx),
                            room,
                        ));
                    }
                    if !group.hidden {
                        let line = view::line(step, w);
                        let row = view::step_row(step, &line, w);
                        let mark = if step.state.active() {
                            "◉"
                        } else {
                            use view::Icon::*;
                            match line.icon {
                                Terminal => ">_",
                                File => "≡",
                                Container | Image | Volume => "□",
                                Network | Globe => "◎",
                                App | Screen => "▣",
                                Search => "⌕",
                                Pointer => "↖",
                                Question => "?",
                                Plan | Tool => "·",
                            }
                        };
                        let title = middle(
                            &format!("{} {}", row.title, row.detail),
                            room.saturating_sub(row.status.width() + 4),
                        );
                        let gap = room.saturating_sub(3 + title.width() + row.status.width());
                        let indent = " ".repeat(3_usize.saturating_sub(mark.width()));
                        let padding = if row.status.is_empty() {
                            String::new()
                        } else {
                            " ".repeat(gap)
                        };
                        note.lines.push(Line::action(
                            format!("{mark}{indent}{title}{padding}{}", row.status),
                            ink(s, line.tone),
                            Act::Step(step.id.clone()),
                            room,
                        ));
                    }
                    &note.lines
                }
                Item::Person(said) | Item::Agent(said) => {
                    let entry = self.cache.entry(idx).or_default();
                    entry.update(said, room, matches!(item, Item::Person(_)), w);
                    &entry.lines
                }
                Item::Note(ai::Note::Lost | ai::Note::Off | ai::Note::Exited(_))
                    if matches!(shown.phase, ai::Phase::Ended(_)) =>
                {
                    continue;
                }
                Item::Note(n) => {
                    note.line(&view::detail(&n.words(w)), room, DIM);
                    &note.lines
                }
                Item::Ask(a) if a.state != ai::AskState::Open => {
                    let card = view::card(a, "", w);
                    if let Some(answer) = card.answer {
                        note.line(answer, room, DIM);
                    }
                    &note.lines
                }
                Item::Plan(plan) => {
                    for part in plan {
                        note.line(&view::detail(&part.text), room, DIM);
                    }
                    &note.lines
                }
                _ => continue,
            };
            let mut count = lines.len();
            if idx + 1 == end
                && self.offset != 0
                && let Some((_, n)) = self.anchor
            {
                count = count.min(n);
            }
            if self.offset == 0 && self.anchor.is_none() {
                self.anchor = Some((idx + 1, count));
            }
            available += count;
            if skip >= count {
                skip -= count;
                continue;
            }
            for line in lines[..count - skip].iter().rev().take(y - top) {
                y -= 1;
                if let Some(action) = &line.action {
                    let key = (idx, matches!(action, Act::Earlier(_)));
                    let (name, style) = &line.parts[0];
                    button(
                        s,
                        2,
                        y,
                        name,
                        if self.selected == Some(key) {
                            REVERSE
                        } else {
                            *style
                        },
                        action.clone(),
                    );
                    self.actions.push((key, action.clone()));
                } else {
                    line.draw(s, idx, y, w);
                }
                if let Some(c) = line.copy {
                    self.codes.push((idx, c));
                }
            }
            skip = 0;
        }
        if start == 0 && y > top && self.offset > 0 {
            self.offset = available.saturating_sub(bottom - top - 1);
            if self.offset == 0 {
                self.anchor = None;
            }
            self.draw(s, top, bottom, shown, w);
            return;
        }
        if self.cache.len() > 100 {
            self.cache.retain(|i, _| *i >= start && *i < end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{buffer::Buffer, layout::Rect};

    #[test]
    fn a_long_conversation_only_measures_the_visible_tail() {
        let mut shown = Shown {
            items: (0..5000)
                .map(|i| {
                    Item::Agent(ai::Said {
                        id: i.to_string(),
                        text: if i == 4999 {
                            "x".repeat(200_000)
                        } else {
                            "hello".into()
                        },
                        cut: 0,
                    })
                })
                .collect(),
            ..Shown::default()
        };
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 24));
        let mut s = Screen {
            buf: &mut buf,
            left: 0,
            w: 40,
            h: 24,
            sample: None,
            colors: crate::tui::logos::Colors::Plain,
            pictures: None,
            cursor: None,
            hits: vec![],
        };
        let mut history = History::default();
        history.draw(&mut s, 1, 20, &shown, Words::EN);
        assert_eq!(history.measured, 1);
        history.scroll(true, 10);
        history.draw(&mut s, 1, 20, &shown, Words::EN);
        assert_eq!(history.measured, 1);
        history.end();
        shown.items.pop();
        history.draw(&mut s, 1, 20, &shown, Words::EN);
        assert!(history.measured <= 11);
    }

    #[test]
    fn words_keep_their_punctuation_even_when_styles_change() {
        let mut msg = Message::default();
        let parts = ["하나 컨테이", "너.", " 테스트,", " ok)"];
        msg.spans(
            &parts
                .into_iter()
                .enumerate()
                .map(|(i, s)| Span {
                    text: s.to_owned(),
                    bold: i == 1,
                    ..Span::default()
                })
                .collect::<Vec<_>>(),
            10,
            NORMAL,
        );
        let rows = msg
            .lines
            .iter()
            .map(|line| {
                line.parts
                    .iter()
                    .map(|(s, _)| s.as_str())
                    .collect::<String>()
                    .trim()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(rows, ["하나", "컨테이너.", "테스트,", "ok)"]);
        let mut msg = Message::default();
        msg.spans(
            &[Span {
                text: "abcd. abcdef, test)".into(),
                ..Span::default()
            }],
            4,
            NORMAL,
        );
        for line in msg.lines {
            let text = line
                .parts
                .iter()
                .map(|(s, _)| s.as_str())
                .collect::<String>();
            assert!(!text.trim_start().starts_with(['.', ',', ')']));
            assert!(text.width() <= 4);
        }
    }
}
