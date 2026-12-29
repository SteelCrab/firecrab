use crate::tui::screen::Width;
use ratatui::Frame;
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;

use crate::distro::Distro;
use crate::host::{Action, Folder, Vm, VmState, short_path};
use crate::session::CREATE;
use crate::words::{Words, label};

use super::input::Hit;
use super::pictures::Picture;
use super::screen::{
    BOLD, Button, Columns, DIM, NORMAL, REVERSE, Screen, button_rows, buttons_width, prefix, tail,
    wrap,
};
use super::sidebar::Link;
use super::{Dialog, Message, Tui};

fn lit(vm: &Vm) -> bool {
    matches!(
        vm.state,
        VmState::Running
            | VmState::Pausing
            | VmState::Paused
            | VmState::Resuming
            | VmState::Stopping
    )
}

impl Tui {
    pub fn draw(&mut self, frame: &mut Frame<'_>) {
        self.pending_stop();
        self.draw_at(frame, std::time::Instant::now());
    }

    pub fn draw_at(&mut self, frame: &mut Frame<'_>, now: std::time::Instant) {
        let page = match self.nav.page() {
            crate::nav::Page::Sandbox if !self.work_open() => self
                .session
                .chosen()
                .map(|v| format!("{}-{:?}", v.id, self.section()))
                .unwrap_or_default(),
            crate::nav::Page::Manage(key) if key == "kernel" => "kernel".into(),
            crate::nav::Page::Containers(_) => "containers".into(),
            _ => String::new(),
        };
        self.session.kernels.visit(&page);
        let area = frame.area();
        let mut s = Screen {
            left: 0,
            sample: self.session.sample_label(),
            w: area.width.into(),
            h: area.height.into(),
            buf: frame.buffer_mut(),
            colors: self.colors,
            pictures: self.picture_area(area).then(Vec::new),
            cursor: None,
            hits: Vec::new(),
        };
        self.small = s.w < 40 || s.h < 12;
        self.now = now;
        self.chat_tick(now);
        self.chat.animate = None;
        if (self.small
            || !self.chat_open() && self.ai_page() != Some(super::chat::Page::All)
            || self.covered
            || self.dialog.is_some()
            || self.hints.guide().is_some())
            && let Some(g) = &mut self.chat.gate
        {
            g.visible = false;
        }
        if !self.small
            && !self.covered
            && self.hints.guide().is_none()
            && self.nav.page() == &crate::nav::Page::Sandbox
            && self.section() == crate::nav::Section::Overview
            && matches!(
                self.dialog,
                None | Some(Dialog::Ports(_) | Dialog::Networks(_))
            )
            && let Some(id) = self.session.chosen().map(|vm| vm.id.clone())
        {
            if self.dialog.is_none()
                && self.edit.is_none()
                && self.session.take_memory_rejection(&id)
            {
                self.begin_edit();
            }
            let news = self.session.watch_networks(&id, self.now);
            self.hear(news);
            let news = self.session.watch_ports(&id, self.now);
            self.hear(news);
        }
        self.read_guest(self.now);
        self.watch_usage(area.width as usize);
        if self.covered || self.small || self.dialog.is_some() || !self.in_form() {
            self.pause_film();
        }
        if self.ai_page().is_none()
            && !matches!(
                self.nav.page(),
                crate::nav::Page::Containers(_)
                    | crate::nav::Page::Apps(_)
                    | crate::nav::Page::Manage(_)
            )
        {
            self.scene = None;
        }
        if (self.small || self.covered || self.dialog.is_some())
            && let Some(card) = &mut self.scene
        {
            card.pause();
        }
        if self.small {
            if s.h > 1
                && let Some(label) = s.sample
            {
                s.put(0, 0, label, DIM);
            }
            let text = self.words.t("keys.larger");
            s.put(s.w.saturating_sub(text.width()) / 2, s.h / 2, text, NORMAL);
        } else if let Some(guide) = self.hints.guide() {
            self.guide(&mut s, guide);
        } else {
            let banner = s.h >= 16
                && !self.on_updates()
                && self.session.updates.card(crate::session::updates::now());
            if banner {
                s.h -= 1;
            }
            self.sidebar(&mut s);
            s.left = self.bar.width;
            s.w -= s.left;
            let chat_width = self.chat_width(area.width as usize, s.w);
            if chat_width > 0 {
                let remaining = s.w - chat_width;
                s.left += remaining;
                s.w = chat_width;
                self.draw_chat(&mut s, remaining > 0);
                s.w = remaining;
                s.left -= remaining;
            }
            if s.w > 0 {
                self.header(&mut s);
                if self.kernel_page() {
                    self.draw_kernels(&mut s);
                } else if self.nav.page() == &crate::nav::Page::Usage {
                    self.draw_usage(&mut s);
                } else if self.image_page() {
                    self.draw_images(&mut s);
                } else if self.ssh_page() {
                    self.draw_ssh(&mut s);
                } else if self.ai_page().is_some() {
                    self.draw_ai_page(&mut s);
                } else if self.work_open() {
                    self.section_tabs(&mut s);
                    self.draw_work(&mut s);
                } else if let Some(what) = self.guest_page() {
                    if self.nav.page() == &crate::nav::Page::Sandbox {
                        self.section_tabs(&mut s);
                    }
                    self.guest_screen(&mut s, what);
                } else if self.cmd.active {
                    self.command_page(&mut s);
                } else {
                    let tip = self
                        .hints
                        .tip(&self.place())
                        .filter(|_| {
                            self.dialog.is_none()
                                && self.message.is_none()
                                && self.session.snapshot().is_some()
                        })
                        .map(|tip| {
                            self.words.tip(
                                if tip == "tip.arrows" {
                                    "sidebar.tip"
                                } else {
                                    tip
                                },
                                true,
                            )
                        });
                    if let Some(vm) = self.session.chosen() {
                        self.section_tabs(&mut s);
                        if self.section() == crate::nav::Section::Overview
                            && self.nav.page() == &crate::nav::Page::Sandbox
                        {
                            self.sandbox(&mut s, vm, tip.as_deref());
                        }
                    } else {
                        self.notice(&mut s);
                        if let Some(tip) = tip.filter(|_| s.h >= 18) {
                            self.tip(&mut s, &tip);
                        }
                    }
                }
                self.chat_notice(&mut s);
            }
            self.sidebar_hint(&mut s);
            if self.bar.focus.is_some() {
                s.cursor = None;
            }
            if let Some((x, _)) = &mut s.cursor {
                *x += if chat_width > 0 {
                    (s.left + s.w) as u16
                } else {
                    s.left as u16
                };
            }
            s.left = 0;
            s.w = area.width.into();
            if banner {
                s.h += 1;
                let u = &self.session.updates;
                let label = if u.running() {
                    u.status_with_work(self.words, self.session.update_work().as_deref())
                } else {
                    u.latest.as_ref().unwrap_or(&u.current).clone()
                };
                let end = s.fit(2, s.h - 1, s.w - 3, &format!("{label} · u"), BOLD);
                s.hit(2, s.h - 1, end, Hit::Link(Link::Group("update")));
            }
            self.chat_menu(&mut s);
        }
        if !self.small
            && let Some(dialog) = &self.dialog
        {
            s.cursor = None;
            if !matches!(dialog, Dialog::Rename(_)) {
                s.hits.clear();
            }
            for cell in &mut s.buf.content {
                if *cell != ratatui::buffer::Cell::EMPTY {
                    cell.set_style(Style::reset().patch(DIM));
                }
            }
            if self.pictures.graphics()
                && !self.failed()
                && matches!(
                    dialog,
                    Dialog::Guest(_) | Dialog::New(_) | Dialog::Command(_) | Dialog::Icon(..)
                )
            {
                s.pictures = Some(Vec::new());
            }
            self.scroll = self.dialog(&mut s, dialog);
        }
        if let Some(message) = &self.message
            && !self.small
            && (self.failed()
                || (self.dialog.is_none()
                    && self
                        .hints
                        .guide()
                        .is_none_or(|guide| guide.page() == crate::guide::Page::Welcome)))
        {
            message.draw(&mut s, self.words);
        }
        self.pictures.paint(s.buf, s.pictures);
        self.hits = s.hits;
        if let Some(cursor) = s.cursor
            && !self.failed()
        {
            frame.set_cursor_position(cursor);
        }
    }

