use super::form::Edit;
use super::pictures::Picture;
use super::screen::{BOLD, Columns, DIM, NORMAL, REVERSE, Screen, wrap};
use super::{Effect, Hit, Size, Tui};
use crate::distro::Distro;
use crate::session::imports::{Row, bytes, picks, size};
use ratatui::crossterm::event::KeyCode;
use ratatui::style::Style;

#[derive(Default)]
pub(super) struct Page {
    selected: usize,
    field: Option<Edit>,
    menu: Option<String>,
    confirm: Vec<Row>,
    film: bool,
}

enum Choice {
    Add,
    Start(String),
    Menu(String),
    Create(String),
    Delete(Vec<Row>),
    Confirm,
    Back,
}

struct Line {
    text: String,
    style: Style,
    choice: Option<usize>,
    logo: Option<&'static str>,
}

#[derive(Default)]
struct Rows {
    lines: Vec<Line>,
    choices: Vec<Choice>,
}

impl Rows {
    fn label(&mut self, text: impl Into<String>, style: Style) {
        self.lines.push(Line {
            text: text.into(),
            style,
            choice: None,
            logo: None,
        });
    }
    fn add(&mut self, text: impl Into<String>, logo: Option<&'static str>, choice: Choice) {
        self.lines.push(Line {
            text: text.into(),
            style: NORMAL,
            choice: Some(self.choices.len()),
            logo,
        });
        self.choices.push(choice);
    }
}

impl Tui {
    pub(super) fn image_page(&self) -> bool {
        matches!(self.nav.page(), crate::nav::Page::Manage(key) if key == "image")
            && !self.cmd.active
    }

    pub(super) fn image_editing(&self) -> bool {
        self.dialog.is_none() && self.image_page() && self.images.field.is_some()
    }

    pub(super) fn open_images(&mut self) {
        self.cmd.active = false;
        self.images = Page::default();
        self.nav.manage("image");
        self.session.open_images();
    }

    fn image_lines(&self, width: usize) -> Rows {
        let w = self.words;
        let mut rows = Rows::default();
        let page = &self.images;
        let images = self.session.image_rows();
        let grid = Columns::dialog(width.saturating_sub(10), 21);
        if !page.confirm.is_empty() {
            rows.label(
                w.t(if page.confirm.len() == 1 {
                    "simages.delete"
                } else {
                    "simages.clean"
                }),
                BOLD,
            );
            for row in &page.confirm {
                rows.label(grid.line(&row.title(), &row.size, ""), NORMAL);
            }
            rows.label(w.t("simages.again"), DIM);
            rows.add(w.t("word.cancel"), None, Choice::Back);
            rows.add(w.t("word.delete"), None, Choice::Confirm);
            return rows;
        }
        if let Some(alias) = &page.menu {
            if let Some(row) = images.iter().find(|r| r.alias == *alias) {
                rows.label(row.title(), BOLD);
                for part in row.tip.lines() {
                    rows.label(part, DIM);
                }
                rows.add(
                    format!("{}…", w.t("command.vm create.name")),
                    None,
                    Choice::Create(alias.clone()),
                );
                if let Some(reason) = &row.blocked {
                    rows.label(format!("{} · {reason}", w.t("word.delete")), DIM);
                } else {
                    rows.add(
                        format!("{}…", w.t("word.delete")),
                        None,
                        Choice::Delete(vec![row.clone()]),
                    );
                }
            }
            rows.add(w.t("word.cancel"), None, Choice::Back);
            return rows;
        }
        if let Some(edit) = &page.field {
            rows.label(w.t("simages.find"), DIM);
            rows.add(
                format!(
                    "{}▏{}",
                    &edit.text[..edit.cursor],
                    &edit.text[edit.cursor..]
                ),
                None,
                Choice::Start(edit.text.trim().into()),
            );
            let query = edit.text.trim().to_lowercase();
            for item in picks(&images, w) {
                if !format!("{} {}", item.name, item.reference)
                    .to_lowercase()
                    .contains(&query)
                {
                    continue;
                }
                if item.have {
                    rows.lines.push(Line {
                        text: format!("{}  {}", item.name, item.size),
                        choice: None,
                        logo: Some(item.logo),
                        style: DIM,
                    });
                } else {
                    rows.add(
                        item.name,
                        Some(item.logo),
                        Choice::Start(item.reference.into()),
                    );
                }
            }
            rows.add(w.t("word.cancel"), None, Choice::Back);
            return rows;
        }
        rows.label(w.t("group.image.about"), DIM);
        rows.add(format!("＋ {}", w.t("simages.add")), None, Choice::Add);
        let state = &self.session.imports;
        for job in &state.downloads {
            let line = job.meter(w);
            let (name, logo) = job.title();
            if job.failed() {
                rows.add(
                    format!("{name}  {}  [{}]", line.text, w.t("word.try_again")),
                    Some(logo),
                    Choice::Start(job.source.clone()),
                );
            } else {
                let bar = line
                    .fraction
                    .map(|n| super::gauge(n, 12))
                    .unwrap_or_default();
                rows.lines.push(Line {
                    text: format!("{name}  {bar} {}  {}", line.percent, line.text),
                    style: BOLD,
                    choice: None,
                    logo: Some(logo),
                });
            }
        }
        if let Some(issue) = &state.error {
            rows.label(crate::cli::explain(issue, w, None).text, NORMAL);
        } else if images.is_empty() && state.loaded && state.downloads.is_empty() {
            rows.label(w.t("cimages.empty"), DIM);
        }
        for row in &images {
            rows.add(
                format!("{} …", grid.line(&row.title(), &row.size, &row.used)),
                Some(row.logo),
                Choice::Menu(row.alias.clone()),
            );
            if let Some(reason) = &row.error {
                if row.unused() {
                    rows.add(
                        format!("{reason}  [{}]", w.t("word.try_again")),
                        None,
                        Choice::Delete(vec![row.clone()]),
                    );
                } else {
                    rows.label(reason, NORMAL);
                }
            }
        }
        if !images.is_empty() {
            rows.label(
                w.fill("simages.used", &[("size", &size(w, bytes(&images, false)))]),
                DIM,
            );
            let free = bytes(&images, true);
            let unused = images.into_iter().filter(Row::unused).collect::<Vec<_>>();
            if !unused.is_empty() {
                rows.add(
                    format!("{} · {}", w.t("simages.clean"), size(w, free)),
                    None,
                    Choice::Delete(unused),
                );
            }
        }
        rows
    }

