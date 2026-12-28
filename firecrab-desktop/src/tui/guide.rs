use crate::tui::screen::Width;

use crate::create::Size;
use crate::distro::Logo;
use crate::guide::{Guide, Page};
use crate::host::Trouble;
use crate::session::SERVICE;
use crate::tips::Face;
use crate::words::label;

use super::Tui;
use super::input::Hit;
use super::screen::{BOLD, Button, DIM, NORMAL, REVERSE, Screen, buttons_width, tail, wrap};

impl Tui {
    pub(super) fn notice(&self, s: &mut Screen<'_>) {
        if let Some(view) = self.session.setup() {
            self.setup_page(s, &view);
            return;
        }
        let w = self.words;
        let mut keys = Vec::new();
        let mut error = false;
        let (title, text) = match self.session.state() {
            Some(Ok(_)) => {
                let (title, about) = w.first();
                if let Some(name) = self.session.making() {
                    keys.push(Button::new("", w.of(label::CREATING)));
                    let room = s.w - s.welcome_left() - 1;
                    let fixed = self.session.making_text("").width();
                    let name = tail(name, room.saturating_sub(fixed));
                    let mut text = self.session.making_text(&name);
                    if let Some(hint) = self.session.making_hint() {
                        text.push('\n');
                        text.push_str(hint);
                    }
                    (title, text)
                } else {
                    keys.push(Button::enter(w.of(label::NEW)));
                    (title, about.to_owned())
                }
            }
            other => {
                let trouble = other.and_then(|result| result.as_ref().err());
                match trouble {
                    Some(Trouble::ServiceOff) => {
                        if self.session.is_busy(SERVICE) {
                            keys.push(Button::new("", w.of(label::STARTING_SERVICE)));
                        } else {
                            keys.push(Button::enter(w.of(label::START_SERVICE)));
                        }
                    }
                    Some(Trouble::Other(raw)) => {
                        error = true;
                        let issue = crate::cli::explain(raw, w, None);
                        keys.push(Button::enter(w.of(label::TRY_AGAIN)));
                        if let Some(repair) = issue.repair {
                            keys.push(Button::new("u", repair.label(w)));
                        }
                        if issue.details.is_some() {
                            keys.push(Button::new("d", w.t("word.details")));
                        }
                    }
                    _ => {}
                }
                w.notice(trouble)
            }
        };
        keys.push(Button::new("q", w.t("word.quit")));
        s.welcome(title, &text, &keys, error);
    }

    pub(super) fn guide(&self, s: &mut Screen<'_>, guide: &Guide) {
        s.put(1, 0, "Firecrab", BOLD);
        if let Some(label) = s.sample {
            s.put(12, 0, label, DIM);
        }
        s.line(1);
        if let Some((page, total)) = guide.step() {
            let step = format!("{page} / {total}");
            s.put(s.w - 1 - step.width(), 0, &step, DIM);
        }
        let w = self.words;
        let page = guide.page();
        let (title, text) = w.page(page, Face::Terminal, self.place().abilities.folder);
        let go = match page {
            Page::Welcome => label::START_GUIDE,
            Page::Places if guide.chosen_size().is_some() => label::CREATE_SANDBOX,
            Page::Places => label::BEGIN,
            _ => label::NEXT,
        };
        let mut keys = vec![Button::enter(w.of(go))];
        if page == Page::Size {
            keys.push(Button::new("↑↓", w.t("word.choose")));
        }
        if guide.can_go_back() {
            keys.push(Button::new("←", w.of(label::BACK)));
        }
        keys.push(Button::new("Esc", w.of(label::SKIP)));
        if page == Page::Welcome {
            keys.push(Button::new("i", w.t("language.title")));
            s.welcome(title, &text, &keys, false);
            return;
        }
        let roomy = s.h >= 22 && s.w >= 64;
        let x = if roomy { 4 } else { 1 };
        let width = s.w - 2 * x;
        let footer = if roomy {
            s.h - 4
        } else {
            s.h - 1 - usize::from(buttons_width(&keys) > width)
        };
        let mut y = if roomy { 4 } else { 2 };
        for line in wrap(title, width) {
            s.put(x, y, &line, BOLD);
            y += 1;
        }
        y += usize::from(roomy);
        let lines = if page == Page::Sandbox {
            sentences(&text, width)
        } else {
            wrap(&text, width)
        };
        let need = match page {
            Page::Size => 3,
            Page::Places => 4,
            _ => 2,
        };
        for line in lines {
            if y + need >= footer {
                break;
            }
            s.put(x, y, &line, NORMAL);
            y += 1;
        }
        if roomy {
            y = y.max(if page == Page::Sandbox { 11 } else { 9 });
        }
        match page {
            Page::Sandbox => self.sandbox_example(s, x, y, footer),
            Page::Size => self.sizes(s, x, y, footer, guide.size),
            Page::Places => self.places(s, x, y, footer),
            Page::Welcome => {}
        }
        s.buttons(x, footer, s.w - x, &keys);
    }