    fn making_line(&self, name: &str) -> String {
        let text = self.session.making_text(name);
        if let Some(fraction) = self.session.making_meter().and_then(|m| m.fraction) {
            return format!("{} {text}", super::gauge(fraction, 8));
        }
        text
    }

    fn header(&self, s: &mut Screen<'_>) {
        let w = self.words;
        s.line(1);
        let help = Button::new("?", w.t("word.help"));
        if self.bar.width > 5 {
            if let Some(name) = self.session.making() {
                let text = self.making_line(&tail(
                    name,
                    s.w.saturating_sub(56 + self.making_line("").width()),
                ));
                let x = s.w.saturating_sub(text.width() + 2);
                s.put(x, 0, &text, DIM);
            }
            return;
        }
        let Some(snapshot) = self.session.snapshot() else {
            s.put(1, 0, "Firecrab", BOLD);
            s.button(s.w - 1 - help.width(), 0, &help);
            return;
        };
        let vms = &snapshot.vms;
        let making = self.session.making().filter(|_| !vms.is_empty());
        let words = making.map_or(0, |_| self.making_line("").width());
        let available = !self.session.is_busy(CREATE);
        let new = Button::new("n", w.of(label::NEW));
        let tabs = vms
            .iter()
            .map(|vm| vm.name.width() + 3 + s.mark_width())
            .sum::<usize>()
            .max(11);
        let extra = making.map_or(0, |name| words + name.width() + 2);
        let sample = s.sample.unwrap_or("");
        let start = if sample.is_empty() {
            1
        } else {
            s.put(1, 0, sample, DIM) + 2
        };
        let tools = help.width() + if available { new.width() + 3 } else { 0 };
        let mut end = s.w - 1;
        if start + tabs + extra + tools <= end {
            end -= help.width();
            s.button(end, 0, &help);
            if available {
                end -= 3 + new.width();
                s.button(end, 0, &new);
            }
        } else {
            end = s.put_shortcut(end - 1, "?");
            if available {
                end = s.put_shortcut(end - 3, "n");
            }
        }
        let room = end.saturating_sub(2);
        let reserved = extra.min(room.saturating_sub(12));
        let x = if vms.is_empty() {
            s.put(start, 0, "Firecrab", BOLD) + 3
        } else if making.is_some() && words + 16 > end {
            start
        } else {
            let chosen = vms
                .iter()
                .position(|vm| {
                    self.session
                        .chosen()
                        .is_some_and(|chosen| chosen.id == vm.id)
                })
                .unwrap_or_default();
            s.tabs(
                vms,
                chosen,
                start,
                room - reserved,
                self.session.ai.as_ref(),
                self.hints.icons(),
            )
        };
        if let Some(name) = making {
            let x = x.min(end.saturating_sub(words));
            let name = tail(name, end.saturating_sub(x + 1 + words));
            s.put(x, 0, &self.making_line(&name), DIM);
        }
    }

