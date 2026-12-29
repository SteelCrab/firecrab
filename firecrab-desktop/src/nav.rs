//! The page, the way back from a command and the edge shared by the three faces.

pub use crate::settings::Sidebar;
use std::collections::HashMap;

pub const CHAT_MIN: u16 = 304;
pub const CHAT_MAX: u16 = 640;
pub const WIDTH_MIN: u16 = 180;
pub const WIDTH_MAX: u16 = 320;
pub const WIDTH_DEFAULT: u16 = 212;
pub const COLLAPSE: f32 = 116.;
pub const EXPAND: f32 = 132.;
pub const STEP: i16 = 16;
pub const PAGE_MIN: f32 = 480.;
pub const WINDOW_MIN: f32 = 760.;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Section {
    #[default]
    Overview,
    Terminal,
    Containers,
    Images,
    Apps,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Tab {
    #[default]
    Containers,
    Images,
    Volumes,
    Networks,
    Projects,
    Engine,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Shelf {
    #[default]
    Installed,
    Running,
    Updates,
    Add,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum Page {
    #[default]
    Sandbox,
    Usage,
    Containers(Tab),
    Apps(Shelf),
    Manage(String),
    Command {
        path: String,
    },
    Search,
}

impl Page {
    pub(crate) fn exists(&self, catalog: &crate::commands::Catalog) -> bool {
        match self {
            Self::Manage(key) => {
                matches!(key.as_str(), "ssh" | "image" | "kernel")
                    || key.starts_with("ai.")
                    || catalog.group(key).is_some()
            }
            Self::Command { path } => catalog.command(path).is_some(),
            _ => true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct Nav {
    page: Page,
    origin: Option<Page>,
    before_search: Option<(Page, Option<Page>)>,
    sections: HashMap<String, Section>,
    filter: Option<String>,
}

impl Nav {
    pub fn page(&self) -> &Page {
        &self.page
    }

    pub fn origin(&self) -> Option<&Page> {
        self.origin.as_ref()
    }

    pub fn section(&self, vm: &str) -> Section {
        self.sections.get(vm).copied().unwrap_or_default()
    }

    pub fn usage(&mut self) {
        self.open(Page::Usage);
    }

    pub fn open_sandbox(&mut self, vm: &str) {
        self.sections.entry(vm.into()).or_default();
        self.open(Page::Sandbox);
    }

    pub fn show(&mut self, vm: &str, section: Section) {
        self.sections.insert(vm.into(), section);
        self.open(Page::Sandbox);
    }

    pub fn containers(&mut self, tab: Tab) {
        self.open(Page::Containers(tab));
    }

    pub fn apps(&mut self, shelf: Shelf) {
        self.open(Page::Apps(shelf));
    }

    pub fn manage(&mut self, group: impl Into<String>) {
        self.open(Page::Manage(group.into()));
    }

    pub fn narrow_to(&mut self, vm: Option<&str>) {
        self.filter = vm.map(String::from);
    }

    pub fn filter(&self) -> Option<&str> {
        self.filter.as_deref()
    }

    pub fn command(&mut self, path: impl Into<String>) {
        let page = Page::Command { path: path.into() };
        let from = std::mem::replace(&mut self.page, page);
        if !matches!(from, Page::Command { .. }) {
            self.origin = Some(from);
        }
    }

    pub fn search(&mut self) {
        if self.page != Page::Search && self.origin != Some(Page::Search) {
            let previous = std::mem::replace(&mut self.page, Page::Search);
            self.before_search = Some((previous, self.origin.take()));
        } else {
            self.page = Page::Search;
            self.origin = None;
        }
    }

    pub fn close_search(&mut self) -> bool {
        let Some((page, origin)) = self.before_search.take() else {
            return false;
        };
        self.page = page;
        self.origin = origin;
        true
    }

    pub fn back(&mut self) {
        if self.page == Page::Search && self.close_search() {
            return;
        }
        self.page = self.origin.take().unwrap_or_default();
    }

    pub fn keep(&mut self, exists: impl Fn(&Page) -> bool) -> Option<&'static str> {
        self.before_search
            .take_if(|(p, origin)| !exists(p) || origin.as_ref().is_some_and(|p| !exists(p)));
        if !exists(&self.page) {
            let first = Page::Manage("image".into());
            if matches!(self.page, Page::Manage(_) | Page::Command { .. }) && exists(&first) {
                self.open(first);
                return Some("image");
            }
            self.open(Page::Sandbox);
        } else if self.origin.as_ref().is_some_and(|page| !exists(page)) {
            self.origin = None;
        }
        None
    }

    pub fn forget(&mut self, vm: &str) {
        self.sections.remove(vm);
        if self.filter() == Some(vm) {
            self.filter = None;
        }
    }

    fn open(&mut self, page: Page) {
        self.page = page;
        self.origin = None;
        self.before_search = None;
    }
}

pub fn dragged_in(was: Sidebar, x: f32, window: f32) -> Sidebar {
    if window < WINDOW_MIN {
        was
    } else {
        dragged(was, x)
    }
}

/// The edge in points, after subtracting the initial distance from the pointer.
pub fn dragged(was: Sidebar, x: f32) -> Sidebar {
    if x < COLLAPSE || (was.narrow && x <= EXPAND) {
        return Sidebar {
            narrow: true,
            ..was
        };
    }
    Sidebar {
        width: (x.round() as u16).clamp(WIDTH_MIN, WIDTH_MAX),
        narrow: false,
    }
}

/// Leave the saved wish alone when only a smaller sidebar fits.
pub fn shown(wish: Sidebar, window: f32, page_needs: f32) -> Sidebar {
    let room = window - page_needs;
    if wish.narrow || window < WINDOW_MIN || room < f32::from(WIDTH_MIN) {
        return Sidebar {
            narrow: true,
            ..wish
        };
    }
    Sidebar {
        width: wish.width.clamp(WIDTH_MIN, WIDTH_MAX).min(room as u16),
        narrow: false,
    }
}

pub fn step(was: Sidebar, by: i16) -> Sidebar {
    if was.narrow {
        return Sidebar {
            narrow: by <= 0,
            ..was
        };
    }
    if was.width == WIDTH_MIN && by < 0 {
        return Sidebar {
            narrow: true,
            ..was
        };
    }
    Sidebar {
        width: was
            .width
            .saturating_add_signed(by)
            .clamp(WIDTH_MIN, WIDTH_MAX),
        narrow: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sandbox_keeps_its_section_until_it_is_gone() {
        let mut nav = Nav::default();
        assert_eq!(nav.page(), &Page::Sandbox);
        assert_eq!(nav.section("a"), Section::Overview);
        nav.show("a", Section::Images);
        nav.show("b", Section::Apps);
        nav.open_sandbox("a");
        assert_eq!(nav.section("a"), Section::Images);
        nav.show("a", Section::Containers);
        nav.narrow_to(Some("a"));
        nav.command("vm delete");
        nav.forget("a");
        nav.back();
        assert_eq!(nav.page(), &Page::Sandbox);
        assert_eq!(nav.section("a"), Section::Overview);
        assert_eq!(nav.section("b"), Section::Apps);
        assert_eq!(nav.filter(), None);
    }

    #[test]
    fn a_command_returns_to_its_source_in_one_step() {
        let mut nav = Nav::default();
        nav.manage("image");
        nav.command("image import");
        assert_eq!(nav.origin(), Some(&Page::Manage("image".into())));
        nav.back();
        assert_eq!(nav.page(), &Page::Manage("image".into()));
        nav.search();
        nav.command("vm start");
        nav.command("vm create");
        nav.back();
        assert_eq!(nav.page(), &Page::Search);
        nav.back();
        assert_eq!(nav.page(), &Page::Manage("image".into()));
        nav.containers(Tab::Networks);
        nav.narrow_to(Some("b"));
        nav.command("network list");
        nav.back();
        assert_eq!(nav.page(), &Page::Containers(Tab::Networks));
        assert_eq!(nav.filter(), Some("b"));
        nav.apps(Shelf::Running);
        nav.command("vm list");
        nav.back();
        assert_eq!(nav.page(), &Page::Apps(Shelf::Running));
    }

    #[test]
    fn the_edge_changes_kind_only_after_crossing_the_threshold() {
        let wide = Sidebar::default();
        assert_eq!(wide.width, 212);
        assert!(!wide.narrow);
        assert_eq!(dragged(wide, 116.).width, 180);
        assert!(!dragged(wide, 116.).narrow);
        let narrow = dragged(wide, 115.9);
        assert!(narrow.narrow);
        assert_eq!(narrow.width, 212);
        assert_eq!(dragged(narrow, 132.), narrow);
        assert!(!dragged(narrow, 132.1).narrow);
        assert_eq!(dragged(narrow, 132.1).width, 180);
        assert_eq!(dragged(wide, 203.6).width, 204);
        assert_eq!(dragged(wide, 900.).width, 320);
    }

    #[test]
    fn a_small_window_leaves_the_saved_width_alone() {
        let wish = dragged(Sidebar::default(), 320.);
        assert!(shown(wish, 759.9, 480.).narrow);
        assert_eq!(shown(wish, 760., 480.).width, 280);
        assert_eq!(shown(wish, 799.5, 480.).width, 319);
        assert!(shown(wish, 800., 621.).narrow);
        assert_eq!(shown(wish, 800., 480.), wish);
        let narrow = dragged(wish, 0.);
        assert_eq!(shown(narrow, 1000., 480.), narrow);
    }

    #[test]
    fn arrows_move_the_edge_and_reach_both_ends() {
        let wide = Sidebar::default();
        assert_eq!(step(wide, 16).width, 228);
        assert_eq!(step(wide, -16).width, 196);
        let least = step(step(wide, -16), -16);
        assert_eq!(least.width, 180);
        assert!(step(least, -16).narrow);
        assert_eq!(step(step(least, -16), 16), least);
        assert_eq!(step(wide, i16::MAX).width, 320);
    }

    #[test]
    fn dragging_a_forced_narrow_sidebar_preserves_the_saved_width() {
        let wish = Sidebar::default();
        assert_eq!(dragged_in(wish, 1., WINDOW_MIN - 1.), wish);
        assert!(dragged_in(wish, 1., WINDOW_MIN).narrow);
    }

    #[test]
    fn a_saved_page_missing_from_the_catalog_opens_the_first_management_group() {
        let catalog = crate::commands::Catalog::from_pages(
            "macos",
            include_str!("../tests/help/macos-0.4.3.txt"),
        )
        .unwrap();
        for command in [None, Some("pool create")] {
            let mut saved = Nav::default();
            saved.manage("pool");
            if let Some(path) = command {
                saved.command(path);
            }
            saved.keep(|p| p.exists(&catalog));
            assert_eq!(saved.page(), &Page::Manage("image".into()));
            assert!(saved.origin().is_none());
        }
    }

    #[test]
    fn going_back_after_a_catalog_change_skips_a_removed_page() {
        let mut nav = Nav::default();
        nav.manage("volume");
        nav.command("host use");
        nav.keep(|p| !matches!(p, Page::Manage(_)));
        nav.back();
        assert_eq!(nav.page(), &Page::Sandbox);
        nav.manage("host");
        nav.command("host use");
        nav.keep(|p| !matches!(p, Page::Command { .. }));
        assert_eq!(nav.page(), &Page::Manage("image".into()));
        assert!(nav.origin().is_none());
    }
}
