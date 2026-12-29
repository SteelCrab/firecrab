//! The same actions for keys and clicks.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::layout::Position;

use crate::create::Size;
use crate::guide::Page;
use crate::host::{Action, Keep, Trouble, Vm, VmState};
use crate::session::key_of;
use crate::words::label;

use super::commands::Popup;
use super::form::{Field, PathField, next};
use super::pictures::MODES;
use super::screen::Button;
use super::sidebar::{Link, SECTIONS};
use super::{Dialog, Effect, Opening, Tui};
use crate::nav::{Page as Route, Section};

#[derive(Clone)]
pub(super) enum Hit {
    Link(Link),
    Usage(String),
    Power,
    Control(crate::session::controls::Control),
    Chat(super::chat::Act),
    Toggle,
    Guest(usize, KeyCode),
    GuestItem(usize),
    Scene(usize),
    Ssh(usize),
    Kernel(usize),
    Image(usize),
    Section(Section),
    Key(KeyCode),
    Command(super::commands::Target),
    Folder(usize),
    Path(usize),
    Field(Field),
    Linux(usize),
    Keep(Keep),
    Size(usize),
    Number(usize, Option<KeyCode>),
    Pictures(usize),
    Language(usize),
}

fn shortcut(c: char) -> KeyCode {
    use KeyCode::*;
    const KEYS: &str = "qwertyuiopasdfghjklzxcvbnm";
    let c = c.to_lowercase().next().unwrap_or(c);
    let mapped = [
        "ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅁㄴㅇㄹㅎㅗㅓㅏㅣㅋㅌㅊㅍㅠㅜㅡ",
        "йцукенгшщзфывапролдячсмить",
        "·ςερτυθιοπασδφγηξκλζχψωβνμ",
        "ضصثقفغعهخحشسيبلاتنمئءؤرﻻىة",
        "··קראטוןםפשדגכעיחלךזסבהנמצ",
        "ๆไำพะัีรนยฟหกดเ้่าสผปแอิืท",
    ]
    .iter()
    .find_map(|row| {
        row.chars().zip(KEYS.chars()).find_map(|(letter, key)| {
            // Confirmation requires a literal y, even on another layout.
            (c == letter && c != '·' && key != 'y').then_some(key)
        })
    })
    .unwrap_or(c);
    match mapped {
        'h' => Left,
        'j' => Down,
        'k' => Up,
        'l' => Right,
        'ㅆ' => Char('T'),
        c => Char(c),
    }
}

pub(crate) fn ctrl_c(code: KeyCode, modifiers: KeyModifiers) -> bool {
    modifiers.contains(KeyModifiers::CONTROL)
        && matches!(code,KeyCode::Char(c) if shortcut(c)==KeyCode::Char('c'))
}

impl Tui {
    /// None for an event that needs no redraw.
    pub fn event(&mut self, event: Event) -> Option<Effect> {
        self.event_at(event, Instant::now())
    }