    fn sandbox(&self, s: &mut Screen<'_>, vm: &Vm, tip: Option<&str>) {
        let mut facts = self.words.facts(vm);
        let networks = self.session.network_view(vm);
        let primary = networks
            .rows
            .iter()
            .find(|r| r.id == vm.micro_network_id)
            .or_else(|| networks.rows.first());
        if let Some(row) = primary {
            let more = networks.rows.len().saturating_sub(1);
            let suffix = if more > 0 {
                format!(" +{more}")
            } else {
                String::new()
            };
            facts[4] = (
                self.words.t("group.network.name"),
                format!("{}  {}{suffix}", row.name, row.address),
            );
        }
        let draft = self.session.draft(vm);
        for (i, field) in crate::session::edit::Field::ALL.into_iter().enumerate() {
            facts[i + 1].1 = field.text(draft.get(field), self.words);
        }
        let logo = Distro::of(&vm.template).logo;
        let on = lit(vm);
        // Leave room for four full sizes and the error next to the number.
        let wide = s.wide() && (self.edit.is_none() || s.w >= 84);
        let kernel = self.session.kernel_card(vm);
        let foot = kernel.as_ref().and_then(|card| card.foot.as_ref());
        let info = if wide {
            3 + usize::from(Picture::Logo(logo, on).cells().1)
        } else {
            2 + 1 + facts.len() + usize::from(kernel.is_some())
        };
        let mut actions = if self.dialog.is_none() {
            self.actions(vm)
        } else {
            Vec::new()
        };
        if self.dialog.is_none() && self.session.ssh.command(&vm.id).is_some() {
            actions.push(Button::new("z", self.words.t("ssh.copy_command")));
        }
        if self.dialog.is_none() && self.session.snapshot().is_some_and(|s| s.vms.len() >= 2) {
            actions.push(Button::new("Tab", self.words.t("tui.hint.sandboxes")));
        }
        let installing = self.session.inside.first_start_pending(&vm.id);
        let notices: Vec<_> = self
            .session
            .notices(vm)
            .into_iter()
            .enumerate()
            .map(|(i, text)| (i > 0 || !installing, text))
            .chain(
                networks
                    .warning
                    .filter(|_| self.dialog.is_none())
                    .map(|message| (true, message)),
            )
            .chain(self.session.edit_error(&vm.id).map(|e| (true, e.into())))
            .chain(self.session.editing_status(vm).map(|s| (false, s)))
            .chain(
                (self.session.pending_edit(&vm.id) && !self.session.is_busy(&vm.id))
                    .then(|| (true, self.words.t("edit.pending").into())),
            )
            .chain((vm.name.width() > 28).then(|| (false, vm.name.clone())))
            .flat_map(|(alert, text)| {
                wrap(&text, s.w - 6)
                    .into_iter()
                    .enumerate()
                    .map(move |(index, line)| (alert, index == 0, line))
            })
            .collect();
        let folders: Vec<_> = self.folders().collect();
        let folder_rows = if self.place().abilities.folder {
            1 + folders.len().max(1)
        } else {
            0
        };
        let gaps = 2 + usize::from(!wide) + usize::from(!notices.is_empty());
        // A dialog hides the actions but leaves their row in place.
        let action_rows = |actions: &[Button<'_>]| button_rows(actions, s.w - 3).count().max(1);
        let mut buttons = action_rows(&actions);
        if buttons > 2 && actions.last().is_some_and(|b| b.key == "Tab") {
            actions.retain(|b| b.key != "Esc");
            if !notices.is_empty() && info + buttons + folder_rows + 1 > s.h {
                actions.retain(|b| b.key != "Tab");
            }
            buttons = action_rows(&actions);
        }
        // Prefer the folder rows to the optional Tab reminder on short screens.
        if info + buttons + folder_rows + usize::from(!notices.is_empty()) > s.h {
            actions.retain(|button| button.key != "Tab");
            if let Some(i) = actions.iter().position(|button| button.key == "d") {
                let last = actions.len() - 1;
                actions.swap(i, last);
            }
            buttons = action_rows(&actions);
        }
        // Keep both connected folders and the first warning on short terminals.
        // The editor still shows each resource on its own line.
        let packed = !wide
            && self.edit.is_none()
            && info + buttons + usize::from(!notices.is_empty()) + folder_rows > s.h;
        let info = info - if packed { 2 } else { 0 };
        let needed = info + buttons + notices.len() + folder_rows;
        let tip = tip.filter(|_| foot.is_none() && needed + gaps + 3 <= s.h);
        if !actions.iter().any(|a| a.key == "Tab")
            && tip.is_some_and(|tip| tip.starts_with('C'))
            && buttons_width(&actions) + 4 > s.w
        {
            actions.retain(|a| a.key != "C");
            buttons = action_rows(&actions);
        }
        let bottom = if tip.is_some() || self.message.is_some() {
            s.h - 3
        } else {
            s.h
        };
        let room = bottom.saturating_sub(info + buttons + folder_rows);
        let lines = notices.len().min(room.max(1));
        let mut spare = room.saturating_sub(lines);
        let mut gap = || {
            let rows = spare.min(1);
            spare -= rows;
            rows
        };
        let top = if wide { 3 } else { 2 + gap() };
        let x = if wide { 27 } else { 2 };
        if wide && !s.picture(3, 3, Picture::sandbox(self.hints.icons(), vm, on, true)) {
            s.logo(logo, on);
        }
        if self.edit.is_some() {
            self.edit_rows(s, vm, x, top, info.max(top + 6));
            return;
        }
        let starting = self.starting_for_terminal(vm);
        let failed = vm.state == VmState::Error && !self.session.is_busy(&vm.id) && !starting;
        let mut state = if starting {
            self.words.vm_state(VmState::Starting)
        } else {
            self.session.state_text(vm)
        }
        .to_owned();
        if let Some(progress) = self.session.wait_text(vm) {
            state = progress;
        }
        if failed {
            state.insert_str(0, "! ");
        }
        let room = s.w.saturating_sub(x + state.width() + 8).max(3);
        let end = s.fit(x, top, room, &crate::cells::shorten(&vm.name, room), BOLD);
        let end = self.power_switch(s, vm, end + 2, top);
        s.put(
            end + 1,
            top,
            &state,
            if failed { s.colors.attention() } else { DIM },
        );
        let first = top + if wide { 2 } else { 1 };
        let style = if on { s.colors.distro(logo) } else { DIM };
        let indent = facts
            .iter()
            .map(|(key, _)| key.width() + 2)
            .max()
            .unwrap_or_default()
            .max(10)
            .min(s.w.saturating_sub(x) / 2)
            .max(1);
        let mut y = first;
        let usage = self.edit.is_none().then(|| self.session.vm_usage(vm));
        let compact = !wide
            && foot.is_some_and(|f| {
                let reserved = if f.blocking() { 4 } else { buttons + 3 };
                info + reserved > bottom
            });
        for (i, (key, value)) in facts.iter().enumerate() {
            if compact {
                if let Some(card) = &kernel {
                    self.kernel_line(s, x, y, indent, card);
                    y += 1;
                }
                break;
            }
            let resources = packed && (1..=3).contains(&i);
            let at = if resources {
                let cell = (s.w - x - 1) / 3;
                let left = x + cell * (i - 1);
                let width = cell.saturating_sub(value.width() + 2);
                let end = s.put(left, y, &tail(key, width), style);
                end + 1
            } else {
                s.put(x, y, &tail(key, indent - 1), style);
                x + indent
            };
            let changed = i == 4 && networks.rows.iter().any(|r| r.pending)
                || i > 0 && i <= 3 && {
                    let field = crate::session::edit::Field::ALL[i - 1];
                    field.get(vm) != draft.get(field)
                };
            s.put(
                at,
                y,
                value,
                if changed {
                    s.colors.attention()
                } else {
                    NORMAL
                },
            );
            if !resources
                && (1..=3).contains(&i)
                && let Some(readings) = &usage
            {
                self.usage_detail(s, at + 9, y, &readings[i - 1], i == 1);
            }
            if !resources || i == 3 {
                y += 1;
            }
            if i == 3
                && let Some(card) = &kernel
            {
                self.kernel_line(s, x, y, indent, card);
                y += 1;
            }
        }
        if matches!(
            self.dialog,
            Some(Dialog::Delete(_) | Dialog::Stop(_) | Dialog::StopJob(_))
        ) {
            return;
        }
        let mut y = if compact { y } else { info.max(y) + gap() };
        if let Some(foot) = foot {
            let end = if foot.blocking() {
                bottom
            } else {
                bottom.saturating_sub(buttons)
            };
            y = self.kernel_prompt(s, y, end, foot);
            if foot.blocking() {
                return;
            }
        }
        s.buttons(2, y, s.w - 1, &actions);
        y += buttons;
        if lines > 0 {
            y += gap();
            s.notices(y, &notices, lines);
            y += lines;
        }
        if buttons == 1 {
            y += gap();
        }
        if y + 1 < bottom {
            self.draw_folders(s, vm, &folders, y, bottom);
        }
        if let Some(tip) = tip {
            self.tip(s, tip);
        }
    }

    fn draw_folders(
        &self,
        s: &mut Screen<'_>,
        vm: &Vm,
        rows: &[&Folder],
        top: usize,
        bottom: usize,
    ) {
        let Some(snapshot) = self.session.snapshot() else {
            return;
        };
        if !snapshot.abilities.folder {
            return;
        }
        let w = self.words;
        s.put(2, top, w.of(label::FOLDERS), DIM);
        let mut y = top + 1;
        let chosen = self.folder.as_ref().filter(|_| self.dialog.is_none());
        let selected = rows.iter().position(|row| Some(&row.folder) == chosen);
        if let Some(error) = &snapshot.folder_error {
            let end = bottom.saturating_sub(usize::from(!rows.is_empty()));
            let issue = crate::cli::explain(error, w, None);
            y = s.folder_notice(y, end, &format!("! {}", issue.text), s.colors.attention());
        }
        let connecting = match self.session.doing(&format!("connect {}", vm.id)) {
            Some(Action::Connect { folder, .. }) if !rows.iter().any(|r| r.folder == *folder) => {
                Some(folder)
            }
            _ => None,
        };
        if rows.is_empty() && connecting.is_none() && snapshot.folder_error.is_none() {
            s.folder_notice(y, bottom, w.of(label::ABOUT_FOLDERS), DIM);
            return;
        }
        let mut detail = Vec::new();
        if let Some(i) = selected {
            let (state, warn) = w.folder(rows[i]);
            if warn && rows[i].conflicts.is_empty() && state.width() + 2 > s.w / 2 {
                detail = wrap(&state, s.w - 6);
                detail.truncate((bottom - y).saturating_sub(1));
            }
        }
        let room = (bottom - y).saturating_sub(detail.len());
        let width = rows
            .iter()
            .map(|row| {
                let (state, warn) = w.folder(row);
                state.width() + if warn { 2 } else { 0 }
            })
            .max()
            .unwrap_or(0)
            .min(s.w / 2);
        let status = Columns::new(s.w, 0).detail.min(s.w - width - 2);
        let start = selected.map_or(0, |i| (i + 1).saturating_sub(room));
        for (i, row) in rows.iter().enumerate().skip(start).take(room) {
            let active = Some(i) == selected;
            s.folder(y, row, w, active, active && !detail.is_empty(), status);
            s.hit(0, y, s.w, Hit::Folder(i));
            y += 1;
            if active {
                for text in &detail {
                    s.put(4, y, text, s.colors.attention());
                    y += 1;
                }
            }
        }
        if let Some(folder) = connecting
            && y < bottom
        {
            let text = w.of(label::COPYING);
            let x = status;
            s.put(4, y, &tail(&short_path(folder), x - 6), NORMAL);
            s.put(x, y, text, DIM);
        }
    }

    fn tip(&self, s: &mut Screen<'_>, tip: &str) {
        let w = self.words;
        let y = s.h - 3;
        s.line(y);
        let left = s.put(2, y + 1, w.of(label::TIP), BOLD) + 2;
        s.fit(left, y + 1, s.w - left - 1, tip, NORMAL);
        let show = w.t(if self.hints.tips_at_start() {
            "tip.keep_yes"
        } else {
            "tip.keep_no"
        });
        let mut buttons = vec![
            Button::new("t", w.of(label::TIP_AFTER)),
            Button::new("x", w.of(label::CLOSE)),
            Button::new("T", show),
        ];
        if left + buttons_width(&buttons) + 2 > s.w || s.w < 52 {
            buttons.pop();
        }
        s.buttons(left, y + 2, s.w, &buttons);
    }
}

impl Screen<'_> {
    fn put_shortcut(&mut self, x: usize, key: &str) -> usize {
        self.put(x, 0, key, BOLD);
        self.hit(
            x,
            0,
            x + 1,
            Hit::Key(KeyCode::Char(key.chars().next().unwrap_or_default())),
        );
        x
    }