    pub(super) fn draw_images(&mut self, s: &mut Screen<'_>) {
        let x = s.put(2, 2, self.words.t("sidebar.linux_images"), BOLD);
        let mut y = 3;
        if self.hints.store().get().films
            && self.images.menu.is_none()
            && self.images.confirm.is_empty()
            && self.images.field.is_none()
        {
            let end = s.put(x + 2, 2, "g ▷", NORMAL);
            s.hit(x + 2, 2, end, Hit::Key(KeyCode::Char('g')));
            if self.images.film {
                y = self.scene_card(s, "image", 2, y, s.h.saturating_sub(14));
            }
        }
        let rows = self.image_lines(s.w);
        self.images.selected = self
            .images
            .selected
            .min(rows.choices.len().saturating_sub(1));
        let mut lines = Vec::<Vec<Line>>::new();
        let left = if s.pictures.is_some() { 6 } else { 3 };
        let mut items = rows.lines.into_iter().peekable();
        while let Some(mut line) = items.next() {
            if self.images.field.is_some() && s.w >= 68 && line.logo.is_some() {
                let mut pair = vec![line];
                if let Some(next) = items.next_if(|line| line.logo.is_some()) {
                    pair.push(next);
                }
                lines.push(pair);
                continue;
            }
            for text in wrap(&line.text, s.w.saturating_sub(left + 2).max(1)) {
                lines.push(vec![Line {
                    text,
                    style: line.style,
                    choice: line.choice,
                    logo: line.logo.take(),
                }]);
            }
        }
        let room = s.h.saturating_sub(y + 2);
        let selected = lines
            .iter()
            .position(|pair| {
                pair.iter()
                    .any(|line| line.choice == Some(self.images.selected))
            })
            .unwrap_or(0);
        let top = selected
            .saturating_sub(room / 2)
            .min(lines.len().saturating_sub(room));
        for pair in lines.into_iter().skip(top).take(room) {
            let width = s.w / pair.len();
            for (column, line) in pair.into_iter().enumerate() {
                let x = column * width;
                if let Some(key) = line.logo {
                    s.picture(
                        x + 3,
                        y,
                        Picture::Tab(Distro::of(key).logo, line.style != DIM),
                    );
                }
                let on = line.choice == Some(self.images.selected);
                if on {
                    s.put(x + 1, y, "›", BOLD);
                }
                s.fit(
                    x + left,
                    y,
                    width.saturating_sub(left + 1),
                    &line.text,
                    if on { REVERSE } else { line.style },
                );
                if let Some(i) = line.choice {
                    s.hit(x + 1, y, x + width, Hit::Image(i));
                }
            }
            y += 1;
        }
        s.put(2, s.h - 1, "↑↓   Enter   Esc   Tab", DIM);
    }

