use super::screen::{BOLD, Button, DIM, NORMAL, Screen, Width, wrap};
use super::{Hit, Tui};
use crate::session::kernels::{Action, Card, Foot};
use ratatui::crossterm::event::KeyCode;

impl Tui {
    pub(super) fn kernel_line(
        &self,
        s: &mut Screen<'_>,
        x: usize,
        y: usize,
        indent: usize,
        card: &Card,
    ) {
        s.fit(x, y, indent - 1, self.words.t("kernels.name"), DIM);
        let end = s.put(x + indent, y, &card.version, NORMAL) + 2;
        if let Some(text) = &card.update {
            let right = s.put(end, y, &format!("● + {text}"), s.colors.attention());
            s.hit(end, y, right, Hit::Key(KeyCode::Char('+')));
        } else if let Some(text) = &card.pending {
            s.put(end, y, &format!("→ {text}"), DIM);
        } else if card.updated {
            s.put(
                end,
                y,
                &format!("✓ {}", self.words.t("kernels.updated")),
                BOLD,
            );
        }
    }

    pub(super) fn kernel_prompt(
        &self,
        s: &mut Screen<'_>,
        mut y: usize,
        bottom: usize,
        foot: &Foot,
    ) -> usize {
        let w = self.words;
        let mut buttons = Vec::new();
        if foot.cancel {
            buttons.push(Button::new("Esc", w.t("word.cancel")));
        }
        if foot.later {
            buttons.push(Button::new("p", w.t("kernels.later")));
        }
        if let Some(label) = foot.accept {
            buttons.push(Button::new("y", label).strong());
        }
        if foot.log.is_some() {
            buttons.push(Button::new("o", w.t("kernels.why")));
        }
        if foot.accept.is_none() && foot.meter.is_none() {
            buttons.push(Button::new("Esc", w.t("word.close")));
        }
        let lines = super::screen::button_rows(&buttons, s.w - 3).count();
        let end = bottom.saturating_sub(lines);
        let mut paragraph = |text: &str, style| {
            if text.is_empty() || y >= end {
                return;
            }
            for line in wrap(text, s.w - 4).into_iter().take(end - y) {
                s.put(2, y, &line, style);
                y += 1;
            }
        };
        if let Some(m) = &foot.meter {
            let span = m.fraction.map(|v| super::gauge(v, 12)).unwrap_or_default();
            paragraph(&format!("{span} {}", m.text), BOLD);
        } else {
            paragraph(&foot.title, BOLD);
            paragraph(&foot.detail, DIM);
        }
        if y <= end {
            s.buttons(2, y, s.w - 1, &buttons);
            y += lines;
        }
        y
    }

    fn change_kernel(&mut self, action: Action) {
        let news = self.session.kernel_action(action);
        self.hear(news);
    }

    pub(super) fn container_kernel_foot(&self) -> Option<(String, Foot)> {
        let id = self.session.kernels.repair()?;
        let vm = self.session.vm(id)?;
        let filter = if self.nav.page() == &crate::nav::Page::Sandbox {
            Some(self.session.chosen()?.id.as_str())
        } else {
            self.nav.filter()
        };
        if filter.is_some_and(|selected| selected != id) {
            return None;
        }
        let foot = self.session.kernel_card(vm)?.foot?;
        Some((vm.short_name(), foot))
    }

    pub(super) fn kernel_card_key(&mut self, key: KeyCode) -> bool {
        let Some(vm) = self.session.chosen() else {
            return false;
        };
        let Some(card) = self.session.kernel_card(vm) else {
            return false;
        };
        if key == KeyCode::Char('+') && card.update.is_some() {
            self.change_kernel(Action::Offer { id: vm.id.clone() });
            return true;
        }
        card.foot.is_some_and(|foot| self.kernel_answer(key, &foot))
    }

    pub(super) fn kernel_answer(&mut self, key: KeyCode, foot: &Foot) -> bool {
        use KeyCode::*;
        let token = foot.token;
        let action = match key {
            Char('o') if foot.log.is_some() => {
                if let Some(id) = &foot.log {
                    self.open_console(id, true);
                }
                return true;
            }
            Char('p') if foot.later => Action::Accept {
                token,
                restart: false,
            },
            Char('y') if foot.accept.is_some() => Action::Accept {
                token,
                restart: true,
            },
            Esc if foot.cancel => Action::Cancel { token },
            Esc if foot.meter.is_none() => Action::Dismiss {
                id: foot.log.clone().unwrap_or_default(),
            },
            _ => {
                return foot.blocking()
                    && matches!(
                        key,
                        Enter | Char('s' | 'e' | 'a' | 'd' | 'f' | 'r' | 'p' | 'o')
                    );
            }
        };
        self.change_kernel(action);
        true
    }
}

#[derive(Default)]
pub(super) struct Page {
    selected: usize,
    menu: Option<String>,
    film: bool,
}

enum Choice {
    Send(Action),
    More(String),
    Close,
}

struct Line {
    text: String,
    choice: Option<Choice>,
    logo: Option<crate::distro::Logo>,
}

