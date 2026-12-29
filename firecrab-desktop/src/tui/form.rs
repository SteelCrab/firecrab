//! Editing a path or a sandbox name, and the choices in the new sandbox form.

use std::path::MAIN_SEPARATOR;

use ratatui::crossterm::event::KeyCode;
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

use crate::create::{CPUS, DISKS, MEMORY, Size, Source, free_name};
use crate::host::{Choices, NewSandbox};
use crate::session::{CREATE, Session};

#[derive(Default)]
pub(super) struct Edit {
    pub text: String,
    pub cursor: usize,
}

impl Edit {
    pub fn new(text: String) -> Self {
        Self {
            cursor: text.len(),
            text,
        }
    }

    fn before(&self) -> usize {
        self.text[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i)
    }

    fn after(&self) -> usize {
        self.cursor
            + self.text[self.cursor..]
                .graphemes(true)
                .next()
                .map_or(0, str::len)
    }

    pub fn key(&mut self, key: KeyCode) -> bool {
        match key {
            KeyCode::Backspace if self.cursor > 0 => {
                let before = self.before();
                self.text.drain(before..self.cursor);
                self.cursor = before;
            }
            KeyCode::Delete if self.cursor < self.text.len() => {
                self.text.drain(self.cursor..self.after());
            }
            KeyCode::Char(c) if !c.is_control() => {
                self.text.insert(self.cursor, c);
                self.cursor += c.len_utf8();
            }
            _ => {
                self.cursor = match key {
                    KeyCode::Home => 0,
                    KeyCode::End => self.text.len(),
                    KeyCode::Left => self.before(),
                    KeyCode::Right => self.after(),
                    _ => self.cursor,
                };
                return false;
            }
        }
        self.realign();
        true
    }

    pub fn insert(&mut self, text: &str) {
        self.text.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.realign();
    }

    fn realign(&mut self) {
        // An edit may join the letters on either side of the cursor.
        let mut cursor = GraphemeCursor::new(self.cursor, self.text.len(), true);
        if let Ok(false) = cursor.is_boundary(&self.text, 0)
            && let Ok(Some(end)) = cursor.next_boundary(&self.text, 0)
        {
            self.cursor = end;
        }
    }
}

pub(super) struct PathField {
    pub vm: String,
    pub edit: Edit,
    pub paths: Vec<String>,
    pub chosen: usize,
    pub invalid: bool,
}

impl PathField {
    pub fn new(vm: String) -> Self {
        Self {
            vm,
            edit: Edit::new(format!("~{MAIN_SEPARATOR}")),
            paths: Vec::new(),
            chosen: 0,
            invalid: false,
        }
    }