    pub(super) fn image_paste(&mut self, text: &str) -> Option<Effect> {
        let text = text.chars().filter(|c| !c.is_control()).collect::<String>();
        self.images.field.as_mut()?.insert(&text);
        self.images.selected = 0;
        Some(Effect::Redraw)
    }

    pub(super) fn image_key(&mut self, key: KeyCode) -> Option<Effect> {
        use KeyCode::*;
        match key {
            Up | Down | PageUp | PageDown => {
                let count = self.image_lines(80).choices.len();
                self.images.selected = super::commands::moved(key, self.images.selected, count);
            }
            Enter => return self.image_click(self.images.selected),
            Esc if self.images.field.is_some()
                || !self.images.confirm.is_empty()
                || self.images.menu.is_some() =>
            {
                self.images = Page::default()
            }
            _ if self.images.field.is_some() => {
                self.images.field.as_mut()?.key(key);
                self.images.selected = 0;
            }
            Char('g') if self.hints.store().get().films => {
                self.images.film = !self.images.film;
                if !self.images.film {
                    self.pause_film();
                }
            }
            Char(' ') if self.images.film => self.scene.as_mut()?.toggle_pause(),
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    pub(super) fn image_click(&mut self, index: usize) -> Option<Effect> {
        let choice = self.image_lines(80).choices.into_iter().nth(index)?;
        self.images.selected = 0;
        match choice {
            Choice::Add => self.images.field = Some(Edit::default()),
            Choice::Start(reference) => {
                if !reference.is_empty() {
                    self.images.field = None;
                    self.session.add_image(&reference);
                }
            }
            Choice::Menu(alias) => self.images.menu = Some(alias),
            Choice::Create(alias) => {
                self.images.menu = None;
                self.new_from_image(Size::default(), Some(alias));
            }
            Choice::Delete(rows) => self.images.confirm = rows,
            Choice::Confirm => {
                let aliases = self
                    .images
                    .confirm
                    .iter()
                    .map(|r| r.alias.clone())
                    .collect::<Vec<_>>();
                self.images = Page::default();
                self.session.delete_images(&aliases);
            }
            Choice::Back => self.images = Page::default(),
        }
        Some(Effect::Redraw)
    }
}

#[test]
fn add_and_delete_by_keyboard_select_the_image_without_a_command_form() {
    use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
    use KeyCode::*;
    let mut tui = Tui::new(
        std::sync::Arc::new(Mock::without_images()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    tui.open_images();
    tui.image_key(Enter);
    for c in "fedora:44".chars() {
        tui.image_key(Char(c));
    }
    tui.image_key(Enter);
    assert_eq!(tui.session.image_rows()[0].title(), "Fedora 44");
    for key in [Down, Enter, Down, Enter, Down, Enter] {
        tui.image_key(key);
    }
    assert!(tui.session.image_rows().is_empty());
}

#[test]
fn the_terminal_stops_reading_images_after_leaving_the_page() {
    use crate::{
        mock::Mock,
        session::{Jobs, Msg},
        settings::Store,
        words::Words,
    };
    let mut tui = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    tui.open_images();
    tui.nav.search();
    tui.apply(Msg::Snapshot(Ok(Default::default())));
    assert!(!tui.session.imports.opened);
}

#[test]
fn the_terminal_creation_dialog_does_not_show_a_failed_image_as_downloading() {
    use crate::{
        mock::Mock,
        session::{
            Jobs, Msg,
            imports::{Job, Reply},
        },
        settings::Store,
        words::Words,
    };
    use ratatui::{Terminal, backend::TestBackend};
    let mut tui = Tui::new(
        std::sync::Arc::new(Mock::without_images()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    let source = "ubuntu:latest";
    tui.apply(Msg::Images(Box::new(Reply::Progress(
        Job {
            reference: source.into(),
            alias: "ubuntu-latest".into(),
            status: "failed".into(),
            log: "connection lost".into(),
            downloaded_bytes: Some(3),
            total_bytes: Some(10),
            ..Default::default()
        },
        source.into(),
    ))));
    tui.new_from_image(Size::default(), None);
    let mut terminal = Terminal::new(TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| tui.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    let ubuntu = buffer
        .content
        .chunks(120)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .find(|line| line.contains("Ubuntu"))
        .unwrap();
    assert!(!ubuntu.contains('━') && !ubuntu.contains(Words::EN.t("simages.network")));
}