impl Tui {
    pub(super) fn kernel_page(&self) -> bool {
        matches!(self.nav.page(), crate::nav::Page::Manage(key) if key=="kernel")
            && !self.cmd.active
    }
    pub(super) fn open_kernels(&mut self) {
        self.cmd.active = false;
        self.kernels = Page {
            film: self.hints.store().get().films
                && !self.hints.store().get().folded("scene.kernel"),
            ..Page::default()
        };
        self.nav.manage("kernel");
        self.session.open_kernels();
    }

    fn kernel_lines(&self, page: &crate::session::kernels::Page) -> Vec<Line> {
        let w = self.words;
        let mut lines = vec![];
        let mut add = |text: String, choice, logo| lines.push(Line { text, choice, logo });
        if let Some(version) = &self.kernels.menu {
            add(version.clone(), None, None);
            add(w.t("word.cancel").into(), Some(Choice::Close), None);
            if page.rows.iter().any(|r| r.remove && r.version == *version) {
                add(
                    w.t("word.delete").into(),
                    Some(Choice::Send(Action::Remove {
                        version: Some(version.clone()),
                    })),
                    None,
                );
            }
            return lines;
        }
        if page.can_update {
            add(
                w.t("kernels.all").into(),
                Some(Choice::Send(Action::Group { version: None })),
                None,
            );
        } else if page.current {
            add(w.t("kernels.current").into(), None, None);
        }
        for r in &page.rows {
            let badge = if r.newest { w.t("kernels.newest") } else { "" };
            let ellipsis = if r.remove { "  …" } else { "" };
            let update = if r.update { w.t("ai.update") } else { "" };
            let title = format!(
                "{:9} {badge}{} {}{}  {update}{ellipsis}",
                r.version,
                " ".repeat(9usize.saturating_sub(badge.width())),
                " ".repeat(8usize.saturating_sub(r.size.width())),
                r.size
            );
            let choice = if r.update {
                Some(Choice::Send(Action::Group {
                    version: Some(r.version.clone()),
                }))
            } else if r.remove {
                Some(Choice::More(r.version.clone()))
            } else {
                None
            };
            add(title.trim_end().into(), choice, None);
            if !r.status.is_empty() {
                add(format!("  {}", r.status), None, None);
            }
            for user in &r.users {
                let logo = self
                    .session
                    .vm(&user.id)
                    .map(|v| crate::distro::Distro::of(&v.template).logo);
                add(
                    format!("  {}{}", if user.next { "→ " } else { "" }, user.name),
                    None,
                    logo,
                );
            }
        }
        if let Some(on) = page.auto {
            let switch = if on { "[●]" } else { "[ ]" };
            add(
                format!("{switch} {}", w.t("kernels.auto")),
                page.editable
                    .then_some(Choice::Send(Action::Auto { on: !on })),
                None,
            );
        }
        if !page.rows.is_empty() {
            add(page.used.clone(), None, None);
            if let Some(clean) = &page.clean
                && page.editable
            {
                add(
                    clean.clone(),
                    Some(Choice::Send(Action::Remove { version: None })),
                    None,
                );
            }
        }
        lines
    }

    pub(super) fn draw_kernels(&mut self, s: &mut Screen<'_>) {
        let page = self.session.kernel_page();
        let end = s.put(2, 2, self.words.t("kernels.title"), BOLD);
        let mut y = 3;
        if self.hints.store().get().films && self.kernels.menu.is_none() && page.foot.is_none() {
            let right = s.put(end + 2, 2, "g ▷", NORMAL);
            s.hit(end + 2, 2, right, Hit::Key(KeyCode::Char('g')));
            if self.kernels.film {
                y = self.scene_card(s, "kernel", 2, y, s.h.saturating_sub(14));
            }
        }
        if let Some(foot) = &page.foot {
            self.kernel_prompt(s, y, s.h, foot);
            return;
        }
        if self.kernels.menu.is_none() {
            for message in [Some(self.words.t("kernels.about")), page.notice]
                .into_iter()
                .flatten()
            {
                for line in wrap(message, s.w - 4) {
                    s.put(2, y, &line, DIM);
                    y += 1;
                }
            }
        }
        let mut rows = Vec::new();
        let mut count = 0usize;
        for line in self.kernel_lines(&page) {
            let choice = line.choice.map(|_| {
                count += 1;
                count - 1
            });
            for (i, text) in wrap(&line.text, s.w.saturating_sub(10).max(1))
                .into_iter()
                .enumerate()
            {
                rows.push((text, choice, line.logo.filter(|_| i == 0)));
            }
        }
        let current = self.kernels.selected.min(count.saturating_sub(1));
        self.kernels.selected = current;
        let selected = rows
            .iter()
            .position(|(_, choice, _)| *choice == Some(current))
            .unwrap_or(0);
        let room = s.h.saturating_sub(y + 1);
        let top = selected
            .saturating_sub(room / 2)
            .min(rows.len().saturating_sub(room));
        for (text, choice, logo) in rows.into_iter().skip(top).take(room) {
            let on = choice == Some(current);
            if on {
                s.put(1, y, "›", BOLD);
            }
            if let Some(index) = choice {
                s.hit(1, y, s.w - 1, Hit::Kernel(index));
            }
            let picture =
                logo.is_some_and(|l| s.picture(3, y, super::pictures::Picture::Tab(l, true)));
            let style = if on {
                super::screen::REVERSE
            } else if choice.is_some() {
                BOLD
            } else {
                NORMAL
            };
            s.put(if picture { 6 } else { 3 }, y, &text, style);
            y += 1;
        }
    }