    pub fn event_at(&mut self, event: Event, now: Instant) -> Option<Effect> {
        self.now = now;
        self.held_number = None;
        match event {
            Event::FocusGained | Event::FocusLost => {
                self.covered = matches!(event, Event::FocusLost);
                if self.covered
                    && let Some(g) = &mut self.chat.gate
                {
                    g.visible = false;
                }
                self.pause_film();
                if let Some(card) = &mut self.scene {
                    card.pause();
                }
                if !self.covered {
                    self.motion.refresh();
                }
                Some(Effect::Redraw)
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => {
                let last = self.last_key.replace(now);
                let quiet =
                    last.is_none_or(|last| now.duration_since(last) >= Duration::from_millis(300));
                self.key(key, quiet)
            }
            Event::Paste(mut text) => {
                if self.ssh_typing() {
                    use zeroize::Zeroize;
                    let effect = self.ssh_paste(&text);
                    text.zeroize();
                    return effect;
                }
                if let Some(Dialog::Rename(r)) = &mut self.dialog {
                    r.paste(&text);
                    return Some(Effect::Redraw);
                }
                self.last_key = Some(now);
                if self.chat_input() && !self.failed() && !self.small {
                    self.paste_chat(&text);
                    return Some(Effect::Redraw);
                }
                if self.edit.is_some() && self.dialog.is_none() {
                    self.paste_edit(&text);
                    return Some(Effect::Redraw);
                }
                if !self.editing() || self.failed() || self.small {
                    return None;
                }
                if self.image_editing() {
                    return self.image_paste(&text);
                }
                if self.guest_editing() {
                    self.paste_guest(&text);
                    return Some(Effect::Redraw);
                }
                if self.command_editing() {
                    return self.paste_command(&text);
                }
                let mut effect = Effect::Redraw;
                for c in text.chars().filter(|c| !c.is_control()) {
                    effect = self.dialog_key(KeyCode::Char(c));
                }
                Some(effect)
            }
            Event::Mouse(mouse) if !self.small => {
                if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left))
                    && matches!(self.dialog, Some(Dialog::Rename(_)))
                {
                    self.rename_key(KeyCode::Enter);
                    return Some(Effect::Redraw);
                }
                if self.dialog.is_none() && self.hints.guide().is_none() && !self.failed() {
                    if matches!(
                        mouse.kind,
                        MouseEventKind::Drag(MouseButton::Left)
                            | MouseEventKind::Up(MouseButton::Left)
                    ) && self
                        .film_drag(mouse.column, matches!(mouse.kind, MouseEventKind::Up(_)))
                    {
                        return Some(Effect::Redraw);
                    }
                    if let Some(redraw) = self.edge(mouse, now) {
                        return Some(redraw);
                    }
                    if usize::from(mouse.column) < self.bar.width
                        && matches!(
                            mouse.kind,
                            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                        )
                    {
                        if self.bar.focus.is_none() {
                            self.focus_sidebar();
                        }
                        return self.sidebar_key(if mouse.kind == MouseEventKind::ScrollUp {
                            KeyCode::Up
                        } else {
                            KeyCode::Down
                        });
                    }
                }
                let hit = match mouse.kind {
                    MouseEventKind::ScrollDown => return self.wheel(KeyCode::Down),
                    MouseEventKind::ScrollUp => return self.wheel(KeyCode::Up),
                    MouseEventKind::Down(MouseButton::Right)
                        if self.dialog.is_none() && !self.failed() =>
                    {
                        let pos = Position::new(mouse.column, mouse.row);
                        let (_, Hit::Link(Link::Sandbox(id))) =
                            self.hits.iter().rev().find(|(r, _)| r.contains(pos))?
                        else {
                            return None;
                        };
                        self.open_controls(&id.clone());
                        return Some(Effect::Redraw);
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        let at = Position::new(mouse.column, mouse.row);
                        self.hits
                            .iter()
                            .rev()
                            .find(|(r, _)| r.contains(at))?
                            .1
                            .clone()
                    }
                    _ => return None,
                };
                if self.failed() {
                    return self.error_key(match hit {
                        Hit::Key(code) => code,
                        _ => KeyCode::Esc,
                    });
                }
                self.bar.focus = None;
                if let Hit::Number(index, Some(key)) = hit {
                    self.held_number = Some((now + Duration::from_millis(400), index, key));
                }
                self.click(hit)
            }
            Event::Resize(..) => Some(Effect::Redraw),
            _ => None,
        }
    }

    fn wheel(&mut self, key: KeyCode) -> Option<Effect> {
        if self.chat_input() {
            return self.chat_key(
                KeyEvent::from(if key == KeyCode::Up {
                    KeyCode::PageUp
                } else {
                    KeyCode::PageDown
                }),
                false,
            );
        }
        if self.failed() || self.hints.guide().is_some() {
            return None;
        }
        match self.dialog {
            None if self.nav.page() == &Route::Usage => return self.usage_key(key),
            None if self.guest_page().is_some() => return self.guest_key(key),
            None if self.kernel_page() => return self.kernel_key(key),
            None if self.image_page() => return self.image_key(key),
            None if self.ssh_page() => return self.ssh_key(key),
            None if self.cmd.active => return self.command_key(key),
            Some(Dialog::Command(_)) => return self.popup_key(key),
            None => self.move_folder(key),
            Some(Dialog::New(_) | Dialog::Path(_)) => return None,
            Some(_) if key == KeyCode::Up => self.scroll = self.scroll.saturating_sub(1),
            Some(_) => self.scroll = self.scroll.saturating_add(1),
        }
        Some(Effect::Redraw)
    }

    fn editing(&self) -> bool {
        if self.bar.focus.is_some() && self.dialog.is_none() {
            return false;
        }
        match &self.dialog {
            Some(Dialog::Networks(p)) => p.editing(),
            Some(Dialog::Ports(p)) => p.editing(),
            Some(Dialog::Path(_) | Dialog::Rename(_)) => true,
            Some(Dialog::Guest(_)) => self.guest_editing(),
            Some(Dialog::New(form)) => {
                form.field == Field::Name || form.index().is_some() || form.search.is_some()
            }
            None if self.finding_provider() => true,
            None if self.image_editing() => true,
            _ => self.command_editing(),
        }
    }

    pub(super) fn repair(&mut self, repair: crate::cli::Repair) -> Option<Effect> {
        match repair {
            crate::cli::Repair::Service => return self.start_service(),
            crate::cli::Repair::Boot(id) => self.open_boot_log(&id),
            crate::cli::Repair::Update => self.manage("update"),
            crate::cli::Repair::Stop(id) if self.session.stop_question(&id).is_some() => {
                self.show(Dialog::Stop(id))
            }
            crate::cli::Repair::Stop(id) => self.act(Action::Stop(id)),
        }
        Some(Effect::Redraw)
    }

    pub(super) fn error_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::Char;
        if let Some(msg) = &mut self.message {
            if key == Char('d') && msg.issue.details.is_some() {
                msg.expanded = !msg.expanded;
                return Some(Effect::Redraw);
            }
            if key == Char('c') && msg.expanded {
                return msg.issue.details.clone().map(Effect::CopyOutput);
            }
            if key == Char('u')
                && let Some(repair) = msg.issue.repair.take()
            {
                self.message = None;
                return self.repair(repair);
            }
        }
        self.message = None;
        Some(Effect::Redraw)
    }

    fn key(&mut self, key: KeyEvent, quiet: bool) -> Option<Effect> {
        use KeyCode::*;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        if ctrl_c(key.code, key.modifiers) {
            return Some(self.quit());
        }
        if self.small {
            return matches!(key.code, Char(c) if shortcut(c) == Char('q')).then(|| self.quit());
        }
        if self.ssh_typing() {
            return self.ssh_key(key.code);
        }
        if self.edit.is_some() && self.dialog.is_none() {
            self.edit_key(key.code);
            return Some(Effect::Redraw);
        }
        if key.code == F(6)
            && self.dialog.is_none()
            && self.guest_page()
                == Some(crate::session::inside::What::Podbag(
                    crate::nav::Tab::Containers,
                ))
            && self
                .hits
                .iter()
                .any(|(_, h)| matches!(h, Hit::Key(F(6)) | Hit::Guest(_, F(6))))
        {
            self.toggle_podbag_guide(None);
            return Some(Effect::Redraw);
        }
        if matches!(key.code, F(6 | 7))
            && self.dialog.is_none()
            && self
                .hits
                .iter()
                .any(|(_, h)| matches!(h, Hit::Key(k) if *k == key.code))
            && let Some(card) = &mut self.scene
        {
            card.folded = !card.folded;
            let folded = card.folded;
            let key = card.player.scene.seen_key();
            self.hints.store_mut().change(|s| s.fold(key, folded));
            return Some(Effect::Redraw);
        }
        if self.failed() {
            return self.error_key(key.code);
        }
        if self.dialog.is_none() && self.hints.guide().is_none() {
            if ctrl && key.code == Char('j') {
                self.toggle_chat();
                return Some(Effect::Redraw);
            }
            if self.chat_input() {
                return self.chat_key(key, quiet);
            }
            if self.ai_page() == Some(super::chat::Page::All)
                && self.bar.focus.is_none()
                && matches!(key.code, Char('1'..='9'))
            {
                return self.overview_number(key);
            }
        }
        if ctrl && self.dialog.is_none() && self.hints.guide().is_none() {
            if key.code == Char('b') {
                self.toggle_sidebar();
                return Some(Effect::Redraw);
            }
            if key.code == Char('k') {
                self.open_commands();
                return Some(Effect::Redraw);
            }
            match key.code {
                Tab | BackTab => {
                    self.switch_tab(shift || key.code == BackTab);
                    return Some(Effect::Redraw);
                }
                Enter if self.in_form() => return self.submit(),
                Char('/' | '7') if self.cmd.active => {
                    self.find();
                    return Some(Effect::Redraw);
                }
                _ => {}
            }
        }
        if ctrl || key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        if self.dialog.is_none()
            && self.hints.guide().is_none()
            && !self.editing()
            && let Char(c) = key.code
            && let Some(page) = super::chat::Page::ALL.into_iter().find(|p| {
                p.sign()
                    .starts_with(if shift { c.to_ascii_uppercase() } else { c })
            })
        {
            self.open_ai_page(page);
            return Some(Effect::Redraw);
        }
        let code = match key.code {
            Tab if shift => BackTab,
            Char(c) if !self.editing() => match shortcut(c) {
                Char('a') if shift || c == 'A' => Char('A'),
                Char('t') if shift => Char('T'),
                Char('s')
                    if (shift || c == 'S') && self.ai_page() == Some(super::chat::Page::All) =>
                {
                    Char('S')
                }
                Char('c') if shift || c == 'C' => Char('C'),
                other => other,
            },
            other => other,
        };
        if matches!(code, Char('y' | ' ') | Enter)
            && (!quiet
                || self.opened.is_some_and(|start| {
                    self.now.saturating_duration_since(start) < Duration::from_millis(700)
                }))
            && (matches!(
                self.dialog,
                Some(
                    Dialog::Delete(_)
                        | Dialog::Stop(_)
                        | Dialog::StopJob(_)
                        | Dialog::Conflict { .. }
                        | Dialog::Connect { .. }
                        | Dialog::Command(Popup::Confirm(..) | Popup::Quit(_))
                )
            ) || matches!(&self.dialog,Some(Dialog::Guest(p)) if matches!(**p, super::guest::Popup::Plan(..))))
        {
            return None;
        }
        self.press(code)
    }

    pub(super) fn repeat_number(&mut self, now: Instant) -> bool {
        let Some((at, index, key)) = self.held_number else {
            return false;
        };
        if now < at {
            return false;
        }
        self.held_number = Some((now + Duration::from_millis(85), index, key));
        self.click(Hit::Number(index, Some(key))).is_some()
    }

    fn click(&mut self, hit: Hit) -> Option<Effect> {
        if self.edit.is_some() && self.dialog.is_none() {
            if let Hit::Key(key) = hit {
                self.edit_key(key);
                return Some(Effect::Redraw);
            }
            if !matches!(hit, Hit::Number(..) | Hit::Size(_)) {
                self.edit = None;
            }
        }
        match hit {
            Hit::Chat(action) => return self.chat_action(action),
            Hit::Link(link) => self.open_link(link),
            Hit::Usage(id) => self.open_usage_row(id),
            Hit::Control(item) => return Some(self.run_control(item)),
            Hit::Power => {
                let id = &self.session.chosen()?.id;
                if self.bar.power_click.as_ref().is_some_and(|(last, at)| {
                    last == id
                        && self.now.saturating_duration_since(*at) < Duration::from_millis(500)
                }) {
                    return None;
                }
                self.bar.power_click = Some((id.clone(), self.now));
                return self.toggle_power();
            }
            Hit::Guest(at, key) => return self.guest_click(at, key),
            Hit::GuestItem(at) => return self.guest_item(at),
            Hit::Kernel(index) => return self.select_kernel(index),
            Hit::Image(index) => return self.image_click(index),
            Hit::Ssh(index) => return self.ssh_click(index),
            Hit::Scene(step) => {
                if let Some(scene) = &mut self.scene {
                    scene.seek(step);
                }
            }
            Hit::Toggle => self.toggle_sidebar(),
            Hit::Section(section) => self.show_section(section),
            Hit::Key(key) if self.chat_input() && self.chat.in_panel() => {
                return self.chat_key(key.into(), true);
            }
            Hit::Key(KeyCode::Char('n')) if self.cmd.active => self.new_form(Size::default()),
            Hit::Key(key) => return self.press(key),
            Hit::Command(target) => return self.command_click(target),
            Hit::Folder(index) => self.select(index),
            Hit::Path(index) => {
                if let Some(Dialog::Path(path)) = &mut self.dialog {
                    path.chosen = index;
                }
            }
            Hit::Linux(index) => {
                if let Some(Dialog::New(form)) = &mut self.dialog {
                    if index == usize::MAX {
                        form.field = Field::Image;
                        form.more = true;
                        form.search = Some(super::form::Edit::default());
                        form.selected = 0;
                    } else {
                        form.choose(index);
                    }
                }
            }
            Hit::Field(field) => {
                if let Some(Dialog::New(form)) = &mut self.dialog {
                    form.field = field;
                    if field == Field::Options {
                        form.expanded = !form.expanded;
                    }
                }
            }
            Hit::Keep(side) => {
                if let Some(Dialog::Conflict { keep, .. }) = &mut self.dialog {
                    *keep = side;
                }
            }
            Hit::Language(index) => self.use_language(index),
            Hit::Pictures(index) => self.show(Dialog::Pictures(index)),
            Hit::Number(index, key) => {
                if let Some(Dialog::New(form)) = &mut self.dialog {
                    form.field = *[Field::Cpu, Field::Memory, Field::Disk].get(index)?;
                    if let Some(key) = key {
                        form.key(key, &self.session);
                    }
                } else if self.in_form() {
                    return self.command_number(index, key);
                } else if let Some(edit) = &mut self.edit {
                    if index >= edit.numbers.0.len() {
                        return None;
                    }
                    if edit.row >= 2
                        && edit.row != 2 + index
                        && let Some(vm) = self.session.chosen()
                    {
                        let i = edit.row - 2;
                        edit.numbers.0[i].blur(self.session.edit_rules(vm)[i], self.words);
                    }
                    edit.row = 2 + index;
                    if let Some(key) = key {
                        self.edit_key(key);
                    }
                }
            }
            Hit::Size(index) => {
                if let Some(guide) = self.hints.guide_mut() {
                    guide.size = index;
                } else if let Some(Dialog::New(form)) = &mut self.dialog {
                    form.field = Field::Size;
                    form.numbers
                        .choose(index, form.rules(&self.session), self.words);
                } else if self.in_form() {
                    self.resource_size(index);
                } else if let Some(edit) = &mut self.edit
                    && let Some(vm) = self.session.chosen()
                {
                    edit.row = 1;
                    edit.numbers
                        .choose(index, self.session.edit_rules(vm), self.words);
                }
            }
        }
        Some(Effect::Redraw)
    }

    pub(super) fn tab(&mut self, index: usize) {
        if let Some(vm) = self.session.snapshot().and_then(|s| s.vms.get(index)) {
            self.open_link(Link::Sandbox(vm.id.clone()));
        }
    }

    pub(super) fn show_section(&mut self, section: Section) {
        self.chat.leave_work();
        if let Some(vm) = self.session.chosen() {
            self.nav.show(&vm.id, section);
            self.folder = None;
        }
    }

    fn select(&mut self, index: usize) {
        let path = self.folders().nth(index).map(|row| row.folder.clone());
        self.folder = path;
    }

    fn move_folder(&mut self, key: KeyCode) {
        let count = self.folders().count();
        if count == 0 {
            return;
        }
        let at = self
            .folders()
            .position(|row| Some(&row.folder) == self.folder.as_ref());
        let index = match key {
            KeyCode::Home => 0,
            KeyCode::End => count - 1,
            KeyCode::Up => at.map_or(count - 1, |i| i.saturating_sub(1)),
            _ => at.map_or(0, |i| (i + 1).min(count - 1)),
        };
        self.select(index);
    }

    fn press(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        if key == Char('i') && !self.editing() && matches!(self.dialog, None | Some(Dialog::Help)) {
            if self.dialog.is_none() && self.hints.guide().is_none() && !self.work_open() {
                let target =
                    if self.nav.page() == &Route::Sandbox && self.section() == Section::Overview {
                        self.session.chosen().map(crate::identity::Target::sandbox)
                    } else {
                        self.guest_icon()
                    };
                if let Some(target) = target {
                    self.open_icon(target);
                    return Some(Effect::Redraw);
                }
            }
            let current = self.hints.store().language();
            let index = crate::lang::Choice::available()
                .position(|option| option == current)
                .unwrap_or_default();
            self.show(Dialog::Language(index));
            return Some(Effect::Redraw);
        }
        if key == Char(':') && matches!(self.dialog, Some(Dialog::Help)) && !self.cmd.active {
            self.close_dialog();
            self.open_commands();
            return Some(Effect::Redraw);
        }
        if matches!(self.dialog, Some(Dialog::Guest(_))) {
            return self.popup_guest(key);
        }
        if let Some(Dialog::Menu(at)) = &mut self.dialog {
            let menu = super::sidebar::menu(self.words, self.hints.store().get().films);
            *at = super::commands::moved(key, *at, menu.len());
            let c = match key {
                Enter => menu[*at].0.chars().next()?,
                Char(c) if menu.iter().any(|(k, _)| k.starts_with(c)) => c,
                Esc => {
                    self.close_dialog();
                    return Some(Effect::Redraw);
                }
                _ => return Some(Effect::Redraw),
            };
            self.close_dialog();
            match c {
                'a' => self.hints.store_mut().change(|s| s.films = !s.films),
                'w' => return Some(Effect::Browser),
                'q' => return Some(self.quit()),
                'v' => self.choose_pictures(),
                'g' => {
                    if let Some(s) = self.session.snapshot() {
                        self.hints.open_guide(s);
                    }
                }
                'i' => {
                    self.show(Dialog::Help);
                    return self.press(Char('i'));
                }
                '?' => self.show(Dialog::Help),
                _ => self.open_commands(),
            }
            return Some(Effect::Redraw);
        }
        if matches!(self.dialog, Some(Dialog::Command(_))) {
            return self.popup_key(key);
        }
        if self.dialog.is_some() {
            return Some(self.dialog_key(key));
        }
        if self.hints.guide().is_none() {
            if !self.editing() {
                match key {
                    Char('A') if self.session.snapshot().is_some() => {
                        self.open_link(Link::Usage);
                        return Some(Effect::Redraw);
                    }
                    Char('u')
                        if self.nav.page() == &Route::Sandbox
                            && self.section() == Section::Overview
                            && self.bar.focus.is_none()
                            && self
                                .session
                                .chosen()
                                .is_some_and(|vm| self.session.pending_edit(&vm.id)) =>
                    {
                        return self.sandbox_key(key);
                    }
                    Char('u')
                        if !matches!(self.nav.page(),Route::Manage(key) if key=="update")
                            && self.session.updates.card(crate::session::updates::now()) =>
                    {
                        self.bar.focus = None;
                        self.manage("update");
                        return Some(Effect::Redraw);
                    }
                    Char('b') => {
                        self.toggle_sidebar();
                        return Some(Effect::Redraw);
                    }
                    Char('m') => {
                        self.show(Dialog::Menu(0));
                        return Some(Effect::Redraw);
                    }
                    Char('/')
                        if self.bar.focus.is_none()
                            && self.ai_page() == Some(super::chat::Page::Accounts) =>
                    {
                        return self.ai_page_key(key);
                    }
                    Char('/' | ':') => {
                        self.open_commands();
                        return Some(Effect::Redraw);
                    }
                    Char('n') if self.session.snapshot().is_some() => {
                        self.new_form(Size::default());
                        return Some(Effect::Redraw);
                    }
                    _ => {}
                }
            }
            if self.bar.focus.is_some() {
                return self.sidebar_key(key);
            }
            if self.nav.page() == &Route::Sandbox
                && self.section() == Section::Overview
                && !self.cmd.active
                && !self.work_open()
                && key == Esc
                && self.kernel_card_key(key)
            {
                return Some(Effect::Redraw);
            }
            if self.kernel_page()
                && let Some(effect) = self.kernel_key(key)
            {
                return Some(effect);
            }
            if let Some(effect) = self.usage_key(key) {
                return Some(effect);
            }
            if self.image_page()
                && let Some(effect) = self.image_key(key)
            {
                return Some(effect);
            }
            if self.ssh_page()
                && let Some(effect) = self.ssh_key(key)
            {
                return Some(effect);
            }
            if key == Char('z')
                && self.nav.page() == &Route::Sandbox
                && self.section() == Section::Overview
                && !self.cmd.active
                && let Some(command) = self
                    .session
                    .chosen()
                    .and_then(|vm| self.session.ssh.command(&vm.id))
            {
                return Some(Effect::CopyOutput(command));
            }
            if self.nav.page() == &Route::Sandbox
                && !self.cmd.active
                && let Some(effect) = self.setup_key(key)
            {
                return Some(effect);
            }
            if self.guest.reading()
                && let Some(effect) = self.guest_key(key)
            {
                return Some(effect);
            }
            if let Some(effect) = self.ai_page_key(key) {
                return Some(effect);
            }
            if key == Char('c') && !self.cmd.active && !self.editing() {
                self.toggle_chat();
                return Some(Effect::Redraw);
            }
            if (matches!(key, Tab | BackTab) && !self.in_form())
                || (key == Left && !self.on_updates() && (!self.cmd.active || self.in_list()))
            {
                self.focus_sidebar();
                return Some(Effect::Redraw);
            }
        }
        // The guide covers the command, so its keys are not the command's.
        if self.cmd.active && self.hints.guide().is_none() {
            return self.command_key(key);
        }
        if key == Char('q') {
            return Some(self.quit());
        }
        if self.hints.guide().is_some() {
            self.guide_key(key);
            return Some(Effect::Redraw);
        }
        match key {
            Char(':') => self.open_commands(),
            Char('?') => self.show(Dialog::Help),
            Char('v') => self.choose_pictures(),
            Char('w') => return Some(Effect::Browser),
            Char('n') if self.session.snapshot().is_some() => self.new_form(Size::default()),
            Char('g') => {
                if let Some(s) = self.session.snapshot() {
                    self.hints.open_guide(s);
                }
            }
            Char('t' | 'x') if self.guest_page().is_some() => return self.guest_key(key),
            Char('t') => {
                let place = self.place();
                if self.hints.tip(&place).is_some() {
                    self.hints.next_tip(&place, false);
                }
                self.hints.show_tips(true);
            }
            Char('T') => self.toggle_tips(),
            Char('x') => self.hints.show_tips(false),
            _ if self.guest_page().is_some()
                && !(self.nav.page() == &Route::Sandbox && matches!(key, Char('1'..='4'))) =>
            {
                return self.guest_key(key);
            }
            Char(n @ '1'..='4') if self.nav.page() == &Route::Sandbox => {
                self.show_section(SECTIONS[n as usize - '1' as usize])
            }
            Esc if self.folder.is_none() => self.focus_sidebar(),
            _ if self.nav.page() != &Route::Sandbox || self.section() != Section::Overview => {
                return None;
            }
            Up | Down | Home | End => self.move_folder(key),
            Esc => self.folder = None,
            Char('d' | 'u') if self.session.chosen().is_none() => {
                if let Some(Err(Trouble::Other(raw))) = self.session.state() {
                    self.issue(crate::cli::explain(raw, self.words, None), true);
                    return self.error_key(key);
                }
            }
            Enter if self.session.chosen().is_none() => match self.session.state() {
                Some(Err(Trouble::ServiceOff)) => return self.start_service(),
                Some(Err(Trouble::Other(_))) => self.refresh(),
                Some(Ok(_)) => self.new_form(Size::default()),
                _ => {}
            },
            _ => return self.sandbox_key(key),
        }
        Some(Effect::Redraw)
    }

    pub(super) fn starting_for_terminal(&self, vm: &Vm) -> bool {
        vm.state.can_start() && matches!(&self.opening, Some(Opening::Sandbox(id)) if id == &vm.id)
    }

    pub(super) fn actions(&self, vm: &Vm) -> Vec<Button<'static>> {
        let w = self.words;
        let mut buttons = Vec::new();
        let off = vm.state.can_start();
        let free = !self.session.is_busy(&vm.id) && !vm.state.moving() && self.opening.is_none();
        let can_enter = free && (vm.state == VmState::Running || off);
        if let Some(row) = self.row() {
            let disconnect = Action::Disconnect {
                vm: vm.id.clone(),
                folder: row.folder.clone(),
            };
            if !self.session.is_busy(&key_of(&disconnect)) {
                if can_enter {
                    let text = if off {
                        w.t("terminal.key_on_here")
                    } else {
                        w.t("terminal.key_here")
                    };
                    buttons.push(Button::enter(text));
                }
                if !row.conflicts.is_empty() && !self.session.is_busy(&format!("resolve {}", vm.id))
                {
                    buttons.push(Button::new("r", w.of(label::RESOLVE)));
                }
                buttons.push(Button::new("d", w.of(label::DISCONNECT)));
            }
            buttons.push(Button::new("Esc", w.of(label::BACK)));
            return buttons;
        }
        if can_enter {
            let text = if off {
                w.t("terminal.key_on")
            } else {
                w.of(label::IN_A_TERMINAL)
            };
            buttons.push(Button::enter(text));
        } else if self.starting_for_terminal(vm)
            || vm.state == VmState::Starting
            || matches!(self.session.doing(&vm.id), Some(Action::Start(_)))
        {
            buttons.push(Button::new("", w.t("power.turning_on")));
        } else if vm.state.moving() || vm.state == VmState::Paused {
            buttons.push(Button::new("", w.of(label::TERMINAL)));
        }
        if free {
            buttons.push(Button::new("a", w.t("group.network.name")));
            if self.session.ports_here() {
                buttons.push(Button::new("p", w.t("containers.ports")));
            }
            buttons.push(Button::new("e", w.t("edit.open")));
            if self.session.pending_edit(&vm.id) {
                buttons.push(Button::new(
                    "r",
                    w.t(if off {
                        "edit.save"
                    } else {
                        "containers.restart"
                    }),
                ));
                buttons.push(Button::new("u", w.t("edit.undo")));
            }
        }
        if self.place().abilities.folder && !self.session.is_busy(&format!("connect {}", vm.id)) {
            buttons.push(Button::new("f", w.of(label::CONNECT_FOLDER)));
        }
        if w.startup_issue(vm)
            .is_some_and(|issue| issue.details.is_some())
        {
            buttons.push(Button::new("!", w.t("word.details")));
        }
        if free && self.session.boot_log(&vm.id).is_some() {
            buttons.push(Button::new("o", w.t("power.boot_log")));
        }
        if free && self.session.deletion(&vm.id).is_some() {
            buttons.push(Button::new(
                "d",
                w.of(if off {
                    label::DELETE
                } else {
                    label::STOP_DELETE_MENU
                }),
            ));
        }
        if !off && vm.ipv4.is_some() {
            buttons.push(Button::new("C", w.t("sandbox.copy_address")));
        }
        buttons
    }

    /// The terminal of the chosen sandbox, whatever question its card shows.
    pub(super) fn open_shell(&mut self) -> Option<Effect> {
        let vm = self.session.chosen()?;
        if !self.actions(vm).iter().any(|b| b.code() == KeyCode::Enter) {
            return None;
        }
        let (id, name) = (vm.id.clone(), vm.name.clone());
        self.opening = Some(Opening::Sandbox(id.clone()));
        Some(Effect::Shell {
            vm: id,
            name,
            folder: self.folder.clone(),
        })
    }

    pub(super) fn sandbox_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        if self.kernel_card_key(key) {
            return Some(Effect::Redraw);
        }
        let vm = self.session.chosen()?;
        if key == Char('s') {
            return self.toggle_power();
        }
        if !self.actions(vm).iter().any(|button| button.code() == key) {
            return None;
        }
        let id = vm.id.clone();
        match key {
            Enter => return self.open_shell(),
            Char('!') => {
                self.issue(self.words.startup_issue(vm)?, true);
                if let Some(message) = &mut self.message {
                    message.expanded = true;
                }
            }
            Char('o') => self.open_boot_log(&id),
            Char('a') => self.show(Dialog::Networks(Box::new(super::networks::Panel::new(id)))),
            Char('p') => self.show(Dialog::Ports(Box::new(super::ports::Panel::new(id)))),
            Char('e') => self.begin_edit(),
            Char('u') => self.session.undo_edit(&id),
            Char('r') if self.folder.is_none() && self.session.pending_edit(&id) => {
                let news = self.session.restart_edit(&id);
                self.hear(news);
            }
            Char('f') => {
                let path = PathField::new(id);
                let text = path.edit.text.clone();
                self.show(Dialog::Path(path));
                return Some(Effect::Inside(text));
            }
            Char('d') => {
                if let Some(folder) = self.folder.take() {
                    self.act(Action::Disconnect { vm: id, folder });
                } else if let Some(request) = self.session.deletion(&id) {
                    self.show(Dialog::Delete(request));
                }
            }
            Char('r') => {
                if let Some(folder) = self.folder.clone() {
                    self.show(Dialog::Conflict {
                        vm: id,
                        folder,
                        keep: Keep::Computer,
                    });
                }
            }
            Char('C') => {
                if let Some(address) = &vm.ipv4 {
                    return Some(Effect::Copy(address.clone()));
                }
            }
            _ => {}
        }
        Some(Effect::Redraw)
    }

    pub(super) fn start_service(&mut self) -> Option<Effect> {
        if cfg!(target_os = "linux") {
            // The CLI asks for sudo on the calling terminal.
            return self.in_terminal(crate::commands::Line {
                vm: None,
                path: "service start".into(),
                kind: crate::commands::Kind::Terminal,
                args: vec!["service".into(), "start".into()],
                at: Default::default(),
                save_files: false,
                terminal: true,
                sudo: false,
            });
        }
        self.act(Action::StartService);
        Some(Effect::Redraw)
    }

    pub(super) fn foreground_command(&mut self) -> Option<Effect> {
        if self.opening.is_some() {
            return None;
        }
        let line = self.session.commands.take_foreground()?;
        self.in_terminal(line)
    }

    fn in_terminal(&mut self, line: crate::commands::Line) -> Option<Effect> {
        if self.opening.is_some() {
            return None;
        }
        self.opening = Some(Opening::Command);
        Some(Effect::Command(line))
    }

    fn toggle_tips(&mut self) {
        self.hints.set_tips_at_start(!self.hints.tips_at_start());
    }

    fn guide_key(&mut self, key: KeyCode) {
        use KeyCode::*;
        let Some(guide) = self.hints.guide_mut() else {
            return;
        };
        match key {
            Esc => self.hints.end_guide(),
            BackTab | Left => guide.back(),
            Enter | Right | Tab => {
                if let Some(size) = self.hints.next_page() {
                    self.new_form(size);
                }
            }
            Up | Down if guide.page() == Page::Size => {
                guide.size = next(guide.size, Size::ALL.len(), key == Up)
            }
            Char(' ') if guide.page() == Page::Places => self.toggle_tips(),
            _ => {}
        }
    }

    fn use_language(&mut self, index: usize) {
        if let Some(choice) = crate::lang::Choice::available().nth(index) {
            self.hints.store_mut().set_language(choice);
            let (words, warn) = self.hints.store().terminal_words();
            self.words = words;
            self.session.set_words(words);
            self.scene = None;
            self.close_dialog();
            if warn {
                self.say(words.t("language.terminal_ar").into(), false);
            }
        }
    }

    fn dialog_key(&mut self, key: KeyCode) -> Effect {
        if matches!(self.dialog, Some(Dialog::Networks(_))) {
            return self.network_key(key);
        }
        if matches!(self.dialog, Some(Dialog::Ports(_))) {
            return self.port_key(key);
        }
        use KeyCode::*;
        if let Some(Dialog::New(form)) = &mut self.dialog
            && form.search.is_some()
        {
            form.search_key(key, self.words);
            return Effect::Redraw;
        }
        if key == Esc {
            self.close_dialog();
            return Effect::Redraw;
        }
        let Some(dialog) = &mut self.dialog else {
            return Effect::Redraw;
        };
        match key {
            PageUp => {
                self.scroll = self.scroll.saturating_sub(5);
                return Effect::Redraw;
            }
            PageDown => {
                self.scroll = self.scroll.saturating_add(5);
                return Effect::Redraw;
            }
            _ => {}
        }
        let action = match dialog {
            Dialog::Controls(..) => return self.control_key(key),
            Dialog::Rename(_) => {
                self.rename_key(key);
                return Effect::Redraw;
            }
            Dialog::Help if key == Char('v') => {
                self.choose_pictures();
                None
            }
            Dialog::Icon(target, at) => {
                let (tiles, _) = target.tiles();
                match key {
                    Up | Left | Down | Right | Tab | BackTab => {
                        *at = next(*at, tiles.len(), matches!(key, Up | Left | BackTab))
                    }
                    Home => *at = 0,
                    End => *at = tiles.len() - 1,
                    Enter => {
                        let result = self
                            .hints
                            .store_mut()
                            .set_icon(target, tiles.get(*at).cloned());
                        self.close_dialog();
                        if result.is_err() {
                            self.say(self.words.t("settings.save_failed").into(), true);
                        }
                    }
                    _ => {}
                }
                None
            }
            Dialog::Language(at) => {
                let len = crate::lang::Choice::available().count();
                match key {
                    Up | Down | Tab | BackTab => *at = next(*at, len, matches!(key, Up | BackTab)),
                    Home => *at = 0,
                    End => *at = len - 1,
                    Enter => {
                        let index = *at;
                        self.use_language(index);
                    }
                    _ => {}
                }
                None
            }
            Dialog::Pictures(at) => {
                match key {
                    Up | Down | Tab | BackTab => {
                        *at = next(*at, MODES.len(), matches!(key, Up | BackTab))
                    }
                    Enter => {
                        let choice = MODES[*at];
                        self.use_pictures(choice);
                    }
                    _ => {}
                }
                None
            }
            Dialog::New(form) => {
                if key != Enter || form.field == Field::Options {
                    form.key(key, &self.session);
                    return Effect::Redraw;
                }
                form.sandbox(&self.session).map(Action::Create)
            }
            Dialog::Path(path) => {
                if key == Enter {
                    return Effect::Check(path.edit.text.clone());
                }
                if path.key(key) {
                    path.invalid = false;
                    path.paths.clear();
                    path.chosen = 0;
                    return Effect::Inside(path.edit.text.clone());
                }
                None
            }
            Dialog::StopJob(number) if key == Char('y') => {
                let news = self.session.answer_stop(*number, true);
                self.close_dialog();
                self.hear(news);
                return self.foreground_command().unwrap_or(Effect::Redraw);
            }
            Dialog::Stop(id) if key == Char('y') => {
                if self.session.is_busy(id) || self.session.stop_question(id).is_none() {
                    self.close_dialog();
                    return Effect::Redraw;
                }
                let news = self.session.confirmed_stop(id);
                self.close_dialog();
                self.hear(news);
                return Effect::Redraw;
            }
            Dialog::Delete(r) if key == Char('y') => {
                let news = self.session.confirm_delete(r);
                self.close_dialog();
                self.hear(news);
                return Effect::Redraw;
            }
            Dialog::Connect { vm, folder } if key == Enter => Some(Action::Connect {
                vm: vm.clone(),
                folder: folder.clone(),
            }),
            Dialog::Conflict { vm, folder, keep } => {
                if matches!(key, Up | Down | Tab | BackTab) {
                    *keep = match keep {
                        Keep::Computer => Keep::Sandbox,
                        Keep::Sandbox => Keep::Computer,
                    };
                } else if key == Enter {
                    let row = self.session.snapshot().and_then(|s| {
                        s.folders
                            .iter()
                            .find(|row| row.vm_id == *vm && row.folder == *folder)
                    });
                    if let Some(conflict) = row.and_then(|r| r.conflicts.first()) {
                        let action = Action::Resolve {
                            vm: vm.clone(),
                            file: folder.join(&conflict.path),
                            keep: *keep,
                        };
                        self.act(action);
                    }
                }
                None
            }
            _ => {
                match key {
                    Up => self.scroll = self.scroll.saturating_sub(1),
                    Down => self.scroll = self.scroll.saturating_add(1),
                    Home => self.scroll = 0,
                    End => self.scroll = usize::MAX,
                    _ => {}
                }
                None
            }
        };
        if let Some(action) = action {
            self.close_dialog();
            self.act(action);
        }
        Effect::Redraw
    }

    /// Answers for an earlier path may arrive while somebody is still typing.
    pub fn inside(&mut self, text: &str, paths: Vec<String>) {
        if self.ssh_typing() {
            self.ssh_paths(text, paths);
            return;
        }
        if !matches!(self.dialog, Some(Dialog::Path(_))) {
            self.command_inside(text, paths);
            return;
        }
        if let Some(Dialog::Path(path)) = &mut self.dialog
            && path.edit.text == text
        {
            path.paths = paths;
            path.chosen = 0;
        }
    }

    pub fn checked(&mut self, text: &str, folder: Option<PathBuf>) {
        if let Some(Dialog::Path(path)) = &mut self.dialog
            && path.edit.text == text
        {
            if let Some(folder) = folder {
                let vm = path.vm.clone();
                self.apply(crate::session::Msg::Picked {
                    vm,
                    folder: Some(folder),
                });
            } else {
                path.invalid = true;
            }
        }
    }
}