    fn sandbox_example(&self, s: &mut Screen<'_>, x: usize, mut y: usize, footer: usize) {
        let w = self.words;
        let on = s.colors.distro(Logo::Ubuntu);
        if y + 4 <= footer {
            s.put(x + 1, y, "● ", on);
            s.put(x + 3, y, "dev", BOLD);
            s.put(x + 9, y, "○ legacy", DIM);
            s.put(x + 20, y, "● ", s.colors.distro(Logo::Fedora));
            s.put(x + 22, y, "web-test", DIM);
            s.put(x, y + 1, "━━━━━━━", NORMAL);
            s.put(x + 7, y + 1, &"─".repeat(29), DIM);
            y += if y + 5 <= footer { 3 } else { 2 };
        }
        s.put(x + 1, y, "●", on);
        s.put(x + 3, y, w.t("guide.sample_on"), NORMAL);
        s.put(x + 1, y + 1, "○", DIM);
        s.put(x + 3, y + 1, w.t("guide.sample_off"), NORMAL);
    }

    fn sizes(&self, s: &mut Screen<'_>, x: usize, mut y: usize, footer: usize, chosen: usize) {
        let w = self.words;
        let step = ((footer - y) / 3).clamp(1, 3);
        for (i, size) in Size::ALL.into_iter().enumerate() {
            let (name, about) = w.size(i);
            let chosen = chosen == i;
            let facts = w.size_facts(size);
            if chosen {
                s.put(x, y, "›", BOLD);
            }
            s.put(
                x + 2,
                y,
                name,
                if chosen { BOLD.patch(REVERSE) } else { BOLD },
            );
            let description = if i == Size::MEDIUM {
                w.t("guide.medium_recommended").into()
            } else {
                about.to_owned()
            };
            if step >= 2 {
                s.put(x + 14, y, &description, NORMAL);
            }
            let room = s.w - x - 14;
            let short = format!(
                "{} CPU · {} GB · {} GB",
                size.cpus(),
                size.memory_gb(),
                size.disk_gb()
            );
            s.put(
                x + 14,
                y + usize::from(step >= 2),
                if facts.width() <= room {
                    &facts
                } else {
                    &short
                },
                DIM,
            );
            s.hit(x, y, s.w - x, Hit::Size(i));
            y += step;
        }
    }

    fn places(&self, s: &mut Screen<'_>, x: usize, mut y: usize, footer: usize) {
        let w = self.words;
        let spacious = footer >= y + 8;
        for face in [Face::Window, Face::Terminal, Face::Browser] {
            let (name, way) = w.face(face, Face::Terminal);
            s.put(x + 2, y, name, BOLD);
            s.put(x + 14, y, way, DIM);
            y += if spacious { 2 } else { 1 };
        }
        y += usize::from(spacious);
        s.put(
            x,
            y,
            if self.hints.tips_at_start() {
                "[x]"
            } else {
                "[ ]"
            },
            BOLD,
        );
        let end = s.put(x + 4, y, w.of(label::TIPS_AT_START), NORMAL);
        let change = Button::new("Space", w.t("word.change"));
        s.hit(x, y, end, Hit::Key(change.code()));
        s.button(end + 3, y, &change);
    }
}

fn sentences(text: &str, width: usize) -> Vec<String> {
    text.split_inclusive(". ")
        .flat_map(|part| wrap(part, width))
        .collect()
}

impl Screen<'_> {
    fn welcome_left(&self) -> usize {
        if self.wide() { 30 } else { 2 }
    }

    fn welcome(&mut self, title: &str, text: &str, keys: &[Button<'_>], error: bool) {
        let x = self.welcome_left();
        let mut y = if self.wide() {
            self.crab();
            7
        } else {
            3
        };
        let width = self.w - x - 1;
        let footer = self.h - 1 - usize::from(buttons_width(keys) > width);
        for line in wrap(title, width) {
            self.put(x, y, &line, BOLD);
            y += 1;
        }
        y += 1;
        let lines = if error {
            wrap(text, width)
        } else {
            sentences(text, width)
        };
        for line in lines {
            if y >= footer {
                break;
            }
            self.put(
                x,
                y,
                &line,
                if error { self.colors.error() } else { NORMAL },
            );
            y += 1;
        }
        self.buttons(x, (y + 2).min(footer), self.w - 1, keys);
    }
}
