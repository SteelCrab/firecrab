//! A sandbox has one screen, separate from the steps in each chat.

use super::*;
use crate::ai::{self, ChatId, Step, What, view};
use std::time::{Duration, Instant};

pub(super) fn spinner(ui: &mut Ui, at: Rect) {
    if at.intersect(&ui.p.current_clip()).h == 0. {
        return;
    }
    static START: OnceLock<Instant> = OnceLock::new();
    let mut tick = 0;
    if !crate::settings::reduced_motion() {
        let now = ui.now();
        tick = (now
            .saturating_duration_since(*START.get_or_init(|| now))
            .as_millis()
            / 100)
            % 8;
        ui.repaint_at(now + Duration::from_millis(100));
    }
    for i in 0..8 {
        let angle = std::f32::consts::FRAC_PI_4 * (i + tick) as f32;
        let (y, x) = angle.sin_cos();
        let dot = at.center(2.4, 2.4).translate(x * 5., y * 5.);
        ui.p.rounded(dot, 1.2, ui.theme.muted.with_alpha(0.18 + i as f32 * 0.11));
    }
}

pub(super) fn step_row(
    ui: &mut Ui,
    mut at: Rect,
    chat: &ChatId,
    step: &Step,
    w: Words,
    dark: bool,
    selected: bool,
) -> bool {
    let line = view::line(step, w);
    let row = view::step_row(step, &line, w);
    let id = Id::of(("work-step", chat, &step.id));
    let ink = chat::tone(ui, dark, line.tone);
    if selected || ui.hovered(id) {
        ui.p.rounded(at, 6., ui.theme.hover);
    }
    let clicked = sidebar::hit(ui, id, at, &row.tooltip);
    at = at.pad(4., 0.);
    let mark = at.cut_left(21.).center(15., 15.);
    if step.state.active() {
        spinner(ui, mark);
    } else {
        use view::Icon as Symbol;
        let icon = match line.icon {
            Symbol::Container => Icon::Box,
            Symbol::Image => Icon::Image,
            Symbol::Volume => Icon::Disk,
            Symbol::Network => Icon::Net,
            Symbol::Screen => Icon::Monitor,
            Symbol::Pointer => Icon::AgentPointer,
            Symbol::File | Symbol::Plan => Icon::Doc,
            Symbol::Search => Icon::Search,
            Symbol::Globe => Icon::Globe,
            Symbol::App => Icon::Win,
            Symbol::Question => Icon::Eye,
            Symbol::Tool => Icon::Plug,
            Symbol::Terminal => Icon::Prompt,
        };
        ui.p.icon(
            icon.id(),
            mark,
            if matches!(step.state, ai::StepState::Done | ai::StepState::Unknown) {
                ui.theme.muted
            } else {
                ink
            },
        );
    }
    let style = ui.style().with_size(12.);
    if selected {
        ui.p.icon(
            Icon::Up.id(),
            at.cut_right(18.).center(14., 14.),
            ui.theme.muted,
        );
    }
    if !row.status.is_empty() {
        let width = (ui.text(&row.status, style).width.ceil() + 3.).min(at.w * 0.45);
        let color = if matches!(step.state, ai::StepState::Failed | ai::StepState::Refused) {
            ink
        } else {
            ui.theme.muted
        };
        ui.label(at.cut_right(width), &row.status, style, color);
        at.cut_right(4.);
    }
    let title = if row.command {
        style.mono()
    } else {
        style.weight(500)
    };
    let spare = if row.detail.is_empty() {
        0.
    } else {
        (ui.text(&row.detail, style).width + 8.).min(at.w * 0.5)
    };
    let label = cut(ui, &row.title, at.w - spare, title);
    let width = (ui.text(&label, title).width.ceil() + 2.).min(at.w);
    ui.label(at.cut_left(width), &label, title, ui.theme.ink);
    if !row.detail.is_empty() {
        at.cut_left(5.);
        let text = cut(ui, &row.detail, at.w, style);
        ui.label(at, &text, style, ui.theme.muted);
    }
    clicked
}

impl Desktop {
    pub(super) fn touched(&self, vm: &str, part: Section, name: Option<&str>) -> Option<String> {
        let d = self.session.ai.as_ref()?;
        d.chats(vm)
            .iter()
            .filter(|h| h.phase.running())
            .find_map(|h| {
                let shown = d.shown(&h.chat)?;
                let target = match shown.touching.as_ref()? {
                    What::Container {
                        kind: ai::ContainerKind::Container,
                        name,
                        ..
                    } if part == Section::Containers => name,
                    What::Container {
                        kind: ai::ContainerKind::Image,
                        name,
                        ..
                    } if part == Section::Images => name,
                    What::App { id } if part == Section::Apps => id,
                    _ => return None,
                };
                name.is_none_or(|n| n == target)
                    .then(|| view::row(h, Some(shown), self.words).line)
            })
    }

    pub(super) fn work_open(&self) -> bool {
        self.nav.page() == &Page::Sandbox
            && self
                .session
                .chosen()
                .is_some_and(|vm| self.chats.rooms.get(&vm.id).is_some_and(|r| r.work))
    }

    pub(super) fn show_work(&mut self, vm: &str) {
        let chat = self.selected_chat(vm).map(|h| h.chat.clone());
        if let Some(id) = &chat {
            self.tell(|d| d.open(vm, id));
        }
        let room = self.chats.rooms.entry(vm.into()).or_default();
        room.selected = chat;
        room.work = true;
        room.watch = None;
    }

    fn work_screen(
        &mut self,
        ui: &mut Ui,
        vm: &Vm,
        head: Option<&ai::Head>,
        bar: Rect,
        r: &mut Rect,
    ) {
        if self.hidden || self.quitting || self.dialog.is_some() || self.chats.covered {
            return;
        }
        let style = (self.words, self.dark(ui));
        self.cache_icons(&vm.id);
        let Some(desk) = self.session.ai.as_mut() else {
            if let Some(reason) = &self.chats.lack {
                look::paragraph(
                    ui,
                    (r.x, r.y),
                    r.w,
                    &reason.message(self.words),
                    ui.style(),
                    ui.theme.muted,
                );
            }
            return;
        };
        let icons = &self.guest.icons;
        let apps: Vec<_> = (self.session.inside.apps(&vm.id).known())
            .unwrap_or_default()
            .iter()
            .map(|app| live::App {
                id: &app.id,
                name: &app.name,
                icon: app.icon.as_ref().and_then(|key| *icons.get(key)?),
            })
            .collect();
        let live = &mut self.chats.screen;
        live.draw(ui, desk, ((&vm.id, head), &apps), bar, r, style);
        if std::mem::take(&mut live.stop_chat)
            && let Some(head) = head
        {
            self.tell(|desk| desk.stop(&head.chat));
            return;
        }
        if std::mem::take(&mut live.images) {
            self.nav.manage("image");
            ui.repaint();
        }
        if std::mem::take(&mut live.repair) {
            self.chats.repair = self
                .session
                .inside
                .plan(&vm.id, crate::guest::apps::Act::Repair);
        }
    }

    pub(super) fn work_page(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) {
        if vm.state != VmState::Running {
            self.no_terminal(ui, area, vm);
            return;
        }
        let head = self.selected_chat(&vm.id).cloned();
        let mut r = area.pad(13., 7.);
        let bar = r.cut_top(28.);
        r.cut_top(8.);
        self.work_screen(ui, vm, head.as_ref(), bar, &mut r);
    }
}