    fn tabs(
        &mut self,
        vms: &[Vm],
        chosen: usize,
        left: usize,
        room: usize,
        desk: Option<&crate::ai::Desk>,
        icons: &crate::identity::Icons,
    ) -> usize {
        let mark_width = self.mark_width();
        let width = |vm: &Vm| vm.name.width() + 3 + mark_width;
        let mut start = chosen.min(vms.len() - 1);
        let mut used = width(&vms[start]);
        let compact = self.w < 52;
        while !compact && start > 0 && left + used + width(&vms[start - 1]) + 2 <= room {
            start -= 1;
            used += width(&vms[start]);
        }
        let mut x = left;
        if start > 0 {
            self.put(left, 0, "‹", BOLD);
            self.hit(
                left,
                0,
                left + 2,
                Hit::Link(Link::Sandbox(vms[start - 1].id.clone())),
            );
            x += 2;
        }
        for (i, vm) in vms.iter().enumerate().skip(start) {
            let end = x + width(vm) - 3;
            if i > chosen && end > room {
                self.put(room, 0, "›", BOLD);
                self.hit(room, 0, room + 1, Hit::Link(Link::Sandbox(vm.id.clone())));
                return room + 2;
            }
            let logo = Distro::of(&vm.template).logo;
            let (mark, style) = match vm.state {
                VmState::Error => ("! ", self.colors.attention().patch(BOLD)),
                _ if lit(vm) => ("● ", self.colors.distro(logo)),
                _ => ("○ ", DIM),
            };
            let active = i == chosen;
            let from = x - 1;
            let chats = desk.map_or(&[][..], |d| d.chats(&vm.id));
            if chats.iter().any(|h| h.asks > 0) {
                self.put(x, 0, "●", self.colors.attention());
            } else if chats.iter().any(|h| h.phase.running()) {
                self.put(x, 0, "◉", self.colors.agent());
            } else if vm.state == VmState::Error
                || !self.picture(x, 0, Picture::sandbox(icons, vm, lit(vm), false))
            {
                self.put(x, 0, mark, style);
            }
            x += mark_width;
            let max = room.saturating_sub(x);
            x = self.fit(
                x,
                0,
                max,
                &crate::cells::shorten(&vm.name, max),
                if active { BOLD } else { DIM },
            );
            self.hit(from, 0, x + 1, Hit::Link(Link::Sandbox(vm.id.clone())));
            x += 3;
        }
        x
    }