    pub(super) fn kernel_key(&mut self, key: KeyCode) -> Option<super::Effect> {
        use KeyCode::*;
        let page = self.session.kernel_page();
        if let Some(foot) = page.foot {
            return self
                .kernel_answer(key, &foot)
                .then_some(super::Effect::Redraw);
        }
        match key {
            Up | Down | Home | End | PageUp | PageDown => {
                let count = self
                    .kernel_lines(&page)
                    .iter()
                    .filter(|l| l.choice.is_some())
                    .count();
                self.kernels.selected = super::commands::moved(key, self.kernels.selected, count);
            }
            Enter => return self.select_kernel(self.kernels.selected),
            Esc if self.kernels.menu.is_some() => {
                self.kernels.menu = None;
                self.kernels.selected = 0;
            }
            Char('g') if self.hints.store().get().films => {
                self.kernels.film = !self.kernels.film;
                if !self.kernels.film {
                    self.pause_film();
                }
            }
            Char(' ') if self.kernels.film => self.scene.as_mut()?.toggle_pause(),
            _ => return None,
        }
        Some(super::Effect::Redraw)
    }

    pub(super) fn select_kernel(&mut self, index: usize) -> Option<super::Effect> {
        let page = self.session.kernel_page();
        let choice = self
            .kernel_lines(&page)
            .into_iter()
            .filter_map(|l| l.choice)
            .nth(index)?;
        self.kernels.menu = None;
        self.kernels.selected = 0;
        match choice {
            Choice::Send(action) => self.change_kernel(action),
            Choice::More(version) => self.kernels.menu = Some(version),
            Choice::Close => {}
        }
        Some(super::Effect::Redraw)
    }
}

#[cfg(test)]
mod tests {
    use crate::{mock::Mock, session::Jobs, settings::Store, tui::Tui, words::Words};
    use ratatui::crossterm::event::KeyCode::Char;

    #[test]
    fn a_long_kernel_warning_leaves_a_clean_line_for_each_button() {
        use ratatui::{buffer::Buffer, layout::Rect};
        let tui = Tui::new(
            std::sync::Arc::new(Mock::sample()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let mut buf = Buffer::empty(Rect::new(0, 0, 40, 12));
        let mut screen = super::Screen {
            left: 0,
            w: 40,
            h: 12,
            buf: &mut buf,
            colors: tui.colors,
            pictures: None,
            sample: None,
            cursor: None,
            hits: vec![],
        };
        let foot = super::Foot {
            title: "Restart".into(),
            detail: "X".repeat(180),
            accept: Some("Update now"),
            later: true,
            cancel: true,
            ..Default::default()
        };
        let end = tui.kernel_prompt(&mut screen, 8, 12, &foot);
        assert!(end <= 12);
        for y in [10, 11] {
            assert!((0..40).all(|x| buf[(x, y)].symbol() != "X"));
        }
    }

    #[test]
    fn kernel_sizes_align_in_cells_after_a_wide_badge() {
        use crate::cells::Width;
        let mut tui = Tui::new(
            std::sync::Arc::new(Mock::sample().with_kernels()),
            Jobs::Inline,
            Store::sample(),
            Words::KO,
        );
        let _ = tui.session.refresh();
        let rows = tui.kernel_lines(&tui.session.kernel_page());
        let column = |size: &str| {
            rows.iter()
                .find_map(|row| row.text.split_once(size))
                .unwrap()
                .0
                .width()
        };
        assert_eq!(column("54 MB"), column("53 MB"));
    }

    #[test]
    fn a_kernel_question_from_the_overview_does_not_own_container_keys() {
        let mut tui = Tui::new(
            std::sync::Arc::new(Mock::sample().with_kernels()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = tui.session.refresh();
        tui.sandbox_key(Char('+'));
        assert!(tui.container_kernel_foot().is_none());
    }

    #[test]
    fn the_terminal_can_queue_a_kernel_without_restarting() {
        let mut tui = Tui::new(
            std::sync::Arc::new(Mock::sample().with_kernels()),
            Jobs::Inline,
            Store::sample(),
            Words::EN,
        );
        let _ = tui.session.refresh();
        tui.sandbox_key(Char('+'));
        assert!(
            tui.session
                .kernel_card(tui.session.chosen().unwrap())
                .unwrap()
                .foot
                .is_some()
        );
        tui.sandbox_key(Char('p'));
        assert_eq!(
            tui.session.chosen().unwrap().kernel_next.as_deref(),
            Some("7.3.11")
        );
    }
}
