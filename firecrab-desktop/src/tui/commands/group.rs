use crate::tui::screen::Width;

use crate::commands::{At, Group, Table};
use crate::tui::input::Hit;
use crate::tui::pictures::Picture;
use crate::tui::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen};
use crate::tui::sidebar::middle;
use crate::words::{Words, label};

use super::{Target, Tui, View, primary};

fn columns(table: &Table, width: usize) -> Vec<(usize, usize)> {
    let fields = table
        .columns
        .iter()
        .enumerate()
        .filter(|(_, c)| !c.key && c.name != "ALIAS");
    let mut count = fields.clone().filter(|(_, c)| !c.less).count();
    if width <= 42 {
        count = count.min(2);
    }
    let mut extra = (width / 15).saturating_sub(count);
    count += extra.min(fields.clone().filter(|(_, c)| c.less).count());
    let mut room = width;
    let mut columns = Vec::new();
    for (i, column) in fields {
        if (column.less && extra == 0) || count == 0 {
            continue;
        }
        extra -= usize::from(column.less);
        let ideal = if column.code || (columns.len() == 1 && count == 2) {
            22
        } else {
            16
        };
        let take = if count == 1 {
            room
        } else {
            ideal.min((room / count).max(room.saturating_sub((count - 1) * 16)))
        };
        columns.push((i, take));
        room -= take;
        count -= 1;
    }
    columns
}

impl Tui {
    pub(super) fn draw_group(&mut self, s: &mut Screen<'_>) {
        let w = self.words;
        let title = |group: &Group| {
            if group.key == "image" {
                w.t("sidebar.linux_images")
            } else {
                w.of(group.name)
            }
        };
        if self.on_updates() {
            self.draw_updates(s);
            return;
        }
        let list = self.cmd.view == View::List;
        let mut top = s.top().max(if self.cmd.view == View::Find { 3 } else { 2 });
        if list && let Some(group) = self.cmd.group(&self.session) {
            let key = group.key;
            if key == "update"
                && let Some(top) = self.cmd.notes.as_mut()
                && let Some(card) = self.session.panel(key)
            {
                super::panel::notes(s, top, &card);
                return;
            }
            let y = self.destination(s, 4, key, &At::default(), s.top() + 1);
            let card = self.session.panel(key);
            let y = card.map_or(y, |card| super::panel::draw(s, y, &card));
            top = self.scene_card(s, key, y, s.h.saturating_sub(y + 8));
        }
        let Some(catalog) = self.session.commands.catalog() else {
            return;
        };
        let wide = s.w >= 64;
        if !list {
            let room = s.h - 3 - top;
            let start = (self.cmd.group + 1).saturating_sub(room);
            let groups = catalog
                .groups
                .iter()
                .enumerate()
                .map(|(i, g)| (title(g), Hit::Command(Target::Group(i))));
            let extra = [
                (
                    w.t("sidebar.containers"),
                    Hit::Link(crate::tui::sidebar::Link::Containers),
                ),
                (
                    w.t("sidebar.apps"),
                    Hit::Link(crate::tui::sidebar::Link::Apps),
                ),
            ];
            let ai = crate::tui::chat::Page::ALL
                .map(|p| (w.t(p.key()), Hit::Link(crate::tui::sidebar::Link::Ai(p))));
            for (i, (name, hit)) in groups
                .chain(extra)
                .chain(ai)
                .enumerate()
                .skip(start)
                .take(room)
            {
                let y = top + i - start;
                if i == self.cmd.group {
                    s.put(2, y, &format!("› {name}"), REVERSE.patch(BOLD));
                } else {
                    s.put(4, y, name, DIM);
                }
                s.hit(2, y, s.w, hit);
            }
        }
        let Some(group) = self.cmd.group(&self.session) else {
            s.foot(
                w.t("sidebar.manage"),
                NORMAL,
                vec![
                    Button::enter(w.t("word.open")),
                    Button::new("Esc", w.of(label::CLOSE)),
                ],
            );
            return;
        };
        let mut help = w.of(group.about);
        let issue = self.cmd.list_issue(&self.session);
        if list {
            let x = 4;
            if !wide {
                s.put(2, s.top(), "‹", DIM);
                s.hit(
                    0,
                    s.top(),
                    4,
                    Hit::Key(ratatui::crossterm::event::KeyCode::Left),
                );
            }
            let end = s.heading(x, title(group), group.path());
            if let Some(cmd) = primary(group) {
                let name = cmd.name(w);
                if end + name.width() + 4 <= s.w {
                    let left = s.w - name.width() - 4;
                    s.put(left, s.top(), &format!(" {name} "), REVERSE);
                    s.hit(left, s.top(), s.w, Hit::Command(Target::Create));
                }
            }
            self.group_list(s, group, x, top + usize::from(s.h >= 16), list);
            if list {
                let at = self.cmd.row;
                if let Some(row) = at.checked_sub(
                    self.cmd.rows(&self.session) + usize::from(self.cmd.rows(&self.session) > 0),
                ) && let Some(cmd) = group.commands.get(row)
                {
                    help = cmd.about(w);
                } else if let Some(table) = self.cmd.table(&self.session) {
                    help = match table {
                        Err(_) => issue.as_ref().map_or(help, |i| &i.text),
                        Ok(table) => table.items.get(at).map_or(help, |item| {
                            let version = table.get(item, "VERSION");
                            if version.starts_with("sha256:") {
                                version
                            } else {
                                &item.choice.name
                            }
                        }),
                    };
                }
            }
        }
        let retry =
            list && self.cmd.row == 0 && matches!(self.cmd.table(&self.session), Some(Err(_)));
        let enter = if retry {
            w.of(label::TRY_AGAIN)
        } else if list {
            w.t("word.open")
        } else {
            w.t("command.enter_group")
        };
        let mut keys = vec![Button::enter(enter)];
        if retry && let Some(issue) = &issue {
            if let Some(repair) = &issue.repair {
                keys.push(Button::new("u", repair.label(w)));
            }
            if issue.details.is_some() {
                keys.push(Button::new("d", w.t("word.details")));
            }
        }
        if list
            && let Some(card) = &self.scene
            && card.can_pause()
        {
            let key = if card.player.held() {
                "scene.card.play"
            } else {
                "scene.card.pause"
            };
            keys.push(Button::new("Space", w.t(key)));
        }
        if wide {
            keys.push(Button::new("↑↓", w.t("word.choose")));
        }
        keys.push(Button::new("/", w.t("word.find")));
        keys.push(Button::new(
            "Esc",
            w.of(if list { label::BACK } else { label::CLOSE }),
        ));
        s.foot(help, NORMAL, keys);
    }

