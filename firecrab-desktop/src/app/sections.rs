use super::*;
use crate::look::grid::Caption;
use crate::nav::{Shelf, Tab};
use crate::session::inside::{Look, What};

impl Desktop {
    pub(super) fn paint_page(&mut self, ui: &mut Ui, mut area: Rect) {
        let mut head = area.with_h(TABS);
        ui.p.hitbox(head, TITLEBAR, CursorIcon::Default);
        if area.y == 0.
            && let WindowFrame::Client { maximized } = ui.p.window_frame()
        {
            self.paint_caption(ui, head.cut_right(CAPTION * 3.), maximized);
        }
        if !matches!(self.nav.page(), Page::Manage(_))
            && let Some(card) = self.commands.film.as_mut()
        {
            card.leave(&self.preferences);
        }
        if (!matches!(self.nav.page(), Page::Command { .. })
            || self.hidden
            || self.dialog.is_some()
            || self.quitting)
            && let Some(player) = &mut self.commands.player
        {
            player.pause();
        }
        if !matches!(self.nav.page(), Page::Containers(_))
            && let Some(card) = &mut self.guest.containers
        {
            card.leave(&self.preferences);
        }
        if !matches!(self.nav.page(), Page::Apps(_))
            && let Some(card) = &mut self.guest.apps
        {
            card.leave(&self.preferences);
        }
        let page = self.agent_page();
        let pages = &mut self.chats.pages;
        for (key, slot) in [
            ("ai.all", &mut pages.all),
            ("ai.accounts", &mut pages.accounts),
            ("ai.scope", &mut pages.scope),
            ("ai.new_chat", &mut pages.new),
        ] {
            if page != Some(key)
                && let Some(card) = slot
            {
                card.leave(&self.preferences);
            }
        }
        let working = self.work_open();
        let section = self
            .session
            .chosen()
            .map_or(Section::Overview, |vm| self.nav.section(&vm.id));
        let what = match self.nav.page() {
            Page::Containers(tab) => Some(What::Podbag(*tab)),
            Page::Apps(shelf) => Some(What::Apps(*shelf)),
            // The screen offers the installed apps.
            Page::Sandbox if working => Some(What::Apps(Shelf::Installed)),
            Page::Sandbox if !working => match section {
                Section::Overview | Section::Terminal => None,
                Section::Containers => Some(What::Podbag(Tab::Containers)),
                Section::Images => Some(What::Podbag(Tab::Images)),
                Section::Apps => Some(What::Apps(Shelf::Installed)),
            },
            _ => None,
        };
        if self
            .nav
            .filter()
            .is_some_and(|id| self.session.vm(id).is_none())
        {
            self.nav.narrow_to(None);
        }
        let chosen = self.session.chosen().cloned();
        let target = if self.nav.page() == &Page::Sandbox {
            chosen.as_ref().map(|vm| vm.id.as_str())
        } else {
            self.nav.filter()
        };
        let vms: Vec<_> = self
            .session
            .snapshot()
            .filter(|_| what.is_some())
            .into_iter()
            .flat_map(|s| &s.vms)
            .filter(|vm| target.is_none_or(|id| vm.id == id))
            .cloned()
            .collect();
        let mut looks: Vec<_> = vms
            .iter()
            .filter_map(|vm| {
                Some(Look {
                    vm: &vm.id,
                    what: what?,
                })
            })
            .collect();
        if let Some(vm) = &chosen
            && self.chat_container(&vm.id)
            && !looks
                .iter()
                .any(|l| matches!(l.what, What::Podbag(Tab::Containers)))
        {
            looks.push(Look {
                vm: &vm.id,
                what: What::Podbag(Tab::Containers),
            });
        }
        if self.hidden || self.quitting || self.dialog.is_some() {
            self.session.inside.pause(ui.now());
        } else if working && self.nav.page() == &Page::Sandbox {
            self.session.inside.observe(ui.now(), &looks);
        } else {
            self.session.inside.frame(ui.now(), &looks);
        }
        if matches!(self.nav.page(), Page::Manage(key) if key == "ssh") {
            self.ssh_page(ui, area);
            return;
        }
        if let Some(card) = &mut self.ssh.film {
            card.leave(&self.preferences);
        }
        if let Some(key) = self.agent_page() {
            self.paint_agents(ui, area, key);
            return;
        }
        match self.nav.page() {
            Page::Search | Page::Manage(_) | Page::Command { .. } => {
                area.cut_top(
                    if area.y == 0. && matches!(ui.p.window_frame(), WindowFrame::Client { .. }) {
                        TABS
                    } else {
                        12.
                    },
                );
                self.paint_commands(ui, area);
            }
            Page::Sandbox => {
                area.cut_top(TABS);
                if let Some(vm) = &chosen {
                    self.sandbox_title(ui, head, vm);
                    self.sections(ui, &mut area, vm, section);
                }
                if working && let Some(vm) = &chosen {
                    self.work_page(ui, area, vm);
                } else if section == Section::Overview {
                    self.paint_tip(ui, &mut area);
                    self.paint_main(ui, area);
                } else if section == Section::Terminal
                    && let Some(vm) = &chosen
                {
                    self.terminal_page(ui, area, vm);
                } else if let Some(what) = what {
                    self.guest_page(ui, area, &vms, what, false);
                }
            }
            _ => {
                if let Some(what) = what {
                    self.guest_page(ui, area, &vms, what, true);
                }
            }
        }
    }

