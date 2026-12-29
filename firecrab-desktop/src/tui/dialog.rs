use crate::tui::screen::Width;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use unicode_segmentation::UnicodeSegmentation;

use crate::host::{Keep, short_path};
use crate::words::{Words, label};

use super::form::{Edit, Field, Form, PathField};
use super::input::Hit;
use super::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, button_rows, prefix, tail, wrap};
use super::{Dialog, Tui};

#[path = "pictures/view.rs"]
mod view;

/// The title and keys stay in view when the body has to scroll.
pub(super) struct Panel {
    width: usize,
    pad: usize,
    rows: Vec<(Line<'static>, Option<Hit>)>,
    pub(super) focus: Option<usize>,
    pub(super) cursor: Option<usize>,
    pub(super) cursor_row: usize,
    logos: Vec<(usize, usize, crate::distro::Logo)>,
    icons: Vec<crate::identity::Art>,
    sizes: Vec<(usize, usize, usize)>,
    numbers: Vec<(usize, usize, usize)>,
}

impl Panel {
    pub(super) fn new(s: &Screen<'_>, width: usize) -> Self {
        Self {
            width: width.min(s.w),
            pad: if s.w < width { 2 } else { 4 },
            rows: Vec::new(),
            focus: None,
            cursor: None,
            cursor_row: 0,
            logos: Vec::new(),
            icons: Vec::new(),
            sizes: Vec::new(),
            numbers: Vec::new(),
        }
    }

    pub(super) fn room(&self) -> usize {
        self.width - self.pad * 2
    }

    pub(super) fn row(&mut self, line: impl Into<Line<'static>>, hit: Option<Hit>) {
        self.rows.push((line.into(), hit));
    }

    pub(super) fn icon(&mut self, art: crate::identity::Art) {
        self.icons.push(art);
    }

    pub(super) fn suggestion(
        &mut self,
        s: &Screen<'_>,
        w: Words,
        item: &crate::images::Suggestion,
        selected: bool,
        hit: Hit,
    ) {
        use crate::distro::{Distro, Logo};
        let style = if selected { REVERSE } else { NORMAL };
        let logo = Distro::of(item.logo).logo;
        let mut spans = Vec::new();
        if s.pictures.is_some() && logo != Logo::Linux {
            self.logos.push((self.rows.len(), 0, logo));
            spans.push(Span::raw("   "));
        } else {
            let letter = item.name.chars().next().unwrap_or('·').to_ascii_uppercase();
            spans.push(Span::styled(
                format!("{letter}  "),
                s.colors.image(item.logo).patch(BOLD),
            ));
        }
        let status = w.t(if item.about == "guest.needs_update" {
            "guest.needs_update"
        } else if item.installed {
            "cimages.have"
        } else {
            "sandbox.download"
        });
        let room = self.room().saturating_sub(status.width() + 4);
        let name = prefix(&item.name, room);
        let mut from = 0;
        for r in item.ranges.iter().take_while(|r| r.end <= name.len()) {
            spans.push(Span::styled(name[from..r.start].to_owned(), style));
            spans.push(Span::styled(name[r.clone()].to_owned(), style.patch(BOLD)));
            from = r.end;
        }
        spans.push(Span::styled(name[from..].to_owned(), style));
        spans.push(Span::styled(
            " ".repeat(room.saturating_sub(name.width()) + 1),
            style,
        ));
        spans.push(Span::styled(status, if selected { style } else { DIM }));
        self.row(Line::from(spans), Some(hit));
    }

    pub(super) fn inline(&self, s: &mut Screen<'_>, y: usize) {
        for (i, (line, hit)) in self.rows.iter().enumerate() {
            s.buf
                .set_line((s.left + 4) as u16, (y + i) as u16, line, (s.w - 6) as u16);
            if let Some(hit) = hit {
                s.hit(2, y + i, s.w, hit.clone());
            }
        }
        for &(i, x, logo) in &self.logos {
            s.picture(4 + x, y + i, super::pictures::Picture::Tab(logo, true));
        }
    }

    pub(super) fn space(&mut self) {
        self.row("", None);
    }

    pub(super) fn text(&mut self, text: &str, style: Style) {
        for line in wrap(text, self.room()) {
            self.row(Span::styled(line, style), None);
        }
    }

