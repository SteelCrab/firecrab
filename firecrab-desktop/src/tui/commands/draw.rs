use crate::tui::screen::Width;
use ratatui::style::{Modifier, Style};
use unicode_segmentation::UnicodeSegmentation;

use crate::commands::{At, Field, Form, Run, Value};
use crate::tui::input::Hit;
use crate::tui::screen::{
    BOLD, Button, DIM, NORMAL, REVERSE, Screen, buttons_width, prefix, tail, wrap,
};
use crate::words::{Words, label};

use super::fields::{Fields, Row, editable};
use super::{Edit, Target, Tui, View};

impl Screen<'_> {
    pub(super) fn top(&self) -> usize {
        if self.w >= 64 && self.h >= 18 { 3 } else { 2 }
    }

    fn matches(
        &mut self,
        (mut x, y): (usize, usize),
        width: usize,
        text: &str,
        ranges: &[std::ops::Range<usize>],
        ink: Style,
    ) {
        let end = x + width;
        let mut start = 0;
        for range in ranges
            .iter()
            .chain(std::iter::once(&(text.len()..text.len())))
        {
            for (span, found) in [(start..range.start, false), (range.clone(), true)] {
                let Some(part) = text.get(span).filter(|s| !s.is_empty()) else {
                    continue;
                };
                if x >= end {
                    return;
                }
                let style = if found {
                    ink.add_modifier(Modifier::UNDERLINED | Modifier::BOLD)
                } else {
                    ink
                };
                let mut piece = crate::ai::view::detail(part);
                if !found
                    && start == 0
                    && !range.is_empty()
                    && text.width() > width
                    && let Some(hit) = text.get(range.clone())
                {
                    let room = width.saturating_sub(hit.width()) / 2;
                    piece = tail(&piece, room).to_owned();
                }
                x = self.fit(x, y, end - x, &piece, style);
            }
            start = range.end;
        }
    }

    pub(super) fn foot(&mut self, text: &str, ink: Style, mut keys: Vec<Button<'_>>) {
        self.line(self.h - 3);
        self.fit(2, self.h - 2, self.w - 4, text, ink);
        while buttons_width(&keys) + 3 > self.w && keys.len() > 2 {
            if let Some(index) = keys.iter().position(|key| key.key == "↑↓") {
                keys.remove(index);
            } else {
                keys.remove(keys.len() - 2);
            }
        }
        self.buttons(2, self.h - 1, self.w, &keys);
    }

    pub(super) fn heading(&mut self, left: usize, title: &str) -> usize {
        self.fit(left, self.top(), self.w - left - 2, title, BOLD) + 2
    }

    pub(super) fn highlight(&mut self, x: usize, y: usize) {
        self.put(x - 2, y, &" ".repeat(self.w - x + 2), REVERSE);
        self.put(x - 2, y, "›", REVERSE);
    }

    pub(super) fn command_row(&mut self, x: usize, y: usize, title: &str, selected: bool) {
        if selected {
            self.highlight(x, y);
        }
        let end = self.w - if x == 4 { 2 } else { 4 };
        self.fit(
            x,
            y,
            end - x - 1,
            title,
            if selected { REVERSE } else { NORMAL },
        );
    }

    fn input(&mut self, x: usize, y: usize, edit: &Edit, hint: &str, end: usize) {
        let (before, after) = edit.text.split_at(edit.cursor);
        let mut letters = after.graphemes(true);
        let cursor = letters.next().unwrap_or(" ");
        let width = end - x;
        let before = tail(before, width.saturating_sub(cursor.width()));
        let line = NORMAL.add_modifier(Modifier::UNDERLINED);
        let at = self.fit(x, y, width, &before, line);
        self.cursor = Some((at as u16, y as u16));
        if edit.text.is_empty() && !hint.is_empty() {
            self.fit(at, y, width, hint, DIM);
        } else {
            let next = self.fit(at, y, end - at, cursor, REVERSE);
            self.fit(next, y, end - next, letters.as_str(), line);
        }
    }

    fn value(&mut self, field: &Field, text: &str, w: Words, at: (usize, usize), selected: bool) {
        let (x, y) = at;
        let ink = if selected { REVERSE } else { NORMAL };
        let room = self.w - x - 2;
        if field.loading {
            self.fit(x, y, room, w.of(label::LOADING), DIM);
        } else if field.kind.flag() {
            let on = if text.is_empty() {
                w.t("no")
            } else {
                w.t("yes")
            };
            self.put(x, y, on, ink);
        } else if !field.choices.is_empty() {
            let hint = field.default.as_deref().unwrap_or("");
            let value = if text.is_empty() {
                hint.to_owned()
            } else {
                field.shown()
            };
            let label = format!("‹ {} ›", prefix(&value, room - 4));
            self.fit(
                x,
                y,
                room,
                &label,
                if text.is_empty() && !selected {
                    DIM
                } else {
                    ink
                },
            );
        } else if !editable(field) {
            self.fit(x, y, room, w.of(label::NO_CHOICES), DIM);
        } else if text.is_empty() {
            self.fit(x, y, room, field.default.as_deref().unwrap_or(""), DIM);
        } else {
            self.fit(x, y, room, &tail(text, room), ink);
        }
    }

    pub(super) fn line_toggle(&mut self, y: usize, w: Words, open: bool, selected: bool) -> usize {
        let label = w.t(if open {
            "command.hide_line"
        } else {
            "command.show_line"
        });
        self.fit(
            2,
            y,
            self.w - 4,
            &format!("F7 {label}"),
            if selected { REVERSE } else { DIM },
        );
        self.hit(
            2,
            y,
            self.w,
            Hit::Key(ratatui::crossterm::event::KeyCode::F(7)),
        );
        y + 1
    }

    fn line_preview(
        &mut self,
        lines: &[String],
        top: usize,
        limit: usize,
        selected: bool,
    ) -> usize {
        self.put(
            2,
            top,
            if selected { "›" } else { "$" },
            if selected { REVERSE } else { DIM },
        );
        let mut y = top;
        for line in lines.iter().take(limit) {
            self.fit(
                4,
                y,
                self.w - 6,
                line,
                if selected { REVERSE } else { NORMAL },
            );
            y += 1;
        }
        if lines.len() > limit {
            self.put(self.w - 2, y - 1, "…", DIM);
        }
        y
    }
}