    fn notices(&mut self, y: usize, lines: &[(bool, bool, String)], limit: usize) {
        let width = self.w - 6;
        for (i, (alert, first, line)) in lines.iter().take(limit).enumerate() {
            let ink = if *alert { self.colors.attention() } else { DIM };
            if *alert && *first {
                self.put(2, y + i, "! ", ink);
            }
            if i + 1 == limit && limit < lines.len() {
                self.put(4, y + i, &format!("{}…", prefix(line, width - 1)), ink);
            } else {
                self.put(4, y + i, line, ink);
            }
        }
    }

    fn folder_notice(&mut self, mut y: usize, bottom: usize, text: &str, style: Style) -> usize {
        for line in wrap(text, self.w - 6) {
            if y >= bottom {
                break;
            }
            self.put(4, y, &line, style);
            y += 1;
        }
        y
    }

    fn folder(
        &mut self,
        y: usize,
        row: &Folder,
        words: Words,
        active: bool,
        below: bool,
        status: usize,
    ) {
        let (mut state, warning) = words.folder(row);
        if below {
            state.clear();
        }
        if warning {
            state.insert_str(0, "! ");
        }
        if !active && state.width() > self.w / 2 {
            state.truncate(prefix(&state, self.w / 2 - 1).len());
            state.push('…');
        }
        let x = status.min(self.w - 2 - state.width().min(self.w - 8));
        let room = x.saturating_sub(6).max(1);
        let path = short_path(&row.folder);
        let path = if path.width() > room {
            let end = tail(&path, room);
            match end.find(std::path::is_separator) {
                Some(i) => format!("…{}", &end[i..]),
                None => end,
            }
        } else {
            path
        };
        let mut ink = if warning {
            self.colors.attention()
        } else {
            DIM
        };
        let mut normal = NORMAL;
        if active {
            self.put(0, y, &" ".repeat(self.w), REVERSE);
            self.put(2, y, "›", REVERSE);
            normal = REVERSE;
            ink = REVERSE;
        }
        self.put(4, y, &path, normal);
        self.fit(x, y, self.w - x - 2, &state, ink);
    }
}