    fn field_note(&mut self, indent: usize, text: &str, ink: Style) {
        for line in wrap(text, self.room().saturating_sub(indent)) {
            self.row(
                Span::styled(format!("{}{line}", " ".repeat(indent)), ink),
                None,
            );
        }
    }

    pub(super) fn edit(&mut self, edit: &Edit, indent: usize) -> Vec<Span<'static>> {
        let line = NORMAL.add_modifier(Modifier::UNDERLINED);
        let (before, after) = edit.text.split_at(edit.cursor);
        let mut letters = after.graphemes(true);
        let cursor = letters.next().unwrap_or(" ");
        let room = self.room().saturating_sub(indent + cursor.width());
        let before = tail(before, room);
        self.cursor = Some(indent + before.width());
        let rest = prefix(letters.as_str(), room.saturating_sub(before.width()));
        vec![
            Span::styled(before, line),
            Span::styled(cursor.to_owned(), REVERSE),
            Span::styled(rest.to_owned(), line),
        ]
    }

    pub(super) fn draw(
        &self,
        s: &mut Screen<'_>,
        title: &str,
        keys: &[Button<'_>],
        scroll: usize,
        gap: usize,
        after: usize,
    ) -> usize {
        let left = (s.w - self.width) / 2;
        let right = left + self.width - 1;
        let x = left + self.pad;
        let key_lines = button_rows(keys, self.room()).count().max(1);
        let wanted = 3 + self.rows.len() + gap + key_lines + after;
        let header = usize::from(s.sample.is_some());
        let height = wanted.min(s.h - header);
        let top = ((s.h - height) / 2).max(header);
        let bottom = top + height - 1;
        let compact = height < wanted;
        let start = top + 1 + usize::from(!compact);
        let buttons = bottom - key_lines - if compact { 0 } else { after };
        let room = buttons - start - if compact { 0 } else { gap };
        let offset = self
            .focus
            .map_or(scroll, |i| (i + 1).saturating_sub(room))
            .min(self.rows.len().saturating_sub(room));
        let border = "─".repeat(self.width - 2);
        let blank = " ".repeat(self.width - 2);
        for y in top..=bottom {
            // Erase both halves if the left border would split a wide letter.
            if left > 0 && s.buf[(left as u16 - 1, y as u16)].symbol().width() > 1 {
                s.put(left - 1, y, " ", DIM);
            }
            if y == top {
                s.put(left, y, &format!("╭{border}╮"), DIM);
            } else if y == bottom {
                s.put(left, y, &format!("╰{border}╯"), DIM);
            } else {
                s.put(left, y, "│", DIM);
                s.put(left + 1, y, &blank, NORMAL);
                s.put(right, y, "│", DIM);
            }
        }
        s.fit(left + 2, top, self.width - 4, &format!(" {title} "), BOLD);
        for (i, (line, hit)) in self.rows.iter().skip(offset).take(room).enumerate() {
            let y = start + i;
            s.buf.set_line(x as u16, y as u16, line, (right - x) as u16);
            if let Some(hit) = hit {
                s.hit(x, y, right, hit.clone());
            }
        }
        for (i, art) in self.icons.iter().skip(offset).take(room).enumerate() {
            s.picture(
                x,
                start + i,
                super::pictures::Picture::Chosen(art.clone(), true, false),
            );
        }
        for &(row, col, logo) in &self.logos {
            if (offset..offset + room).contains(&row) {
                s.picture(
                    x + col,
                    start + row - offset,
                    super::pictures::Picture::Tab(logo, true),
                );
            }
        }
        for &(row, col, index) in &self.numbers {
            if (offset..offset + room).contains(&row) {
                s.number_targets(x + col, start + row - offset, index);
            }
        }
        for (i, &(row, left, end)) in self.sizes.iter().enumerate() {
            if (offset..offset + room).contains(&row) {
                s.hit(x + left, start + row - offset, x + end, Hit::Size(i));
            }
        }
        if let Some(column) = self.cursor
            && (offset..offset + room).contains(&self.cursor_row)
        {
            s.cursor = Some((
                (x + column) as u16,
                (start + self.cursor_row - offset) as u16,
            ));
        }
        if offset > 0 {
            s.put(right, start, "↑", BOLD);
        }
        if offset + room < self.rows.len() {
            s.put(right, buttons - 1, "↓", BOLD);
        }
        s.buttons(x, buttons, left + self.width - self.pad, keys);
        offset
    }
}

impl Tui {
    pub(super) fn dialog(&self, s: &mut Screen<'_>, dialog: &Dialog) -> usize {
        let w = self.words;
        let cancel = Button::new("Esc", w.of(label::CANCEL));
        let pick = Button::new("↑↓", w.t("word.choose"));
        match dialog {
            Dialog::Controls(id, selected) => self.controls_panel(s, id, *selected),
            Dialog::Rename(r) => {
                self.rename_row(s, r);
                0
            }
            Dialog::Guest(popup) => self.guest_dialog(s, popup),
            Dialog::Command(popup) => self.command_popup(s, popup),
            Dialog::Menu(at) => {
                let mut p = Panel::new(s, 52);
                for (i, (key, title)) in
                    super::sidebar::menu(self.words, self.hints.store().get().films)
                        .into_iter()
                        .enumerate()
                {
                    p.row(
                        Span::styled(
                            format!(" {key}   {title} "),
                            if *at == i { REVERSE } else { NORMAL },
                        ),
                        Some(Hit::Key(ratatui::crossterm::event::KeyCode::Char(
                            key.chars().next().unwrap_or_default(),
                        ))),
                    );
                }
                p.focus = Some(*at);
                p.draw(
                    s,
                    self.words.of(label::MENU),
                    &[Button::new("Esc", self.words.of(label::CLOSE))],
                    self.scroll,
                    1,
                    1,
                )
            }
            Dialog::Help if self.cmd.active => self.command_help(s),
            Dialog::Help => self.help(s),
            Dialog::Icon(target, at) => {
                let mut panel = Panel::new(s, 44);
                let (tiles, _) = target.tiles();
                let selected = self.hints.icons().get(target);
                let prefix = if s.pictures.is_some() { "   " } else { "" };
                for (i, art) in tiles.iter().enumerate() {
                    let name = if i == 0 {
                        w.t("icon.default").into()
                    } else {
                        art.name(w)
                    };
                    let mark = if art == &selected { "✓" } else { " " };
                    let ink = if i == *at { REVERSE } else { NORMAL };
                    panel.row(Span::styled(format!("{prefix}{mark} {name}"), ink), None);
                }
                panel.focus = Some(*at);
                panel.icons = tiles;
                let keys = [
                    Button::enter(w.t("word.choose")),
                    Button::new("Esc", w.of(label::CANCEL)),
                ];
                panel.draw(s, w.t("icon.change"), &keys, 0, 1, 1)
            }
            Dialog::Language(at) => self.languages(s, *at),
            Dialog::Pictures(at) => self.view(s, *at),
            Dialog::New(form) => self.form(s, form),
            Dialog::Path(path) => self.path(s, path),
            Dialog::Networks(panel) => self.draw_networks(s, panel),
            Dialog::Ports(panel) => self.draw_ports(s, panel),
            Dialog::StopJob(_) => {
                let Some((_, title, text)) = self.session.stop_prompt() else {
                    return 0;
                };
                let mut p = Panel::new(s, 60);
                p.text(&text, NORMAL);
                let keys = [Button::new("y", self.session.stop_label()).strong(), cancel];
                p.draw(s, &title, &keys, self.scroll, 1, 1)
            }
            Dialog::Stop(id) => {
                let Some((title, text)) = self.session.stop_question(id) else {
                    return 0;
                };
                let mut p = Panel::new(s, 60);
                p.text(&text, NORMAL);
                let keys = [Button::new("y", w.of(label::TURN_OFF)).strong(), cancel];
                p.draw(s, &title, &keys, self.scroll, 1, 1)
            }
            Dialog::Delete(r) => {
                let (title, text) = self.session.delete_question(&r.id, &r.name);
                let mut p = Panel::new(s, 60);
                for line in wrap(&text, p.width - p.pad - 2) {
                    p.row(line, None);
                }
                let keys = [
                    Button::new(
                        "y",
                        w.of(if r.stop {
                            label::STOP_DELETE
                        } else {
                            label::DELETE
                        }),
                    ),
                    cancel.strong(),
                ];
                p.draw(s, &title, &keys, self.scroll, 2, 1)
            }
            Dialog::Connect { vm, folder } => {
                let Some(vm) = self.session.vm(vm) else {
                    return 0;
                };
                let (title, warnings) = w.connect(&vm.name);
                let mut p = Panel::new(s, 64);
                p.text(&short_path(folder), BOLD);
                for warning in warnings {
                    p.space();
                    p.text(warning, NORMAL);
                }
                let keys = [Button::enter(w.of(label::CONNECT)), cancel];
                p.draw(s, &title, &keys, self.scroll, 2, 1)
            }
            Dialog::Conflict { vm, folder, keep } => {
                let row = self.session.snapshot().and_then(|snapshot| {
                    snapshot
                        .folders
                        .iter()
                        .find(|row| row.vm_id == *vm && row.folder == *folder)
                });
                let Some(row) = row else {
                    return 0;
                };
                let Some(file) = row.conflicts.first() else {
                    return 0;
                };
                let (title, text) = w.conflict(row.conflicts.len() as u64 + row.more_conflicts);
                let mut p = Panel::new(s, 64);
                p.text(&file.path, BOLD);
                p.text(&text, NORMAL);
                p.space();
                for side in [Keep::Computer, Keep::Sandbox] {
                    let (mark, ink) = if *keep == side {
                        ("› ", REVERSE)
                    } else {
                        ("  ", NORMAL)
                    };
                    p.row(
                        Span::styled(format!("{mark}{}", w.keep(side).0), ink),
                        Some(Hit::Keep(side)),
                    );
                }
                p.space();
                p.text(&w.keep(*keep).1.replace("(~", "\n(~"), DIM);
                let busy = self.session.is_busy(&format!("resolve {vm}"));
                let label = w.of(if busy { label::KEEPING } else { label::KEEP });
                p.draw(
                    s,
                    title,
                    &[Button::enter(label), pick, cancel],
                    self.scroll,
                    2,
                    0,
                )
            }
        }
    }