impl Tui {
    pub(in crate::tui) fn command_page(&mut self, s: &mut Screen<'_>) {
        if self.resource_open() {
            self.session.watch_resources(self.now);
        }
        let w = self.words;
        if self.cmd.view == View::Find {
            let empty = self.cmd.search.text.is_empty();
            let y = s.top();
            let title = if empty {
                w.of(label::FIND_COMMAND)
            } else {
                w.t("word.find")
            };
            let x = s.put(2, y, title, DIM) + 2;
            s.input(x, y, &self.cmd.search, "", s.w - 2);
        }
        match self.cmd.view {
            View::Form | View::Output => {
                let edit = self.cmd.view == View::Form
                    && self
                        .session
                        .commands
                        .form
                        .as_ref()
                        .is_some_and(|f| f.command.path == "vm update");
                let top = s.top() + 2 + usize::from(s.h >= 18);
                let after = if edit && s.h >= 31 {
                    self.scene_card(s, "edit", s.top(), top, s.h.saturating_sub(top + 8))
                } else {
                    top
                };
                let Some(form) = self.session.commands.form.as_ref() else {
                    return;
                };
                let output = self.cmd.view == View::Output;
                let run = self.cmd.run(&self.session);
                let command = &form.command;
                if command.deletes()
                    && matches!(
                        self.dialog,
                        Some(crate::tui::Dialog::Command(super::Popup::Confirm(..)))
                    )
                {
                    return;
                }
                s.put(1, s.top(), "‹", BOLD);
                s.hit(
                    0,
                    s.top(),
                    4,
                    Hit::Key(ratatui::crossterm::event::KeyCode::Esc),
                );
                let show_line = self.hints.store().get().command_line;
                s.heading(4, command.name(w));
                let mut y = s.top() + 1;
                y = self.destination(s, 2, &command.path, &form.at(), y);
                if s.h >= 18 {
                    y += 1;
                }
                if output && let Some(run) = run {
                    y = s.line_toggle(y, w, show_line, false);
                    if show_line {
                        let lines = wrap(&run.line.shown(), s.w - 6);
                        let limit = (s.h - 4).saturating_sub(y) / 2;
                        y = s.line_preview(&lines, y, limit.max(1), false);
                    }
                    if s.h >= 18 {
                        y += 1;
                    }
                    self.cmd.output.issue = self.session.command_issue(run);
                    self.cmd.output.draw(s, y, run, w);
                } else {
                    if after > top {
                        y = y.max(after);
                    } else if let Some(player) = &mut self.cmd.film {
                        y = player.draw(s, y, w, self.now);
                        if let Some(folded) = player.choice.take() {
                            self.hints
                                .store_mut()
                                .change(|s| s.fold(command.path.clone(), folded));
                        }
                        if player.watched() && !player.seen {
                            player.seen = true;
                            self.hints.store_mut().change(|settings| {
                                settings.seen_films.insert(command.path.clone());
                            });
                        }
                        if player.focus && s.h < y + 5 {
                            return;
                        }
                    }
                    if crate::service::is_resource(&command.path) {
                        self.resource_rows(s, y);
                        return;
                    }
                    if let Some(key) = crate::plans::none(form) {
                        let message = w
                            .lang
                            .get(&key)
                            .or_else(|| Words::EN.lang.get(&key))
                            .unwrap_or_default();
                        for (i, line) in wrap(message, s.w - 4)
                            .iter()
                            .take(s.h.saturating_sub(y + 2))
                            .enumerate()
                        {
                            s.put(2, y + i, line, DIM);
                        }
                        s.buttons(2, s.h - 1, s.w, &[Button::new("Esc", w.of(label::BACK))]);
                        return;
                    }
                    self.cmd.fields.draw(s, form, y, run, w, show_line);
                    if self.film_focus() {
                        s.cursor = None;
                    }
                }
            }
            _ if self.session.commands.catalog().is_none() => {
                let error = self.cmd.list_issue(&self.session);
                let text = error.as_ref().map_or(w.of(label::LOADING), |i| &i.text);
                let ink = if error.is_some() {
                    s.colors.error()
                } else {
                    DIM
                };
                for (i, line) in wrap(text, s.w - 4).iter().take(s.h - 7).enumerate() {
                    s.put(2, 4 + i, line, ink);
                }
                let mut buttons = Vec::new();
                if let Some(issue) = &error {
                    buttons.push(Button::enter(w.of(label::TRY_AGAIN)));
                    if let Some(repair) = &issue.repair {
                        buttons.push(Button::new("u", repair.label(w)));
                    }
                    if issue.details.is_some() {
                        buttons.push(Button::new("d", w.t("word.details")));
                    }
                }
                buttons.push(Button::new("Esc", w.of(label::CLOSE)));
                s.foot(w.of(label::ALL_COMMANDS), NORMAL, buttons);
            }
            View::Find => self.draw_results(s),
            _ => self.draw_group(s),
        }
    }