    fn sandbox_title(&mut self, ui: &mut Ui, mut head: Rect, vm: &Vm) {
        let t = ui.theme;
        let dark = self.dark(ui);
        head.cut_right(INSET);
        let text = self.words.t("ai.chat");
        let width = look::button_width(ui, text);
        if look::button(
            ui,
            Id::of("chat-toggle"),
            head.cut_right(width).center_v(27.),
            text,
            Kind::Soft,
            true,
        ) {
            self.toggle_chat(ui);
        }
        if self.work_open() {
            head.cut_right(8.);
            let free = !self.session.is_busy(&vm.id)
                && !self.session.opening(&vm.id)
                && !vm.state.moving();
            let can = free && (vm.state == VmState::Running || vm.state.can_start());
            let title = self.words.of(if vm.state.can_start() {
                label::ON_AND_TERMINAL
            } else {
                label::TERMINAL
            });
            let id = Id::of("terminal");
            let width = look::button_width(ui, title);
            let clicked = if head.w - width >= 222. {
                look::button(
                    ui,
                    id,
                    head.cut_right(width).center_v(27.),
                    title,
                    Kind::Soft,
                    can,
                )
            } else {
                look::icon_button(
                    ui,
                    id,
                    head.cut_right(30.).center_v(28.),
                    Icon::Prompt,
                    title,
                    false,
                    can,
                )
            };
            if clicked {
                ui.focus(None);
                self.show_terminal(&vm.id, true);
            }
        }
        head.cut_left(INSET);
        self.sandbox_logo(ui, head.cut_left(17.).center_v(17.), vm);
        head.cut_left(9.);
        let style = ui.style().with_size(14.).weight(600);
        let progress = self.session.progress(vm);
        if progress.is_some() {
            ui.repaint_at(ui.now() + std::time::Duration::from_secs(1));
        }
        let state = progress.as_deref().unwrap_or_else(|| self.short_state(vm));
        let small = ui.style().with_size(12.5);
        let dot = vm.state == VmState::Running && !self.session.is_busy(&vm.id);
        let overview = !self.work_open() && self.nav.section(&vm.id) == Section::Overview;
        let moving = progress.is_some() || vm.state.moving();
        let state = if overview && moving { "" } else { state };
        let power = if overview || moving {
            0.
        } else {
            look::button_width(ui, self.power_label(vm))
        };
        let reserve = power + 19. + if dot { 12. } else { 0. };
        let state_width =
            (ui.text(state, small).width.ceil() + 1.).min((head.w - reserve - 24.).max(0.));
        let name = cut(ui, &vm.name, head.w - reserve - state_width, style);
        let width = ui.text(&name, style).width.ceil() + 1.;
        let at = head.cut_left(width);
        ui.caption(at, &name, style, t.ink);
        if name != vm.name {
            ui.tooltip(Id::of(("section-name", &vm.id)), at, &vm.name);
        }
        head.cut_left(9.);
        if dot {
            sidebar::dot(ui, head.cut_left(6.), dark);
            head.cut_left(6.);
        }
        ui.caption(head.cut_left(state_width), state, small, t.muted);
        head.cut_left(9.);
        if power > 0. {
            self.power_button(
                ui,
                vm,
                Id::of("title-power"),
                head.cut_left(power).center_v(27.),
            );
        }
    }