    fn languages(&self, s: &mut Screen<'_>, at: usize) -> usize {
        use crate::lang::Choice;
        let w = self.words;
        let mut p = Panel::new(s, 50);
        let current = self.hints.store().language();
        for (index, choice) in Choice::available().enumerate() {
            let name = match choice {
                Choice::System if w.system_now().width() + 2 > p.room() => {
                    w.t("language.system").into()
                }
                Choice::System => w.system_now(),
                Choice::Lang(lang) => lang.name().into(),
            };
            let mark = if choice == current { "✓" } else { " " };
            let ink = if index == at {
                p.focus = Some(p.rows.len());
                REVERSE
            } else {
                NORMAL
            };
            p.row(
                Span::styled(format!("{mark} {name}"), ink),
                Some(Hit::Language(index)),
            );
        }
        let keys = [
            Button::enter(w.t("word.choose")),
            Button::new("Esc", w.of(label::CANCEL)),
        ];
        p.draw(s, &w.language_title(), &keys, 0, 1, 1)
    }

    fn help(&self, s: &mut Screen<'_>) -> usize {
        let w = self.words;
        let mut p = Panel::new(s, 66);
        let folder = self.place().abilities.folder;
        for (key, text) in [
            ("Ctrl+Tab", w.t("keys.switch")),
            ("Tab", w.t("sidebar.focus")),
            ("Space  .", w.t("keys.controls")),
            ("b  <  >", w.t("sidebar.handle")),
            ("A", w.t("usage.all")),
            ("F9  ← →", w.t("usage.history")),
            ("1–4", w.t("sidebar.sections")),
            ("m", w.of(label::MENU)),
            ("↑ ↓", w.t("keys.folder")),
            ("Enter", w.of(label::TERMINAL)),
            ("s", w.t("keys.power")),
            ("n", w.of(label::NEW)),
            ("f", w.of(label::CONNECT_FOLDER)),
            ("r", w.t("keys.resolve")),
            (
                "d",
                w.t(if folder {
                    "keys.delete"
                } else {
                    "command.vm delete.name"
                }),
            ),
            ("c", w.t("ai.chat")),
            ("C", w.t("sandbox.copy_address")),
            (super::chat::WORK_KEY, w.t("ai.work")),
        ]
        .into_iter()
        .filter(|(key, _)| folder || !matches!(*key, "↑ ↓" | "f" | "r"))
        .chain(super::chat::Page::ALL.map(|page| (page.sign(), w.t(page.key()))))
        .chain([
            ("w", w.of(label::IN_BROWSER)),
            ("t  x", w.t("keys.tip")),
            ("T", w.t("keys.tip_start")),
            ("g", w.of(label::SHOW_GUIDE)),
            ("v", w.of(super::pictures::TITLE)),
            ("i", w.t("icon.change")),
            ("? i", w.t("language.title")),
            ("q  Ctrl+C", w.t("keys.quit")),
        ]) {
            let width = if s.w < 60 { 10 } else { 13 };
            for (i, line) in wrap(text, p.room() - width).into_iter().enumerate() {
                let name = if i == 0 { key } else { "" };
                p.row(
                    Line::from(vec![
                        Span::styled(format!("{name:width$}"), BOLD),
                        Span::raw(line),
                    ]),
                    (key == "v").then_some(Hit::Key(ratatui::crossterm::event::KeyCode::Char('v'))),
                );
            }
        }
        let keys = [
            Button::new("Esc", w.of(label::CLOSE)).strong(),
            Button::new(":", w.of(label::ALL_COMMANDS)),
        ];
        p.draw(s, w.t("word.help"), &keys, self.scroll, 1, 1)
    }