    pub(super) fn destination(
        &self,
        s: &mut Screen<'_>,
        x: usize,
        path: &str,
        at: &At,
        y: usize,
    ) -> usize {
        if let Some(target) = self
            .session
            .commands
            .catalog()
            .and_then(|c| c.elsewhere(path, at))
        {
            let warning = self.words.elsewhere(&target.name, &target.detail);
            s.fit(
                x,
                y,
                s.w - x - 2,
                &format!("! {warning}"),
                s.colors.attention(),
            );
            return y + 1;
        }
        y
    }

    fn draw_results(&self, s: &mut Screen<'_>) {
        let w = self.words;
        let top = s.top() + 2;
        let results = self.cmd.found(&self.session);
        let room = s.h - top - 3;
        let heading = |i| {
            i == results.len()
                || i < results.len() && crate::commands::search::starts_group(&results, i)
        };
        let mut start = self.cmd.found;
        let mut used = 2;
        while start > 0 {
            let need = 1 + usize::from(heading(start));
            if used + need > room {
                break;
            }
            used += need;
            start -= 1;
        }
        let title = w.of(label::FOUND);
        if !self.cmd.search.text.is_empty()
            && self.cmd.search.text.width() + title.width() + 22 < s.w
        {
            s.put(s.w - 2 - title.width(), s.top(), title, DIM);
        }
        let mut next = top;
        for (i, command) in results.iter().enumerate().skip(start) {
            if i == start || heading(i) {
                if next + 1 >= top + room {
                    break;
                }
                s.fit(2, next, s.w - 4, &command.kind, DIM);
                next += 1;
            }
            if next >= top + room {
                break;
            }
            let y = next;
            next += 1;
            use crate::commands::search::Target as To;
            let mark = match command.target {
                To::Page("ai.all") => crate::tui::chat::LIST_ICON,
                To::Page(_) => "▤",
                To::Sandbox(_) => "□",
                To::Command(_) => "›",
            };
            s.command_row(
                4,
                y,
                &format!("{mark} {}", command.name),
                i == self.cmd.found,
            );
            s.hit(0, y, s.w, Hit::Command(Target::Result(i)));
        }
        let chats = self
            .session
            .ai
            .as_ref()
            .map(|d| d.find(&self.cmd.search.text, 40))
            .unwrap_or_default();
        for (j, hit) in chats.iter().enumerate() {
            let i = results.len() + j;
            if i < start {
                continue;
            }
            if j == 0 || i == start {
                if next + 1 >= top + room {
                    break;
                }
                s.fit(2, next, s.w - 4, w.t("ai.chat_search"), DIM);
                next += 1;
            }
            if next >= top + room {
                break;
            }
            let y = next;
            next += 1;
            let name = self
                .session
                .vm(&hit.head.vm)
                .map_or(hit.head.vm.as_str(), |v| v.name.as_str());
            let date = crate::commands::search::hit_time(hit, std::time::SystemTime::now(), w);
            let chosen = i == self.cmd.found;
            if chosen {
                s.highlight(4, y);
            }
            let style = if chosen { REVERSE } else { NORMAL };
            let right = s.w.saturating_sub(2 + date.width());
            let prefix = crate::ai::view::detail(name);
            let prefix = crate::cells::shorten(&prefix, (right.saturating_sub(6)) / 2);
            let x = s.put(4, y, &prefix, style) + 2;
            let title = crate::cells::shorten(&hit.head.title, right.saturating_sub(x + 1));
            let kept = if title == hit.head.title {
                title.len()
            } else {
                title.trim_end_matches('…').len()
            };
            let count = hit.title_ranges.partition_point(|r| r.end <= kept);
            s.matches(
                (x, y),
                right.saturating_sub(x + 1),
                &title,
                &hit.title_ranges[..count],
                style,
            );
            s.put(right, y, &date, if chosen { REVERSE } else { DIM });
            s.hit(0, y, s.w, Hit::Command(Target::Result(i)));
        }
        let about = results
            .get(self.cmd.found)
            .map_or(w.of(label::NOT_FOUND), |hit| hit.about.as_str());
        let keys = vec![
            Button::enter(w.t("word.open")),
            Button::new("↑↓", w.t("word.choose")),
            Button::new("Esc", w.of(label::BACK)),
        ];
        if let Some(hit) = self
            .cmd
            .found
            .checked_sub(results.len())
            .and_then(|i| chats.get(i))
        {
            s.foot("", NORMAL, keys);
            if !hit.piece.is_empty() {
                s.matches((2, s.h - 2), s.w - 4, &hit.piece, &hit.ranges, NORMAL);
            }
        } else {
            s.foot(about, NORMAL, keys);
        }
    }
}