impl Message {
    fn draw(&self, s: &mut Screen<'_>, words: Words) {
        let failed = self.until.is_none();
        let mut text = self.issue.text.clone();
        if self.expanded
            && let Some(details) = &self.issue.details
        {
            text = details.clone();
        }
        if let Some(title) = &self.issue.title {
            text = format!("{title}\n{text}");
        }
        if failed {
            text.insert_str(0, "! ");
        }
        let lines = wrap(&text, s.w - 4);
        let top = s.h.saturating_sub(2 + lines.len());
        s.line(top);
        for y in top + 1..s.h {
            s.put(0, y, &" ".repeat(s.w), NORMAL);
            if let Some(line) = lines.get(y - top - 1)
                && (!failed || y < s.h - 1)
            {
                let mut style = if failed { s.colors.error() } else { NORMAL };
                if y == top + 1 && self.issue.title.is_some() {
                    style = style.patch(BOLD);
                }
                s.put(2, y, line, style);
            }
        }
        let mut actions = Vec::new();
        if let Some(repair) = &self.issue.repair {
            actions.push(Button::new("u", repair.label(words)));
        }
        if self.issue.details.is_some() {
            actions.push(Button::new("d", words.t("word.details")));
        }
        if self.expanded {
            actions.push(Button::new("c", words.t(label::COPY)));
        }
        if !actions.is_empty() {
            s.buttons(4, s.h - 1, s.w, &actions);
        } else if failed {
            s.put(4, s.h - 1, words.t("keys.any"), DIM);
        }
    }
}
