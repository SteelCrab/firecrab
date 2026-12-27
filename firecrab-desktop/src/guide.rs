//! The first steps: a few pages that every face shows in its own way. Nobody has to see
//! them: the first page asks, each page can be skipped, and a menu brings them back.

use crate::create::Size;
use crate::tips::Face;
use crate::words::{Words, label};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// Asks whether to show the others.
    Welcome,
    /// What a sandbox is.
    Sandbox,
    /// How big the first one is going to be.
    Size,
    /// The window, the terminal and the browser, and whether tips are shown.
    Places,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guide {
    pages: Vec<Page>,
    at: usize,
    /// The chosen one of `Size::ALL`.
    pub size: usize,
}

impl Guide {
    /// At the first start. `empty`: there is no sandbox yet.
    pub fn first(empty: bool) -> Self {
        let mut guide = Self::again(empty);
        guide.pages.insert(0, Page::Welcome);
        guide
    }

    /// Somebody asked for it, so it does not ask whether to show it.
    pub fn again(empty: bool) -> Self {
        let mut pages = vec![Page::Sandbox, Page::Places];
        if empty {
            pages.insert(1, Page::Size);
        }
        Self {
            pages,
            at: 0,
            size: Size::MEDIUM,
        }
    }

    pub fn page(&self) -> Page {
        self.pages[self.at]
    }

    /// Which step this is, and of how many. The question is not a step.
    pub fn step(&self) -> Option<(usize, usize)> {
        let questions = usize::from(self.pages[0] == Page::Welcome);
        (self.at >= questions).then(|| (self.at + 1 - questions, self.pages.len() - questions))
    }

    pub fn is_last(&self) -> bool {
        self.at + 1 == self.pages.len()
    }

    pub fn can_go_back(&self) -> bool {
        self.at > 0
    }

    pub fn back(&mut self) {
        self.at = self.at.saturating_sub(1);
    }

    /// Does nothing on the last page.
    pub fn next(&mut self) {
        if !self.is_last() {
            self.at += 1;
        }
    }

    /// What was chosen for the first sandbox, if there was a choice.
    pub fn chosen_size(&self) -> Option<Size> {
        let asked = self.pages.contains(&Page::Size);
        asked.then(|| Size::ALL[self.size.min(Size::ALL.len() - 1)])
    }
}

impl Words {
    /// The heading and the text of a page. `folder`: this Firecrab can connect folders.
    pub fn page(self, page: Page, face: Face, folder: bool) -> (&'static str, String) {
        let (title, text) = match page {
            Page::Welcome => (self.t("guide.welcome_title"), self.t("guide.welcome_text")),
            Page::Sandbox => (
                self.t("guide.tab_title"),
                if folder {
                    self.t("guide.tab_text")
                } else {
                    self.t("guide.tab_text_plain")
                },
            ),
            Page::Size => (self.t("guide.size_title"), self.t("guide.size_text")),
            Page::Places => (
                self.t("guide.faces_title"),
                match face {
                    Face::Window => self.t("guide.faces_window"),
                    Face::Terminal => self.t("guide.faces_terminal"),
                    Face::Browser => self.t("guide.faces_browser"),
                },
            ),
        };
        let mut text = text.to_owned();
        // The terminal shows its two marks next to the text.
        if page == Page::Sandbox && face != Face::Terminal {
            text.push(' ');
            text.push_str(self.t("guide.tab_logo"));
        }
        (title, text)
    }

    /// For the last page: the name of `face`, and how to get there from `here`.
    pub fn face(self, face: Face, here: Face) -> (&'static str, &'static str) {
        let name = self.of(match face {
            Face::Window => label::WINDOW,
            Face::Terminal => label::IN_A_TERMINAL,
            Face::Browser => label::BROWSER,
        });
        let way = match (face, here) {
            _ if face == here => self.t("guide.here"),
            (Face::Window, _) => "Firecrab Desktop",
            (_, Face::Window) => self.t("guide.in_menu"),
            (Face::Browser, _) => "w",
            (Face::Terminal, _) => "firecrab-ui",
        };
        (name, way)
    }

    /// The name of `Size::ALL[index]`, and what it is good for.
    pub fn size(self, index: usize) -> (&'static str, &'static str) {
        match index {
            0 => (self.t("guide.light"), self.t("guide.light_text")),
            1 => (self.t("guide.medium"), self.t("guide.medium_text")),
            _ => (self.t("guide.large"), self.t("guide.large_text")),
        }
    }

    pub fn size_facts(self, size: Size) -> String {
        self.fill(
            "guide.facts",
            &[
                ("cpu", &size.cpus().to_string()),
                ("memory", &size.memory_gb().to_string()),
                ("disk", &size.disk_gb().to_string()),
            ],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_start_asks_and_the_menu_does_not() {
        let mut guide = Guide::first(true);
        assert_eq!((guide.page(), guide.step()), (Page::Welcome, None));
        let mut seen = Vec::new();
        while !guide.is_last() {
            guide.next();
            seen.push((guide.page(), guide.step()));
        }
        let steps = [
            (Page::Sandbox, Some((1, 3))),
            (Page::Size, Some((2, 3))),
            (Page::Places, Some((3, 3))),
        ];
        assert_eq!(seen, steps);
        guide.next();
        assert_eq!(guide.page(), Page::Places);
        assert_eq!(Guide::again(true).page(), Page::Sandbox);
        assert_eq!(Guide::again(true).step(), Some((1, 3)));
    }

    #[test]
    fn only_a_first_sandbox_gets_a_size() {
        let mut guide = Guide::again(true);
        assert_eq!(guide.chosen_size(), Some(Size::default()));
        guide.size = 2;
        assert_eq!(guide.chosen_size(), Some(Size::ALL[2]));
        let guide = Guide::again(false);
        assert_eq!((guide.chosen_size(), guide.step()), (None, Some((1, 2))));
    }

    #[test]
    fn a_page_can_be_left_backwards() {
        let mut guide = Guide::first(false);
        guide.back();
        assert!(!guide.can_go_back());
        guide.next();
        guide.back();
        assert_eq!(guide.page(), Page::Welcome);
    }
}