    fn sections(&mut self, ui: &mut Ui, area: &mut Rect, vm: &Vm, current: Section) {
        let t = ui.theme;
        let compact = area.w < 430.;
        let gap = if compact { 10. } else { 22. };
        let inset = if compact { 13. } else { INSET };
        let mut line = area.cut_top(40.);
        let mut row = line.inset(inset, 0., inset, 1.);
        let working = self.work_open();
        let pages = &self.session.inside;
        let tabs = [
            (Section::Overview, "sidebar.overview", None),
            (
                Section::Terminal,
                "group.terminal.name",
                self.terminal_count(&vm.id),
            ),
            (
                Section::Containers,
                "sidebar.containers",
                pages.containers(&vm.id).known().map(<[_]>::len),
            ),
            (
                Section::Images,
                "group.image.name",
                pages.images(&vm.id).known().map(<[_]>::len),
            ),
            (
                Section::Apps,
                "sidebar.apps",
                pages.apps(&vm.id).known().map(<[_]>::len),
            ),
        ];
        let work = self.words.t("ai.work");
        let work_width = tab_width(ui, work, None, working).0;
        let mut widths = work_width;
        let mut sizes = tabs.map(|(section, key, count)| {
            let count = tab_count(count, section != Section::Overview);
            let selected = !working && current == section;
            let (label, total) = tab_width(ui, self.words.t(key), count.as_deref(), selected);
            widths += total;
            (label, total - label)
        });
        // Shrink the gaps first, then drop counts from the end before wrapping.
        let spaces = tabs.len() as f32;
        for (_, count) in sizes.iter_mut().rev() {
            if widths + spaces * 4. <= row.w {
                break;
            }
            widths -= *count;
            *count = 0.;
        }
        // More than one line leaves room for clear spaces again.
        let gap = if widths + spaces * 4. > row.w {
            10.
        } else {
            ((row.w - widths) / spaces).floor().clamp(4., gap)
        };
        let first = row.cut_left(work_width);
        row.cut_left(gap);
        let slots = sizes.map(|(label, count)| {
            let width = label + count;
            if width > row.w {
                line = area.cut_top(32.);
                row = line.inset(inset, 0., inset, 1.);
            }
            let slot = row.cut_left(width);
            row.cut_left(gap);
            (slot, label, count > 0.)
        });
        ui.p.fill(line.cut_bottom(1.), t.line);
        if section_tab(ui, first, Id::of("work"), work, None, working, work_width) {
            if !working && ui.released(Id::of("work")) {
                self.chats.screen.focus_vm = Some(vm.id.clone());
            }
            self.show_work(&vm.id);
            ui.repaint();
        }
        for ((section, key, count), (slot, width, room)) in tabs.into_iter().zip(slots) {
            let id = Id::of(("section", section));
            let text = self.words.t(key);
            let count = tab_count(count, room);
            let selected = !working && current == section;
            if self.touched(&vm.id, section, None).is_some() {
                ui.p.rounded(
                    Rect::new(slot.x - 8., slot.center_v(7.).y, 5., 5.),
                    2.5,
                    chat::coral(self.dark(ui)),
                );
            }
            if section_tab(ui, slot, id, text, count.as_deref(), selected, width) {
                let room = self.chats.rooms.entry(vm.id.clone()).or_default();
                room.watch = None;
                room.work = false;
                if section == Section::Terminal && (current != section || working) {
                    self.show_terminal(&vm.id, false);
                }
                self.nav.show(&vm.id, section);
                self.main.to_top();
                ui.repaint();
            }
        }
        if !matches!(current, Section::Overview | Section::Terminal) && !working {
            if row.w < 140. {
                row = area.cut_top(36.).pad(INSET, 0.);
            }
            self.sandbox_actions(ui, row, vm);
        }
    }
}

pub(super) fn tab(
    ui: &mut Ui,
    row: &mut Rect,
    id: Id,
    text: &str,
    count: Option<&str>,
    selected: bool,
) -> bool {
    let (width, total) = tab_width(ui, text, count, selected);
    let count = count.filter(|_| total <= row.w);
    let slot = row.cut_left(if count.is_some() { total } else { width });
    row.cut_left(22.);
    section_tab(ui, slot, id, text, count, selected, width)
}

/// An empty count reserves a digit while the sandbox is being read.
pub(super) fn tab_count(count: Option<usize>, room: bool) -> Option<String> {
    room.then(|| count.map(|n| n.to_string()).unwrap_or_default())
}

/// The width of the name of a tab, and the width with its count.
pub(super) fn tab_width(
    ui: &mut Ui,
    text: &str,
    count: Option<&str>,
    selected: bool,
) -> (f32, f32) {
    let style = ui.style().weight(if selected { 600 } else { 400 });
    let small = ui.style().with_size(11.5);
    let width = ui.text(&look::isolate(text), style).width.ceil() + 1.;
    let count = count.map_or(0., |text| {
        let number = if text.len() <= 1 { "0" } else { text };
        ui.text(number, small).width.ceil() + 7.
    });
    (width, width + count)
}

fn section_tab(
    ui: &mut Ui,
    slot: Rect,
    id: Id,
    text: &str,
    count: Option<&str>,
    selected: bool,
    width: f32,
) -> bool {
    let t = ui.theme;
    let style = ui.style().weight(if selected { 600 } else { 400 });
    let small = ui.style().with_size(11.5);
    // Keep the next tab in place without underlining an empty count.
    let count = count.filter(|n| !n.is_empty());
    let mut at = if count.is_some() {
        slot
    } else {
        slot.with_w(width.min(slot.w))
    };
    if selected {
        ui.p.fill(at.with_h(2.).translate(0., at.h - 1.), t.ink);
    }
    let clicked = sidebar::press(ui, id, at);
    let ink = if selected || ui.hovered(id) {
        t.ink
    } else {
        t.muted
    };
    ui.caption(at.cut_left(width), text, style, ink);
    if let Some(n) = count {
        at.cut_left(6.);
        ui.caption(at, n, small, t.muted);
    }
    clicked
}