fn draw_control(
    s: &mut Screen<'_>,
    form: &Form,
    ask: &crate::plans::Asked<'_>,
    (mut x, y): (usize, usize),
    row: usize,
    w: Words,
    on: bool,
) -> bool {
    use crate::plans::{Control, When};
    let field = ask.field;
    let mut items = Vec::new();
    let mut selected = None;
    match ask.control {
        Control::When if !on => {
            let Some(when) = When::read(form) else {
                return false;
            };
            s.fit(
                x,
                y,
                s.w - x - 2,
                &format!("{}  {}", w.t(when.days.key()), when.time),
                NORMAL,
            );
            return true;
        }
        Control::Cards => {
            for choice in &field.choices {
                if field.value == choice.value {
                    selected = Some(items.len());
                }
                items.push(crate::distro::Distro::of(&choice.value).name);
            }
        }
        Control::Chips => {
            for choice in ask.of {
                if &field.value == choice {
                    selected = Some(items.len());
                }
                items.push(ask.chip(choice, w));
            }
            if selected.is_none() && ask.other() {
                return false;
            }
        }
        _ => return false,
    }
    if items.is_empty() {
        return false;
    }
    let mut start = 0;
    if let Some(n) = selected {
        let mut width = items[n].width() + 6;
        start = n;
        while start > 0 && width + items[start - 1].width() + 6 < s.w - x - 2 {
            width += items[start - 1].width() + 6;
            start -= 1;
        }
    }
    for (i, name) in items.iter().enumerate().skip(start) {
        if x + 6 >= s.w {
            break;
        }
        let style = if selected == Some(i) {
            REVERSE
        } else if on {
            BOLD
        } else {
            DIM
        };
        let left = x;
        if ask.control == Control::Cards {
            let logo = crate::distro::Distro::of(&field.choices[i].value).logo;
            if s.picture(x, y, crate::tui::pictures::Picture::Tab(logo, true)) {
                x += 3;
            }
        }
        let label = prefix(name, s.w.saturating_sub(x + 4));
        x = s.put(x, y, &format!("[{label}]"), style) + 1;
        s.hit(left, y, x - 1, Hit::Command(Target::Option(row, i)));
    }
    true
}