    pub fn key(&mut self, key: KeyCode) -> bool {
        match key {
            KeyCode::Up | KeyCode::BackTab => self.chosen = self.chosen.saturating_sub(1),
            KeyCode::Down => {
                self.chosen = (self.chosen + 1).min(self.paths.len().saturating_sub(1))
            }
            KeyCode::Tab => {
                let Some(next) = self.paths.get(self.chosen) else {
                    return false;
                };
                self.edit = Edit::new(next.clone());
                return true;
            }
            _ => return self.edit.key(key),
        }
        false
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Field {
    Name,
    Image,
    Network,
    Size,
    Cpu,
    Memory,
    Disk,
}

pub(super) struct Form {
    pub name: Edit,
    pub size: Size,
    pub field: Field,
    pub choices: Option<Result<Choices, String>>,
    pub image: usize,
    pub alias: Option<String>,
    pub search: Option<Edit>,
    pub selected: usize,
    pub more: bool,
    pub network: usize,
}

impl Form {
    pub fn new(session: &Session, size: Size) -> Self {
        Self {
            name: Edit::new(free_name(|name| session.is_taken(name))),
            size,
            field: Field::Name,
            choices: None,
            image: 0,
            alias: None,
            search: None,
            selected: 0,
            more: false,
            network: 0,
        }
    }

    pub fn loaded(&mut self, choices: Result<Choices, String>) {
        self.choices = Some(choices);
        self.image = self
            .alias
            .take()
            .and_then(|alias| {
                self.choices()?
                    .linuxes()
                    .iter()
                    .position(|row| row.installed && row.reference == alias)
            })
            .unwrap_or(0);
        self.more = false;
        self.network = 0;
        if !self.fields().contains(&self.field) {
            self.field = Field::Name;
        }
    }

    pub fn choices(&self) -> Option<&Choices> {
        self.choices.as_ref()?.as_ref().ok()
    }

    pub fn source(&self) -> Option<Source<'_>> {
        let row = *self.choices()?.linuxes().get(self.image)?;
        (!self.more).then_some(row.source)
    }

    pub fn find(&self, w: crate::words::Words) -> Vec<(usize, crate::images::Suggestion)> {
        let (Some(choices), Some(search)) = (self.choices(), self.search.as_ref()) else {
            return Vec::new();
        };
        let rows = choices.linuxes();
        let installed = rows
            .iter()
            .filter(|r| r.installed)
            .map(|r| r.name.to_owned())
            .collect::<Vec<_>>();
        let mut found = Vec::new();
        for mut item in crate::images::suggest(
            &search.text,
            crate::images::Place::Sandbox,
            &installed,
            &[w.lang.tag()],
        ) {
            if let Some(index) = rows.iter().position(|row| {
                row.reference == item.value || row.name.eq_ignore_ascii_case(&item.name)
            }) && !found.iter().any(|(i, _)| *i == index)
            {
                item.installed = rows[index].installed;
                let title = rows[index].title();
                if item.name != title {
                    item.name = title;
                    item.ranges.clear();
                }
                found.push((index, item));
            }
        }
        for (i, row) in rows.iter().enumerate() {
            if !found.iter().any(|(j, _)| *j == i)
                && (row
                    .title()
                    .to_lowercase()
                    .contains(&search.text.to_lowercase())
                    || row.reference.contains(&search.text))
            {
                found.push((
                    i,
                    crate::images::Suggestion {
                        value: row.reference.into(),
                        name: row.title(),
                        logo: row.logo,
                        about: String::new(),
                        installed: row.installed,
                        fits: true,
                        ranges: Vec::new(),
                    },
                ));
            }
        }
        for (index, item) in &mut found {
            if rows[*index].needs_update {
                item.about = "guest.needs_update".into();
            }
        }
        found.truncate(8);
        found
    }

    pub fn search_key(&mut self, key: KeyCode, w: crate::words::Words) {
        use KeyCode::*;
        let items = self.find(w);
        match key {
            Esc => {
                self.search = None;
                self.more = false;
            }
            Up | Down | Tab | BackTab => {
                self.selected = next(self.selected, items.len(), matches!(key, Up | BackTab))
            }
            Enter => {
                if let Some((index, _)) = items.get(self.selected) {
                    self.choose(*index);
                }
            }
            _ => {
                if let Some(search) = &mut self.search
                    && search.key(key)
                {
                    self.selected = 0;
                }
            }
        }
    }

    pub fn choose(&mut self, index: usize) {
        self.field = Field::Image;
        self.image = index;
        self.search = None;
        self.more = false;
    }

    pub fn fields(&self) -> Vec<Field> {
        let mut fields = vec![Field::Name];
        if let Some(choices) = self.choices() {
            fields.push(Field::Image);
            if choices.show_network() {
                fields.push(Field::Network);
            }
        }
        fields.extend([Field::Size, Field::Cpu, Field::Memory, Field::Disk]);
        fields
    }

    pub fn key(&mut self, key: KeyCode) {
        if matches!(
            key,
            KeyCode::Tab | KeyCode::Down | KeyCode::BackTab | KeyCode::Up
        ) {
            let fields = self.fields();
            let at = fields
                .iter()
                .position(|f| *f == self.field)
                .unwrap_or_default();
            let back = matches!(key, KeyCode::BackTab | KeyCode::Up);
            self.field = fields[next(at, fields.len(), back)];
            return;
        }
        if self.field == Field::Name {
            self.name.key(key);
            return;
        }
        if !matches!(key, KeyCode::Left | KeyCode::Right) {
            return;
        }
        let back = key == KeyCode::Left;
        let (at, count) = match self.field {
            Field::Size => {
                let from = Size::ALL
                    .iter()
                    .position(|size| *size == self.size)
                    .unwrap_or(Size::MEDIUM);
                self.size = Size::ALL[next(from, Size::ALL.len(), back)];
                return;
            }
            Field::Cpu => (&mut self.size.cpu, CPUS.len()),
            Field::Memory => (&mut self.size.memory, MEMORY.len()),
            Field::Disk => (&mut self.size.disk, DISKS.len()),
            Field::Image => {
                let Some(choices) = self.choices() else {
                    return;
                };
                let len = choices.linuxes().len().min(7);
                let at = if self.more { len } else { self.image.min(len) };
                let index = next(at, len + 1, back);
                self.more = index == len;
                if !self.more {
                    self.image = index
                }
                return;
            }
            Field::Network => {
                let len = self.choices().map_or(0, |choices| choices.networks.len());
                (&mut self.network, len)
            }
            _ => return,
        };
        *at = next(*at, count, back);
    }

    pub fn problem(&self, session: &Session) -> Option<String> {
        let name = self.name.text.trim();
        if let Some(problem) = session.words.name_problem(name, session.is_taken(name)) {
            return Some(problem.into());
        }
        if let Some(Err(trouble)) = session.state() {
            return Some(session.words.notice(Some(trouble)).1);
        }
        None
    }

    pub fn disk_problem(&self, session: &Session) -> Option<String> {
        let needed = self.source()?.min_disk_gb();
        (self.size.disk_gb() < needed).then(|| session.words.disk_problem(needed))
    }

    pub fn sandbox(&mut self, session: &Session) -> Option<NewSandbox> {
        if self.more {
            self.field = Field::Image;
            self.search = Some(Edit::default());
            self.selected = 0;
            return None;
        }
        if self.problem(session).is_some() {
            self.field = Field::Name;
            return None;
        }
        if self.disk_problem(session).is_some() || session.is_busy(CREATE) {
            return None;
        }
        session.snapshot()?;
        let choices = self.choices()?;
        let image = Some(self.source()?.image());
        let network = choices.network(self.network);
        Some(NewSandbox {
            name: self.name.text.trim().into(),
            cpu: self.size.cpus(),
            ram_mib: self.size.memory_gb() * 1024,
            disk_gb: self.size.disk_gb(),
            image,
            network,
        })
    }
}

pub(super) fn next(at: usize, count: usize, back: bool) -> usize {
    let count = count.max(1);
    (at + if back { count - 1 } else { 1 }) % count
}