    fn path(&self, s: &mut Screen<'_>, path: &PathField) -> usize {
        let w = self.words;
        let mut p = Panel::new(s, 64);
        let spans = p.edit(&path.edit, 0);
        p.row(spans, None);
        if path.invalid {
            p.text(w.t("folder.not_a_folder"), s.colors.error());
        } else {
            p.space();
        }
        let count = if s.h < 14 { 3 } else { 5 };
        let start = (path.chosen + 1).saturating_sub(count);
        for (i, name) in path.paths.iter().enumerate().skip(start).take(count) {
            let ink = if i == path.chosen { REVERSE } else { DIM };
            p.row(Span::styled(tail(name, p.room()), ink), Some(Hit::Path(i)));
        }
        let more = path.paths.len().saturating_sub(start + count);
        if more > 0 {
            let text = w.count("folder.more", more as u64);
            p.text(&text, DIM);
        }
        let keys = [
            Button::enter(w.of(label::NEXT)),
            Button::new("Tab", w.t("word.complete")),
            Button::new("↑↓", w.t("word.choose")),
            Button::new("Esc", w.of(label::CANCEL)),
        ];
        p.draw(s, w.t("folder.path_title"), &keys, 0, 2, 0)
    }

    fn form(&self, s: &mut Screen<'_>, form: &Form) -> usize {
        let mut p = Panel::new(s, 80);
        let w = self.words;
        let rules = form.rules(&self.session);
        if let Some(search) = &form.search {
            let edit = p.edit(search, 0);
            p.row(edit, None);
            let found = form.find(w);
            if found.is_empty() {
                p.text(w.of(label::NOT_FOUND), DIM);
            }
            for (i, (index, item)) in found.iter().enumerate() {
                p.suggestion(s, w, item, i == form.selected, Hit::Linux(*index));
            }
            p.focus = Some(form.selected + 1);
            return p.draw(
                s,
                w.t("sandbox.find_more"),
                &[
                    Button::enter(w.t("word.choose")),
                    Button::new("Esc", w.of(label::BACK)),
                ],
                0,
                1,
                1,
            );
        }
        let indent = [
            label::NAME,
            label::LINUX,
            label::NETWORK,
            "field.cpu",
            label::MEMORY,
            label::DISK,
        ]
        .into_iter()
        .map(|key| w.of(key).width() + 2)
        .max()
        .unwrap_or_default()
        .max(10)
        .min(p.room() / 2);
        let mut spans = if form.field == Field::Name {
            p.edit(&form.name, indent)
        } else {
            vec![Span::raw(tail(
                &form.name.text,
                p.room().saturating_sub(indent),
            ))]
        };
        spans.insert(0, field_name(indent, w.of(label::NAME)));
        p.row(Line::from(spans), Some(Hit::Field(Field::Name)));
        if let Some(problem) = form.problem(&self.session) {
            p.field_note(indent, &problem, s.colors.error());
        } else {
            p.space();
        }
        if form.choices().is_none() {
            p.space();
            if let Some(Err(error)) = &form.choices {
                p.text(error, s.colors.error());
            } else {
                let linux = w.of(label::LOADING);
                p.row(
                    Line::from(vec![
                        field_name(indent, w.of(label::LINUX)),
                        Span::raw(linux),
                    ]),
                    None,
                );
            }
        }
        for field in form.fields().into_iter().skip(1) {
            if field == Field::Image
                && let Some(choices) = form.choices()
            {
                let rows = choices.linuxes();
                let shown = if s.h < 18 && form.field != field {
                    1
                } else {
                    7
                };
                let offset = if form.more {
                    0
                } else {
                    form.image.saturating_sub(shown - 1)
                };
                for (i, row) in rows.iter().enumerate().skip(offset).take(shown) {
                    let chosen = !form.more && i == form.image;
                    let on = chosen && form.field == field;
                    if on {
                        p.focus = Some(p.rows.len());
                    }
                    let style = if on {
                        REVERSE
                    } else if chosen {
                        BOLD
                    } else {
                        NORMAL
                    };
                    let mut spans = vec![Span::styled(if chosen { "› " } else { "  " }, style)];
                    if s.pictures.is_some() {
                        p.logos.push((
                            p.rows.len(),
                            2,
                            crate::distro::Distro::of(row.reference).logo,
                        ));
                        spans.push(Span::raw("   "));
                    }
                    let hint = if let Some(job) = self
                        .session
                        .imports
                        .get(row.reference)
                        .filter(|d| !d.failed())
                    {
                        line_for_image(job.meter(w))
                    } else if row.installed {
                        w.t("cimages.have").to_owned()
                    } else if let Some(size) = row.size {
                        w.fill(
                            "containers.download",
                            &[("size", &super::guest::size(w, size))],
                        )
                    } else {
                        w.t("sandbox.download").to_owned()
                    };
                    let tried = if row.needs_update {
                        w.t("guest.needs_update")
                    } else if row.tried == crate::create::Tried::Unknown {
                        w.t("sandbox.untested")
                    } else {
                        ""
                    };
                    let name = super::sidebar::middle(
                        &row.title(),
                        p.room().saturating_sub(hint.width() + 7),
                    );
                    spans.push(Span::styled(format!("{name}  "), style));
                    spans.push(Span::styled(format!("{hint}  {tried}"), DIM));
                    if on && row.installed && row.reference != name {
                        spans.push(Span::styled(row.reference.to_owned(), DIM));
                    }
                    p.row(Line::from(spans), Some(Hit::Linux(i)));
                }
                if form.more {
                    p.focus = Some(p.rows.len());
                }
                if shown > 1 {
                    p.row(
                        Span::styled(
                            format!("  {} ›", w.t("sandbox.find_more")),
                            if form.more { REVERSE } else { BOLD },
                        ),
                        Some(Hit::Linux(usize::MAX)),
                    );
                }
                if !form.more
                    && rows
                        .get(form.image)
                        .is_some_and(|r| r.tried == crate::create::Tried::Unknown)
                {
                    p.field_note(indent, w.t("sandbox.untested_help"), DIM);
                }
                if let Some(problem) = form.disk_problem(&self.session) {
                    p.field_note(indent, &problem, s.colors.error());
                }
                continue;
            }
            if field == Field::Size {
                let names = crate::sizes::NAMES.map(|key| w.t(key));
                let width = names.iter().map(|n| n.width() + 3).sum::<usize>();
                if indent + width <= p.room() + 1 {
                    if form.field == field {
                        p.focus = Some(p.rows.len());
                    }
                    let mut spans = vec![field_name(indent, w.t("sandbox.size"))];
                    let cell = ((p.room() - indent) / 4).min(14);
                    let mut summary = String::new();
                    let mut x = indent;
                    for (i, name) in names.into_iter().enumerate() {
                        let selected = form.numbers.selected(rules, w) == Some(i);
                        let ink = match (selected, form.field == field) {
                            (true, true) => REVERSE,
                            (true, false) => BOLD,
                            (false, true) => NORMAL,
                            (false, false) => DIM,
                        };
                        let end = x + name.width() + 2;
                        p.sizes.push((p.rows.len(), x, end));
                        spans.push(Span::styled(
                            format!("[{name}]"),
                            if crate::sizes::fits(i, &rules) {
                                ink
                            } else {
                                DIM
                            },
                        ));
                        let pad = cell.saturating_sub(name.width() + 2).max(1);
                        spans.push(Span::raw(" ".repeat(pad)));
                        x = end + pad;
                        let (cpu, ram) = crate::sizes::preset(i, false);
                        let detail = format!("{cpu} {} · {}", w.t("field.cpu"), w.gb(ram / 1024));
                        summary.push_str(&detail);
                        if i < 3 {
                            summary
                                .push_str(&" ".repeat(cell.saturating_sub(detail.width()).max(1)));
                        }
                    }
                    p.row(Line::from(spans), Some(Hit::Field(field)));
                    p.field_note(indent, &summary, DIM);
                    continue;
                }
            }
            if let Some(i) = [Field::Cpu, Field::Memory, Field::Disk]
                .iter()
                .position(|f| *f == field)
            {
                p.numbers.push((p.rows.len(), indent, i));
                let n = &form.numbers.0[i];
                let valid = n.value(rules[i], w).is_some();
                let ink = if !valid {
                    s.colors.error()
                } else if form.field == field {
                    REVERSE
                } else {
                    NORMAL
                };
                if field == form.field {
                    p.focus = Some(p.rows.len());
                }
                p.row(
                    Line::from(vec![
                        field_name(indent, w.t(crate::sizes::LABELS[i])),
                        Span::styled(n.line(rules[i], w), ink),
                    ]),
                    Some(Hit::Field(field)),
                );
                continue;
            }
            let (name, value) = field_value(w, form, field, rules);
            let mut style = NORMAL;
            if field == form.field {
                style = REVERSE;
                p.focus = Some(p.rows.len());
            }
            let text = format!("‹ {} ›", tail(&value, p.room().saturating_sub(indent + 4)));
            p.row(
                Line::from(vec![field_name(indent, name), Span::styled(text, style)]),
                Some(Hit::Field(field)),
            );
        }
        let keys = [
            Button::enter(if form.more {
                w.t("sandbox.find_more")
            } else {
                w.t("sandbox.create_start")
            }),
            Button::new("↑↓", w.t("word.move")),
            Button::new("←→", w.t("word.change")),
            Button::new("Esc", w.of(label::CANCEL)),
        ];
        p.draw(s, w.of(label::NEW), &keys, 0, 1, 0)
    }
}

fn line_for_image(line: crate::session::imports::Meter) -> String {
    let bar = line
        .fraction
        .map(|v| super::gauge(v, 8))
        .unwrap_or_default();
    format!("{} {bar} {}", line.text, line.percent)
        .trim()
        .to_owned()
}

fn field_name(indent: usize, name: &'static str) -> Span<'static> {
    let name = tail(name, indent.saturating_sub(1));
    Span::styled(
        format!("{name}{}", " ".repeat(indent.saturating_sub(name.width()))),
        DIM,
    )
}

fn field_value(
    w: Words,
    form: &Form,
    field: Field,
    rules: crate::sizes::Rules,
) -> (&'static str, String) {
    match field {
        Field::Image => (
            w.of(label::LINUX),
            form.source()
                .map(|source| source.label(w))
                .unwrap_or_else(|| w.t("sandbox.find_more").into()),
        ),
        Field::Network => (
            w.of(label::NETWORK),
            form.choices()
                .and_then(|c| c.networks.get(form.network))
                .map(|n| n.label(w))
                .unwrap_or_default(),
        ),
        Field::Size => (
            w.t("sandbox.size"),
            form.numbers
                .selected(rules, w)
                .map_or_else(String::new, |i| w.t(crate::sizes::NAMES[i]).into()),
        ),
        Field::Options => (
            w.t("sizes.options"),
            if form.expanded { "▴" } else { "▾" }.into(),
        ),
        Field::Cpu | Field::Memory | Field::Disk => unreachable!(),
        Field::Name => (w.of(label::NAME), form.name.text.clone()),
    }
}

#[test]
fn a_long_field_title_fits_even_in_a_narrow_panel() {
    assert!(field_name(10, "Nom du réseau").content.contains("réseau"));
    assert_eq!(field_name(10, "Nom du réseau").width(), 10);
}