impl Fields {
    fn draw(
        &mut self,
        s: &mut Screen<'_>,
        form: &Form,
        mut top: usize,
        run: Option<&Run>,
        w: Words,
        show_line: bool,
    ) {
        let rows = self.rows(form);
        let count = form
            .fields()
            .len()
            .saturating_sub(crate::plans::asked(form).len());
        let more = format!(
            "{} {}",
            w.more_options(count),
            if self.expanded { "▾" } else { "▸" }
        );
        let line = form.line();
        let run = run.filter(|r| r.line == line);
        let preview = if show_line {
            wrap(&line.shown(), s.w - 6)
        } else {
            Vec::new()
        };
        let locked = run.is_some_and(Run::running);
        let summary = crate::plans::summed(form)
            .into_iter()
            .map(|(field, value)| format!("{} {value}", crate::plans::summary_label(field, w)))
            .collect::<Vec<_>>()
            .join(" · ");
        let mut help = form.command.about(w);
        let mut ink = NORMAL;
        if let Some(error) = &form.command.error {
            s.fit(2, top, s.w - 4, error, s.colors.error());
            top += 1;
            help = error;
            ink = s.colors.error();
        }
        let selected = rows.get(self.at);
        let room = (s.h - 4).saturating_sub(top).max(2);
        let limit = (room / 2).max(1).min(preview.len());
        let gap = if room >= rows.len() + limit + 2 { 2 } else { 0 };
        let count = room - gap - limit;
        let start = (self.at + 1)
            .saturating_sub(count)
            .min((rows.len() - 1).saturating_sub(count));
        let name_width = rows
            .iter()
            .filter_map(|row| match row {
                Row::Value(i, 0) => Some(form.fields()[*i].label(w).width()),
                _ => None,
            })
            .max()
            .unwrap_or_default();
        let x = (name_width + 6).max(22).min(s.w / 2 - 2);
        let mut y = top;
        for (at, &row) in rows.iter().enumerate().skip(start).take(count) {
            if row == Row::Line {
                break;
            }
            let on = at == self.at && !locked;
            s.hit(2, y, s.w, Hit::Command(Target::Field(at)));
            if on {
                s.put(2, y, "›", BOLD);
            }
            if let Row::Value(i, index) = row {
                let field = &form.fields()[i];
                let problem = field
                    .problem
                    .filter(|_| !field.loading)
                    .map(|text| w.of(text))
                    .or(field.error.as_deref());
                if on {
                    help = problem.unwrap_or_else(|| field.help(w));
                    if help.is_empty() {
                        help = field.label(w);
                    }
                    if problem.is_some() {
                        ink = s.colors.error();
                    }
                }
                let asked = crate::plans::asked(form)
                    .into_iter()
                    .find(|a| a.field.name == field.name);
                if let Some(rule) = field.size_rule(&form.command.path) {
                    let number = self.number(field, rule, w);
                    s.fit(
                        4,
                        y,
                        x - 5,
                        crate::plans::summary_label(field, w),
                        if on { BOLD } else { DIM },
                    );
                    s.number_targets(x, y, at);
                    number.show(s, (x, y), rule, w, on, None);
                } else if let Some(a) = &asked
                    && !field.loading
                    && problem.is_none()
                    && draw_control(s, form, a, (x, y), at, w, on)
                {
                    s.fit(4, y, x - 5, a.label(w), if on { BOLD } else { DIM });
                } else {
                    let unit = asked.and_then(|a| a.unit(w));
                    self.draw_field(s, (field, index), unit.as_deref(), (x, y), w, on);
                }
                if on && !self.images.is_empty() {
                    let room = s.h.saturating_sub(y + 4);
                    let start = (self.selected + 1).saturating_sub(room);
                    let mut panel = crate::tui::dialog::Panel::new(s, s.w);
                    for (i, item) in self.images.iter().enumerate().skip(start).take(room) {
                        panel.suggestion(
                            s,
                            w,
                            item,
                            self.selected == i,
                            Hit::Command(Target::Image(i)),
                        );
                    }
                    panel.inline(s, y + 1);
                    let mut proposed = form.clone();
                    if let Some(image) = self.images.get(self.selected) {
                        proposed.set(&field.name, &image.value);
                    }
                    s.foot(
                        &if show_line {
                            format!("$ {}", proposed.line().shown())
                        } else {
                            proposed.command.name(w).into()
                        },
                        NORMAL,
                        vec![
                            Button::enter(w.t("word.choose")),
                            Button::new("Esc", w.of(label::BACK)),
                        ],
                    );
                    return;
                }
            } else {
                s.fit(4, y, s.w - 6, &more, if on { REVERSE } else { DIM });
                if on {
                    help = if summary.is_empty() { &more } else { &summary };
                }
            }
            y += 1;
        }
        let at_line = selected == Some(&Row::Line);
        self.preview = self.preview.min(preview.len().saturating_sub(limit));
        let offset = self.preview;
        y = s.line_toggle(y + gap, w, show_line, at_line);
        if show_line {
            y = s.line_preview(&preview[offset..], y, limit, at_line);
        }
        if self.ready {
            for row in y - limit..y {
                s.hit(2, row, s.w, Hit::Command(Target::Run));
            }
        }
        if offset > 0 {
            s.put(1, y - limit, "↑", DIM);
        }
        if let Some(run) = run {
            s.excerpt(y, run, w);
        }
        let keys = self.buttons(w, form, selected, run);
        s.foot(help, ink, keys);
    }