    fn group_list(&self, s: &mut Screen<'_>, group: &Group, x: usize, mut top: usize, list: bool) {
        let w = self.words;
        let rows = self.cmd.rows(&self.session);
        let selected = list.then_some(self.cmd.row);
        let end = s.h - 3;
        let mut table_rows = None;
        let mut cols = Vec::new();
        let linux = if group.key == "image" {
            (s.w / 3).clamp(15, 23)
        } else {
            0
        };
        let mut gap = 0;
        if group.list().is_some() {
            gap = usize::from(s.h >= 16);
            match self.cmd.table(&self.session) {
                Some(Ok(table)) => {
                    if !table.warning.is_empty() {
                        s.fit(x, top, s.w - x - 2, &table.warning, s.colors.attention());
                        top += 1;
                    }
                    if rows == 0 {
                        s.fit(x, top, s.w - x - 2, group.empty(w), DIM);
                    } else {
                        let width = s.w.saturating_sub(x + 4 + linux);
                        if linux > 0
                            && let Some(name) = table.columns.first()
                        {
                            s.fit(x, top, linux - 1, name.title(w), DIM);
                        }
                        cols = columns(table, width);
                        headings(s, x + linux, top, table, &cols, w);
                        table_rows = Some(table);
                    }
                    top += 1;
                }
                Some(Err(_)) => {}
                None => {
                    s.put(x, top, w.of(label::LOADING), DIM);
                    top += 1;
                }
            }
        }
        let room = end.saturating_sub(top);
        let at = selected.unwrap_or_default();
        let height = |pos: usize| {
            let alias = table_rows
                .and_then(|t| t.items.get(pos))
                .and_then(|item| item.alias());
            1 + usize::from(alias.is_some())
        };
        let mut start = at + if at >= rows { gap } else { 0 };
        let mut left = room.saturating_sub(height(start));
        while start > 0 && left >= height(start - 1) {
            start -= 1;
            left -= height(start);
        }
        let vms = self
            .session
            .snapshot()
            .map_or(&[][..], |snapshot| &snapshot.vms);
        for pos in start.. {
            if top >= end {
                break;
            }
            let y = top;
            top += 1;
            if pos < rows {
                let on = selected == Some(pos) && self.dialog.is_none();
                if on {
                    s.highlight(x, y);
                }
                let style = if on { REVERSE } else { NORMAL };
                s.hit(x - 2, y, s.w, Hit::Command(Target::Row(pos)));
                if let Some(table) = table_rows {
                    let item = &table.items[pos];
                    let cells = table.row(item, w, vms);
                    if linux > 0
                        && let Some(distro) = item.distro()
                    {
                        if !s.picture(x, y, Picture::Tab(distro.logo, true)) {
                            let mark = distro
                                .name
                                .chars()
                                .next()
                                .unwrap_or('·')
                                .to_ascii_uppercase();
                            s.put(
                                x,
                                y,
                                &mark.to_string(),
                                s.colors.distro(distro.logo).patch(style),
                            );
                        }
                        s.put(x + 3, y, &middle(&distro.name, linux - 4), style);
                        if let Some(alias) = item.alias()
                            && top < end
                        {
                            if on {
                                s.highlight(x, top);
                            }
                            s.fit(
                                x + 3,
                                top,
                                s.w.saturating_sub(x + 6),
                                alias,
                                DIM.patch(style),
                            );
                            s.hit(x - 2, top, s.w, Hit::Command(Target::Row(pos)));
                            top += 1;
                        }
                    }
                    let mut left = x + linux;
                    for &(i, width) in &cols {
                        let ink = if on || left == x { style } else { DIM };
                        if let Some(cell) = cells.get(i) {
                            s.fit(left, y, width.saturating_sub(1), cell, ink);
                        }
                        left += width;
                    }
                    s.put(s.w - 3, y, "…", if on { REVERSE } else { DIM });
                    s.hit(s.w - 5, y, s.w, Hit::Command(Target::Menu(pos)));
                } else if let Some(Err(error)) = self.cmd.table(&self.session) {
                    let retry = w.of(label::TRY_AGAIN);
                    let right = s.w - retry.width() - 2;
                    s.fit(
                        x,
                        y,
                        right - x - 2,
                        &crate::cli::explain(error, w, None).text,
                        if on { style } else { s.colors.error() },
                    );
                    s.put(right, y, retry, BOLD.patch(style));
                    s.hit(x, y, s.w, Hit::Command(Target::Menu(pos)));
                }
            } else if pos >= rows + gap {
                let index = pos - gap;
                if rows > 0 && index == rows {
                    let title = w.count("manage.commands", group.commands.len() as u64);
                    let mark = if self.cmd.expanded { "▾" } else { "›" };
                    s.put(
                        x,
                        y,
                        &format!("{mark} {title}"),
                        if selected == Some(index) {
                            REVERSE
                        } else {
                            BOLD
                        },
                    );
                    s.hit(x - 2, y, s.w, Hit::Command(Target::Row(index)));
                    if !self.cmd.expanded {
                        break;
                    }
                    continue;
                }
                let Some(command) = group.commands.get(index - rows - usize::from(rows > 0)) else {
                    break;
                };
                let code = group
                    .path()
                    .and_then(|root| command.display_path().strip_prefix(root))
                    .map(str::trim)
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| command.display_path());
                s.command_row(x, y, command.name(w), code, selected == Some(index));
                s.hit(x - 2, y, s.w, Hit::Command(Target::Row(index)));
            }
        }
    }
}

fn headings(
    s: &mut Screen<'_>,
    mut x: usize,
    y: usize,
    table: &Table,
    columns: &[(usize, usize)],
    w: Words,
) {
    for &(i, width) in columns {
        s.fit(
            x,
            y,
            width.saturating_sub(1),
            table.columns[i].title(w),
            DIM,
        );
        x += width;
    }
}
