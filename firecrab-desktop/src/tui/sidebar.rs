use std::time::{Duration, Instant};

use ratatui::crossterm::event::{
    KeyCode::{self, *},
    MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use ratatui::style::Modifier;

use super::input::Hit;
use super::pictures::Picture;
use super::screen::{BOLD, DIM, NORMAL, REVERSE, Screen, Width};
use super::{Dialog, Effect, Tui};
use crate::distro::Logo;
use crate::host::VmState;
use crate::nav::{self, Page, Section, Sidebar};
use crate::session::CREATE;
use crate::words::{Words, label};

pub(super) const SECTIONS: [Section; 4] = [
    Section::Overview,
    Section::Containers,
    Section::Images,
    Section::Apps,
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Link {
    Search,
    Talk,
    Usage,
    Chat(String, crate::ai::ChatId),
    More(String, String),
    Ai(super::chat::Page),
    Sandbox(String),
    Containers,
    Apps,
    ManageMore,
    Group(&'static str),
    Menu,
}

struct Grab {
    start: u16,
    width: u16,
    wish: Sidebar,
}

#[derive(Default)]
pub(super) struct Bar {
    pub focus: Option<Link>,
    pub width: usize,
    pub cols: usize,
    pub power_click: Option<(String, Instant)>,
    hover: Option<Link>,
    bright: bool,
    drag: Option<Grab>,
    pressed: Option<(u16, Instant)>,
    offset: usize,
}

fn sign(link: &Link) -> &'static str {
    match link {
        Link::Search => "/",
        Link::Talk => "c",
        Link::Usage => "▦",
        Link::ManageMore => "…",
        Link::Ai(page) => page.sign(),
        Link::Containers => "C",
        Link::Apps => "A",
        Link::Menu => "m",
        Link::Group("ssh") => "K",
        Link::Group("image") => "I",
        Link::Group("kernel") => "k",
        Link::Group("network") => "N",
        Link::Group("volume") => "V",
        Link::Group("schedule") => "S",
        Link::Group("host") => "H",
        Link::Group("service") => "F",
        Link::Group("check") => "?",
        Link::Group("update") => "U",
        _ => "·",
    }
}

pub(super) use crate::cells::middle;

impl Tui {
    pub(super) fn sidebar_width(&self, cols: usize) -> usize {
        if cols < 72 {
            return 0;
        }
        let wish = self
            .bar
            .drag
            .as_ref()
            .map_or_else(|| self.hints.store().get().sidebar, |d| d.wish);
        let extra = if cols >= 120 && self.chat_open() {
            40.
        } else {
            0.
        };
        let shown = nav::shown(wish, cols as f32 * 8., (64. + extra) * 8.);
        if cols < 96 || shown.narrow {
            5
        } else {
            usize::from(shown.width) / 8
        }
    }

    pub(super) fn toggle_sidebar(&mut self) {
        self.bar.drag = None;
        self.hints
            .store_mut()
            .change(|s| s.sidebar.narrow = !s.sidebar.narrow);
    }

    pub(super) fn edge(&mut self, mouse: MouseEvent, now: Instant) -> Option<Effect> {
        use MouseEventKind::*;
        let x = mouse.column;
        let near = self.bar.width > 0 && (self.bar.width - 1).abs_diff(usize::from(x)) <= 1;
        match mouse.kind {
            Down(MouseButton::Left) if near => {
                let twice = self.bar.pressed.take().is_some_and(|(at, t)| {
                    at == x && now.saturating_duration_since(t) < Duration::from_millis(400)
                });
                if twice {
                    self.toggle_sidebar()
                } else {
                    self.bar.pressed = Some((x, now));
                    let mut wish = self.hints.store().get().sidebar;
                    wish.narrow = self.bar.width == 5;
                    let width = if wish.narrow {
                        40
                    } else {
                        wish.width.min(((self.bar.cols - 64) * 8).min(320) as u16)
                    };
                    self.bar.drag = Some(Grab {
                        start: x,
                        width,
                        wish,
                    });
                }
            }
            Drag(MouseButton::Left) => {
                let d = self.bar.drag.as_mut()?;
                self.bar.pressed = None;
                let points = f32::from(d.width) + (f32::from(x) - f32::from(d.start)) * 8.;
                d.wish = nav::dragged_in(
                    d.wish,
                    points.min(self.bar.cols.saturating_sub(64) as f32 * 8.),
                    self.bar.cols as f32 * 8.,
                );
            }
            Up(MouseButton::Left) => {
                let d = self.bar.drag.take()?;
                if self.bar.pressed.is_none() {
                    self.hints.store_mut().change(|s| s.sidebar = d.wish);
                }
                self.bar.bright = near;
            }
            Moved => {
                let pos = Position::new(x, mouse.row);
                let hover = self.hits.iter().rev().find_map(|(r, hit)| match hit {
                    Hit::Link(link) if !near && r.contains(pos) => Some(link.clone()),
                    _ => None,
                });
                if near == self.bar.bright && hover == self.bar.hover {
                    return None;
                }
                self.bar.hover = hover;
                self.bar.bright = near;
            }
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    fn current_link(&self) -> Option<Link> {
        if let Some(page) = self.ai_page() {
            return Some(Link::Ai(page));
        }
        if self.chat_open()
            && let Some(vm) = self.session.chosen()
            && let Some(id) = self.chat.current(&vm.id)
        {
            return Some(Link::Chat(vm.id.clone(), id.clone()));
        }
        let page = self.nav.origin().unwrap_or(self.nav.page());
        match page {
            Page::Usage => Some(Link::Usage),
            Page::Sandbox => self.session.chosen().map(|vm| Link::Sandbox(vm.id.clone())),
            Page::Containers(_) => Some(Link::Containers),
            Page::Apps(_) => Some(Link::Apps),
            Page::Manage(key) if key == "kernel" => Some(Link::Group("kernel")),
            Page::Manage(key) if key == "image" => Some(Link::Group("image")),
            Page::Manage(key) if key == "ssh" => Some(Link::Group("ssh")),
            Page::Manage(key) => self
                .session
                .commands
                .catalog()?
                .group(key)
                .map(|g| Link::Group(g.key)),
            Page::Search if self.nav.origin().is_none() => Some(Link::Search),
            _ => None,
        }
    }

    fn links(&self) -> Vec<Link> {
        let mut links = vec![Link::Search, Link::Talk];
        if self.session.snapshot().is_some() {
            links.push(Link::Usage);
        }
        if self.bar.width != 5
            && let Some(s) = self.session.snapshot()
        {
            for vm in &s.vms {
                links.push(Link::Sandbox(vm.id.clone()));
                if self.bar.width > 5 {
                    self.chat_links(&vm.id, &mut links);
                }
            }
        }
        if self.bar.width > 0 {
            links.extend(super::chat::Page::ALL.map(Link::Ai));
            let open = self.hints.store().get().manage_more;
            let catalog = self.session.commands.catalog();
            if open && catalog.is_some() {
                links.push(Link::ManageMore);
            }
            links.extend([
                Link::Containers,
                Link::Apps,
                Link::Group("image"),
                Link::Group("kernel"),
                Link::Group("ssh"),
            ]);
            if let Some(c) = catalog {
                if !open {
                    links.push(Link::ManageMore);
                }
                for key in [
                    "network", "volume", "schedule", "host", "service", "check", "update",
                ] {
                    if c.group(key).is_some()
                        && (open
                            || self.current_link() == Some(Link::Group(key))
                            || key == "update" && self.session.has_update())
                    {
                        links.push(Link::Group(key))
                    }
                }
            }
        }
        links.push(Link::Menu);
        links
    }

    fn link_title<'a>(&'a self, link: &'a Link) -> &'a str {
        let w = self.words;
        match link {
            Link::Search => w.of(label::FIND_COMMAND),
            Link::Talk => w.t("ai.chat"),
            Link::Usage => w.t("usage.all"),
            Link::Chat(..) => w.t("ai.chat"),
            Link::More(_, title) => title,
            Link::ManageMore => w.t(if self.hints.store().get().manage_more {
                "scene.card.fold"
            } else {
                "word.more"
            }),
            Link::Ai(page) => w.t(page.key()),
            Link::Menu => w.of(label::MENU),
            Link::Sandbox(id) => self.session.vm(id).map_or("", |vm| &vm.name),
            Link::Containers => w.t("sidebar.containers"),
            Link::Apps => w.t("sidebar.apps"),
            Link::Group("ssh") => w.t("ssh.title"),
            Link::Group("kernel") => w.t("kernels.title"),
            Link::Group("image") => w.t("sidebar.linux_images"),
            Link::Group(key) => self
                .session
                .commands
                .catalog()
                .and_then(|c| c.group(key))
                .map_or("", |g| w.t(g.name)),
        }
    }

    pub(super) fn focus_sidebar(&mut self) {
        let links = self.links();
        self.bar.focus = Some(
            self.current_link()
                .filter(|l| links.contains(l))
                .unwrap_or(Link::Search),
        );
    }

    pub(super) fn open_link(&mut self, link: Link) {
        self.pause_film();
        self.bar.focus = None;
        self.bar.hover = None;
        match link {
            Link::Search => self.open_commands(),
            Link::Talk => self.toggle_chat(),
            Link::Usage => {
                self.cmd.active = false;
                self.nav.usage();
                self.usage = Default::default();
            }
            Link::Chat(vm, id) => self.open_chat(&vm, Some(id)),
            Link::More(vm, _) => self.more_chats(&vm),
            Link::ManageMore => {
                self.hints
                    .store_mut()
                    .change(|s| s.manage_more = !s.manage_more);
                // The heading moves up. Keep Down aimed at the first new item.
                self.bar.focus = Some(if self.hints.store().get().manage_more {
                    Link::Group("ssh")
                } else {
                    Link::ManageMore
                });
            }
            Link::Ai(page) => self.open_ai_page(page),
            Link::Menu => self.show(Dialog::Menu(0)),
            Link::Sandbox(id) => {
                if self.session.vm(&id).is_some() {
                    self.cmd.active = false;
                    self.nav.open_sandbox(&id);
                    self.session.choose(id);
                    self.folder = None;
                }
            }
            Link::Containers => {
                self.cmd.active = false;
                self.nav.containers(Default::default());
            }
            Link::Apps => {
                self.cmd.active = false;
                self.nav.apps(Default::default());
            }
            Link::Group("ssh") => self.open_ssh(),
            Link::Group(key) => self.manage(key),
        }
    }

    pub(super) fn sidebar_key(&mut self, key: KeyCode) -> Option<Effect> {
        let links = self.links();
        let at = links
            .iter()
            .position(|l| Some(l) == self.bar.focus.as_ref())
            .unwrap_or_default();
        match key {
            Char(' ' | '.') => {
                if let Link::Sandbox(id) = &links[at] {
                    self.open_controls(id);
                }
            }
            Char('c') => self.open_link(Link::Talk),
            Enter | Right => self.open_link(links[at].clone()),
            Esc | Tab | BackTab => self.bar.focus = None,
            Char('1'..='9') => {
                if let Char(n) = key {
                    self.tab(n as usize - '1' as usize)
                }
            }
            Char('<' | '>') => self.hints.store_mut().change(|s| {
                s.sidebar = nav::step(
                    s.sidebar,
                    if key == Char('<') {
                        -nav::STEP
                    } else {
                        nav::STEP
                    },
                )
            }),
            Char('q') => return Some(self.quit()),
            Up | Down | Home | End | PageUp | PageDown => {
                let at = super::commands::moved(key, at, links.len());
                self.bar.focus = Some(links[at].clone());
                self.bar.hover = None;
            }
            _ => return None,
        }
        Some(Effect::Redraw)
    }

    pub(super) fn section(&self) -> Section {
        self.session
            .chosen()
            .map_or(Section::Overview, |vm| self.nav.section(&vm.id))
    }

    pub(super) fn section_tabs(&self, s: &mut Screen<'_>) {
        let w = self.words;
        let y = if self.bar.width > 5 { 0 } else { 1 };
        s.put(0, y, &" ".repeat(s.w), NORMAL);
        let mut x = 2;
        let work = self.has_chat();
        let gap = if s.w >= 72 || (s.w >= 64 && !work) {
            3
        } else {
            1
        };
        if work {
            let ink = if self.work_open() {
                BOLD.add_modifier(Modifier::UNDERLINED)
            } else {
                DIM
            };
            let end = s.put(x, y, w.t("ai.work"), ink);
            s.hit(x, y, end, Hit::Chat(super::chat::Act::Work));
            x = end + gap;
        }
        for (i, (section, key)) in SECTIONS
            .into_iter()
            .zip([
                "sidebar.overview",
                "sidebar.containers",
                "group.image.name",
                "sidebar.apps",
            ])
            .enumerate()
        {
            let count = self.session.chosen().and_then(|vm| match section {
                Section::Overview | Section::Terminal => None,
                Section::Containers => self
                    .session
                    .inside
                    .containers(&vm.id)
                    .known()
                    .map(<[_]>::len),
                Section::Images => self.session.inside.images(&vm.id).known().map(<[_]>::len),
                Section::Apps => self.session.inside.apps(&vm.id).known().map(<[_]>::len),
            });
            let title = w.t(key);
            let title = &count
                .filter(|_| s.w >= 60)
                .map_or_else(|| title.to_string(), |n| format!("{title} {n}"));
            let name = if s.w >= 64 {
                format!("{} {title}", i + 1)
            } else if s.w >= 48 {
                title.to_owned()
            } else {
                middle(title, 8)
            };
            let selected = section == self.section() && !self.work_open();
            let ink = if selected {
                BOLD.add_modifier(Modifier::UNDERLINED)
            } else {
                DIM
            };
            if self.touched_section() == Some(section) {
                x = s.put(x, y, "•", s.colors.agent());
            }
            let end = s.put(x, y, &name, ink);
            s.hit(x, y, end, Hit::Section(section));
            x = end + gap;
        }
    }

    pub(super) fn sidebar(&mut self, s: &mut Screen<'_>) {
        self.bar.cols = s.w;
        self.bar.width = self.sidebar_width(s.w);
        let width = self.bar.width;
        if width == 0 {
            return;
        }
        let narrow = width == 5;
        let w = self.words;
        let edge = width - 1;
        let border = if self.bar.drag.is_some() {
            REVERSE
        } else if self.bar.bright {
            BOLD
        } else {
            DIM
        };
        for y in 0..s.h {
            s.put(edge, y, "│", border);
        }
        let links = self.links();
        let selected = self.bar.focus.clone().or_else(|| self.current_link());
        let ink = |link: &Link| {
            if selected.as_ref() == Some(link) {
                if self.bar.focus.is_some() {
                    REVERSE
                } else {
                    BOLD
                }
            } else {
                NORMAL
            }
        };
        if !narrow {
            let x = s.put(1, 0, "Firecrab", BOLD);
            if let Some(sample) = s.sample {
                s.fit(x + 1, 0, edge.saturating_sub(x + 4), sample, DIM);
            }
        }
        s.put(edge - 2, 0, if narrow { "›" } else { "‹" }, BOLD);
        s.hit(edge - 3, 0, edge, Hit::Toggle);
        for (y, link) in [(1, Link::Search), (2, Link::Talk), (s.h - 1, Link::Menu)] {
            let title = if narrow {
                sign(&link).into()
            } else {
                format!("{} {}", sign(&link), self.link_title(&link))
            };
            let style = if link != Link::Talk {
                ink(&link)
            } else if self.session.chosen().is_none() {
                DIM
            } else if self.bar.focus.as_ref() == Some(&link) {
                REVERSE.add_modifier(Modifier::BOLD)
            } else if self.chat_open() {
                BOLD
            } else {
                REVERSE
            };
            s.fit(if narrow { 2 } else { 1 }, y, edge - 2, &title, style);
            s.hit(0, y, edge, Hit::Link(link));
        }
        let mut rows = Vec::new();
        if !narrow {
            rows.push(None)
        }
        for link in &links[2..links.len() - 1] {
            if !narrow
                && (matches!(link, Link::Ai(super::chat::Page::All))
                    || (*link == Link::Containers && rows.last() != Some(&Some(&Link::ManageMore))))
            {
                rows.push(None)
            }
            rows.push(Some(link));
        }
        let room = s.h - 4;
        let mut offset = self.bar.offset.min(rows.len().saturating_sub(room));
        if let Some(i) = rows
            .iter()
            .position(|l| l.is_some() && *l == selected.as_ref())
        {
            offset = offset.min(i).max((i + 1).saturating_sub(room));
        }
        self.bar.offset = offset;
        for (i, row) in rows.iter().enumerate().skip(offset).take(room) {
            let y = i + 3 - offset;
            let Some(link) = row else {
                let text = if i == 0 {
                    w.t("group.sandbox.name")
                } else if matches!(rows.get(i + 1), Some(Some(Link::Ai(_)))) {
                    w.t("sidebar.ai")
                } else {
                    w.t("sidebar.manage")
                };
                s.fit(1, y, edge - 4, text, DIM);
                if i == 0 && self.session.snapshot().is_some() && !self.session.is_busy(CREATE) {
                    s.put(edge - 2, y, "+", BOLD);
                    s.hit(edge - 3, y, edge, Hit::Key(Char('n')));
                }
                continue;
            };
            let style = ink(link);
            if style == REVERSE {
                s.put(0, y, &" ".repeat(edge), REVERSE);
            }
            if let Link::Chat(vm, id) = link {
                self.chat_link(s, vm, id, y, style);
            } else if let Link::More(_, text) = link {
                s.fit(5, y, edge - 6, text, style);
            } else if matches!(link, Link::ManageMore)
                && self.hints.store().get().manage_more
                && !narrow
            {
                let label = self.link_title(link);
                let start = edge.saturating_sub(label.width() + 1).max(edge / 2);
                s.fit(1, y, start - 2, w.t("sidebar.manage"), DIM);
                s.fit(start, y, edge - start, label, style);
            } else if matches!(link, Link::Group("update")) && self.session.has_update() {
                let style = s.colors.distro(Logo::Rocky).patch(style);
                if narrow {
                    s.put(2, y, sign(link), style);
                } else {
                    s.fit(3, y, edge - 6, self.link_title(link), style);
                }
                s.put(if narrow { 3 } else { edge - 2 }, y, "•", style);
            } else if let Link::Ai(super::chat::Page::All) = link {
                let waiting = self.session.ai.as_ref().map_or(0, |d| d.waiting());
                let x = usize::from(!narrow || waiting < 10);
                s.put(x, y, super::chat::LIST_ICON, style);
                if !narrow {
                    s.fit(4, y, edge - 7, self.link_title(link), style);
                }
                if waiting > 0 {
                    let count = waiting.to_string();
                    let right = if narrow { edge } else { edge - 1 };
                    let count = if narrow && count.len() > 2 {
                        "…"
                    } else {
                        &count
                    };
                    s.put(
                        right - count.width(),
                        y,
                        count,
                        s.colors.attention().patch(style),
                    );
                }
            } else if narrow {
                let letter = sign(link);
                debug_assert_eq!(letter.width(), 1);
                s.put(2, y, letter, style);
            } else if let Link::Sandbox(id) = link
                && let Some(vm) = self.session.vm(id)
            {
                let on = vm.state == VmState::Running;
                let moving = vm.state.moving() || self.session.is_busy(id);
                let (mark, color) = if moving {
                    ("◐", DIM)
                } else if on {
                    ("●", s.colors.distro(Logo::Rocky))
                } else if vm.state == VmState::Error {
                    ("!", s.colors.attention())
                } else {
                    ("○", DIM)
                };
                s.put(1, y, mark, color.patch(style));
                let x = if s.picture(3, y, Picture::sandbox(self.hints.icons(), vm, on, false)) {
                    6
                } else {
                    3
                };
                let state = match vm.state {
                    VmState::Running if !moving => "",
                    _ => self.session.state_text(vm),
                };
                let right = edge - 1 - state.width().min(edge / 2);
                s.put(
                    x,
                    y,
                    &crate::cells::shorten(&vm.name, right.saturating_sub(x + 1)),
                    style,
                );
                s.fit(
                    right,
                    y,
                    edge - right,
                    state,
                    if style == REVERSE { style } else { color },
                );
            } else {
                if matches!(link, Link::Usage) {
                    s.put(1, y, sign(link), style);
                }
                s.fit(3, y, edge - 4, self.link_title(link), style);
            }
            s.hit(0, y, edge, Hit::Link((*link).clone()));
        }
    }

    pub(super) fn sidebar_hint(&self, s: &mut Screen<'_>) {
        if s.w >= 4
            && self.bar.width <= 5
            && let Some(link) = self.bar.hover.as_ref().or(self.bar.focus.as_ref())
        {
            let y = s.h - 1;
            s.put(0, y, &" ".repeat(s.w), NORMAL);
            s.fit(2, y, s.w - 4, self.link_title(link), BOLD);
            s.hits
                .retain(|(r, _)| r.y as usize != y || r.x < s.left as u16);
        }
    }
}

pub(super) fn menu(words: Words, films: bool) -> [(&'static str, String); 8] {
    [
        (":", words.of(label::ALL_COMMANDS).into()),
        ("v", words.t(super::pictures::TITLE).into()),
        ("i", words.t("language.title").into()),
        ("w", words.of(label::IN_BROWSER).into()),
        ("g", words.of(label::SHOW_GUIDE).into()),
        (
            "a",
            format!(
                "[{}] {}",
                if films { "x" } else { " " },
                words.t("film.auto")
            ),
        ),
        ("?", words.t("word.help").into()),
        ("q", words.of(label::QUIT).into()),
    ]
}