    fn draw_field(
        &self,
        s: &mut Screen<'_>,
        (field, index): (&Field, usize),
        unit: Option<&str>,
        at: (usize, usize),
        w: Words,
        on: bool,
    ) {
        let (x, y) = at;
        let style = if !field.loading && (field.problem.is_some() || field.error.is_some()) {
            s.put(3, y, "!", s.colors.error());
            s.colors.error()
        } else if on {
            NORMAL
        } else {
            DIM
        };
        if index == 0 {
            let label = if unit.is_some() {
                crate::plans::summary_label(field, w)
            } else {
                field.label(w)
            };
            s.fit(4, y, x - 5, label, style);
        }
        let value = field.value.split('\n').nth(index).unwrap_or_default();
        let hint = field.default.as_deref().unwrap_or("");
        let mut end = s.w - 2;
        if let Some(unit) = unit.filter(|u| x + u.width() + 3 < end && !field.loading) {
            end = (x + value.width().max(hint.width()).max(6) + 1).min(end - unit.width() - 1);
            s.put(end + 1, y, unit, DIM);
        }
        if on && editable(field) && (field.choices.is_empty() || field.shown() == value) {
            s.input(x, y, &self.edit(value), hint, end);
        } else if unit.is_some() && !field.loading {
            s.fit(
                x,
                y,
                end - x,
                if value.is_empty() { hint } else { value },
                if value.is_empty() { DIM } else { NORMAL },
            );
        } else {
            s.value(field, value, w, at, on);
        }
    }

    fn buttons<'a>(
        &self,
        w: Words,
        form: &'a Form,
        selected: Option<&Row>,
        run: Option<&Run>,
    ) -> Vec<Button<'a>> {
        let field = self.field(form);
        let action = if run.is_some_and(Run::running) {
            Button::new("x", w.of(label::STOP)).strong()
        } else if selected == Some(&Row::More) {
            Button::enter(w.t("command.fold"))
        } else if field.is_some_and(|f| f.kind == Value::List) {
            Button::enter(w.t("command.add_line"))
        } else if field.is_some_and(|f| f.choices.len() > 8) {
            Button::enter(w.t("word.choose"))
        } else if self.ready {
            Button::enter(form.run_label(w, run.is_some()))
        } else {
            Button::new("", form.run_label(w, run.is_some()))
        };
        let change =
            if self.ready && field.is_some_and(|f| f.kind == Value::List || f.choices.len() > 8) {
                Button::new("Ctrl+Enter", form.run_label(w, run.is_some()))
            } else if field.is_some_and(|f| f.kind == Value::Folder) {
                Button::new("Tab", w.t("word.complete"))
            } else {
                Button::new("←→", w.t("word.change"))
            };
        vec![
            action,
            Button::new("↑↓", w.t("word.move")),
            change,
            Button::new("Esc", w.of(label::BACK)),
        ]
    }
}

impl Screen<'_> {
    fn excerpt(&mut self, mut y: usize, run: &Run, w: Words) {
        if y >= self.h - 3 {
            return;
        }
        let status = run
            .end
            .as_ref()
            .map_or_else(|| w.running(run.started.elapsed()), |e| w.ended(e));

        let ink = if run.end.as_ref().is_some_and(|end| !end.exit.success()) {
            self.colors.error()
        } else {
            DIM
        };
        self.fit(2, y, self.w - 4, &status, ink);
        self.hit(2, y, self.w, Hit::Command(Target::Output));
        y += 1;
        for line in run.output.text.lines().take((self.h - 3).saturating_sub(y)) {
            self.fit(2, y, self.w - 4, line, NORMAL);
            self.hit(2, y, self.w, Hit::Command(Target::Output));
            y += 1;
        }
    }
}
