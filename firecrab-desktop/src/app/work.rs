//! The current step follows the agent until a person selects a view or an older step.

use super::*;
use crate::ai::{self, ChatId, Holder, Step, What, view};
use crate::guest::podbag::{Container, State};
use chat::choices;
use podbag_ui::widgets::logs::{LogView, log_view};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Activity {
    pub selected: Option<String>,
    filter: Option<View>,
    scroll: ScrollState,
    files: ScrollState,
    output: LogView,
    source: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Screen,
    Commands,
    Files,
    Containers,
}

fn section(what: &What) -> View {
    match what {
        What::Screen(_) => View::Screen,
        What::Container { .. } => View::Containers,
        What::Files(_) => View::Files,
        _ => View::Commands,
    }
}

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
    let id = Id::of(("work-step", chat, &step.id));
    let active = step.state.active();
    let ink = chat::tone(ui, dark, line.tone);
    if selected || active || ui.hovered(id) {
        ui.p.rounded(
            at,
            7.,
            if active {
                ink.with_alpha(0.08)
            } else {
                ui.theme.sunken
            },
        );
    }
    let click = sidebar::hit(ui, id, at, &line.label);
    at = at.pad(8., 0.);
    let icon = match section(&step.what) {
        View::Containers => Icon::Box,
        View::Screen => Icon::Monitor,
        View::Files => Icon::Doc,
        _ => Icon::Prompt,
    };
    ui.p.icon(icon.id(), at.cut_left(22.).center(15., 15.), ink);
    at.cut_left(4.);
    let detail = match step.state {
        ai::StepState::Refused => w.t("ai.work.refused").into(),
        ai::StepState::Unknown => w.t("ai.work.unknown").into(),
        ai::StepState::Failed => "×".into(),
        ai::StepState::Running | ai::StepState::Waiting => String::new(),
        ai::StepState::Done if line.plus + line.minus > 0 => {
            format!("+{}  −{}", line.plus, line.minus)
        }
        ai::StepState::Done => line.took.unwrap_or_else(|| "✓".into()),
    };
    let style = ui.style().with_size(12.);
    if active {
        spinner(ui, at.cut_right(18.));
    } else {
        let width = (ui.text(&detail, style).width.ceil() + 3.).min(at.w * 0.4);
        ui.label(at.cut_right(width), &detail, style, ui.theme.muted);
    }
    ui.label(
        at,
        &line.label,
        ui.style().weight(500),
        if active { ink } else { ui.theme.ink },
    );
    click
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

    pub(super) fn work_containers(&self) -> bool {
        let Some(d) = self.session.ai.as_ref() else {
            return false;
        };
        self.session
            .chosen()
            .and_then(|vm| self.selected_chat(&vm.id))
            .and_then(|h| d.shown(&h.chat))
            .is_some_and(|shown| {
                shown.items.iter().rev().any(|i| {
                    matches!(
                        i,
                        ai::Item::Step(Step {
                            what: What::Container {
                                kind: ai::ContainerKind::Container,
                                ..
                            },
                            ..
                        })
                    )
                })
            })
    }

    pub(super) fn work_open(&self) -> bool {
        self.nav.page() == &Page::Sandbox
            && self.session.chosen().is_some_and(|vm| {
                self.chats.rooms.get(&vm.id).is_some_and(|r| r.work)
                    && (vm.state == VmState::Running || self.selected_chat(&vm.id).is_some())
            })
    }

    pub(super) fn show_work(&mut self, vm: &str) {
        let chat = self.selected_chat(vm).map(|h| h.chat.clone());
        if let Some(id) = &chat {
            self.tell(|d| d.open(vm, id));
        }
        let room = self.chats.rooms.entry(vm.into()).or_default();
        room.selected = chat;
        room.work = true;
    }

    fn work_screen(
        &mut self,
        ui: &mut Ui,
        vm: &Vm,
        head: Option<&ai::Head>,
        bar: Rect,
        r: &mut Rect,
    ) -> bool {
        if self.hidden || self.quitting || self.dialog.is_some() || self.chats.covered {
            return false;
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
            return false;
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
        true
    }

    fn invitation(&mut self, ui: &mut Ui, vm: &str, mut r: Rect) {
        let label = self.words.t("ai.new_chat");
        let text = self.words.t("ai.work.start");
        let width = look::button_width(ui, label);
        let style = ui.style().with_size(12.5).line_height(18.);
        let narrow = ui.text(text, style).width + width + 12. > r.w;
        let mut at = r.cut_top(34.);
        let button = if narrow {
            let h = look::paragraph(ui, (at.x, at.y + 4.), at.w, text, style, ui.theme.muted);
            Rect::new(at.x, at.y + h + 10., width, 28.)
        } else {
            let button = at.cut_right(width).center_v(28.);
            ui.label(at, text, style, ui.theme.muted);
            button
        };
        if look::button(ui, Id::of("work-new-chat"), button, label, Kind::Soft, true) {
            self.open_chat(ui, vm, None);
        }
    }

    pub(super) fn work_page(&mut self, ui: &mut Ui, area: Rect, vm: &Vm) {
        let Some(h) = self.selected_chat(&vm.id).cloned() else {
            let mut r = area.pad(13., 7.);
            let bar = r.cut_top(34.);
            r.cut_top(8.);
            if self.work_screen(ui, vm, None, bar, &mut r) {
                self.invitation(ui, &vm.id, r);
            }
            return;
        };
        let Some(shown) = self.session.ai.as_ref().and_then(|d| d.shown(&h.chat)) else {
            return;
        };
        let w = self.words;
        let dark = self.dark(ui);
        let t = ui.theme;
        let room = self.chats.rooms.entry(vm.id.clone()).or_default();
        let activity = &mut room.activity;
        let mut r = area.pad(13., 7.);
        let mut bar = r.cut_top(34.);
        let steps = shown.items.iter().rev().filter_map(|i| match i {
            ai::Item::Step(s) => Some(s),
            _ => None,
        });
        let chosen = activity
            .selected
            .as_ref()
            .and_then(|id| steps.clone().find(|s| &s.id == id));
        let latest = steps.clone().next();
        let allowed = vm.state == VmState::Running
            && self
                .session
                .ai
                .as_ref()
                .is_some_and(|d| d.rights(&vm.id)[ai::Reach::Screen] != ai::Rule::Block);
        let active = chosen
            .map(|s| section(&s.what))
            .or(activity.filter)
            .or_else(|| shown.touching.as_ref().map(section))
            .or_else(|| latest.map(|s| section(&s.what)))
            .filter(|v| *v != View::Screen || allowed)
            .unwrap_or(View::Commands);
        if (activity.selected.is_some() || activity.filter.is_some())
            && chat::right(
                ui,
                &mut bar,
                Id::of("work-live"),
                w.t("ai.work.live"),
                Kind::Quiet,
                true,
            )
        {
            activity.selected = None;
            activity.filter = None;
            activity.scroll.to_top();
            ui.repaint();
        }
        let views = [View::Screen, View::Commands, View::Files, View::Containers];
        let parts = [
            ("scene.all.screen", Icon::Monitor),
            ("scene.ctl.command", Icon::Prompt),
            ("scene.ctl.file", Icon::Doc),
            ("scene.ctl.container", Icon::Box),
        ]
        .map(|(key, icon)| (Id::of(("work-view", key)), w.t(key), Some(icon)));
        let start = usize::from(!allowed);
        let parts = &parts[start..];
        let views = &views[start..];
        let on = views.iter().position(|v| *v == active);
        let width = choices::width(ui, parts, on).min(bar.w);
        if let Some(i) = choices::segments(
            ui,
            bar.cut_left(width).center_v(28.),
            parts,
            on,
            choices::Mode::Bar,
        ) {
            if active != View::Screen && views[i] == View::Screen && !ui.focus_visible() {
                self.chats.screen.focus_vm = Some(vm.id.clone());
            }
            activity.filter = Some(views[i]);
            activity.selected = None;
            activity.scroll.to_top();
            ui.repaint();
        }
        r.cut_top(8.);
        if active == View::Screen {
            if self.work_screen(ui, vm, Some(&h), bar, &mut r)
                && let Some(shown) = self.session.ai.as_ref().and_then(|d| d.shown(&h.chat))
                && let Some(room) = self.chats.rooms.get_mut(&vm.id)
            {
                room.activity.steps(ui, r, &h.chat, shown, w, dark);
            }
            return;
        }
        let step = chosen.or_else(|| steps.clone().find(|s| section(&s.what) == active));
        let screen = r.cut_top((r.h * 0.56).clamp(96., 360.));
        let rows = self
            .session
            .inside
            .containers(&vm.id)
            .known()
            .unwrap_or_default();
        activity.paint_step(ui, screen, step, rows, w, dark);
        let (text, button) = view::holder(shown, h.provider, w);
        let style = ui.style().weight(500);
        let controls = shown.holder != Holder::Nobody && shown.following.is_none();
        let buttons = if controls {
            look::button_width(ui, button) + look::button_width(ui, w.t("ai.stop")) + 10.
        } else {
            0.
        };
        let height =
            ui.p.layout_wrapped(&text, style, r.w - buttons - 14.)
                .height;
        let mut holder = r.cut_top((height + 10.).max(43.));
        let mut do_hold = false;
        let mut stop = false;
        if controls {
            do_hold = chat::right(
                ui,
                &mut holder,
                Id::of(("hold", &h.chat, shown.holder as u8)),
                button,
                Kind::Soft,
                true,
            );
            stop = chat::right(
                ui,
                &mut holder,
                Id::of(("work-stop", &h.chat)),
                w.t("ai.stop"),
                Kind::Quiet,
                true,
            );
        }
        let mine = shown.holder == Holder::Person;
        if !text.is_empty() {
            ui.p.rounded(
                holder.cut_left(6.).center_v(6.),
                3.,
                if mine {
                    t.green
                } else if h.asks > 0 {
                    t.amber
                } else {
                    chat::coral(dark)
                },
            );
            holder.cut_left(8.);
            ui.paragraph(
                holder.x,
                holder.y + (holder.h - height) / 2.,
                holder.w,
                &text,
                style,
                t.ink,
            );
        }
        if step.is_some() {
            activity.steps(ui, r, &h.chat, shown, w, dark);
        }
        if do_hold {
            self.tell(|d| {
                if mine {
                    d.give(&h.chat)
                } else {
                    d.take(&h.chat)
                }
            });
        } else if stop {
            self.tell(|d| d.stop(&h.chat));
        }
    }
}

impl Activity {
    fn steps(
        &mut self,
        ui: &mut Ui,
        mut r: Rect,
        chat: &ChatId,
        shown: &ai::Shown,
        w: Words,
        dark: bool,
    ) {
        let t = ui.theme;
        ui.p.fill(r.cut_top(1.), t.line);
        if self.selected.is_some() {
            ui.label(
                r.cut_top(24.),
                w.t("ai.work.history"),
                ui.style().with_size(11.5),
                t.muted,
            );
        }
        scroll_view(
            ui,
            Id::of(("steps", chat)),
            r,
            &mut self.scroll,
            |ui, mut row| {
                let start = row.y;
                row.y += 5.;
                for s in shown.items.iter().rev().filter_map(|item| {
                    if let ai::Item::Step(s) = item {
                        Some(s)
                    } else {
                        None
                    }
                }) {
                    let at = row.with_h(35.);
                    if at.bottom() >= r.y
                        && at.y <= r.bottom()
                        && step_row(
                            ui,
                            at,
                            chat,
                            s,
                            w,
                            dark,
                            self.selected.as_ref() == Some(&s.id),
                        )
                    {
                        self.selected = Some(s.id.clone());
                        ui.repaint();
                    }
                    row.y += 36.;
                }
                row.y - start + 8.
            },
        );
    }
    fn paint_step(
        &mut self,
        ui: &mut Ui,
        mut area: Rect,
        step: Option<&Step>,
        rows: &[Container],
        w: Words,
        dark: bool,
    ) {
        let t = look::screen(dark);
        let edge = if step.is_some_and(|s| s.state.active()) {
            chat::coral(dark)
        } else {
            t.line
        };
        ui.p.bordered(area, 10., t.page, 1.6, edge);
        let Some(step) = step else {
            ui.label(area.pad(14., 0.), w.t("ai.work.empty"), ui.style(), t.muted);
            return;
        };
        let line = view::line(step, w);
        let mut top = area.cut_top(36.).pad(13., 0.);
        if let Some(time) = line.took {
            let width = ui.text(&time, ui.style()).width.ceil() + 2.;
            ui.label(top.cut_right(width), &time, ui.style(), t.muted);
        }
        ui.label(top, &line.label, ui.style().weight(600), t.ink);
        ui.p.fill(area.cut_top(1.), t.line);
        let old = std::mem::replace(&mut ui.theme, t);
        ui.theme.surface = t.page;
        ui.theme.line = t.page;
        if let What::Container {
            kind: ai::ContainerKind::Container,
            name,
            ..
        } = &step.what
            && let Some(c) = rows.iter().find(|c| c.name == *name || c.id == *name)
        {
            let mut tile = area
                .pad(13., 6.)
                .center((area.w - 26.).min(350.), (area.h - 12.).min(92.));
            ui.p.bordered(tile, 8., t.sunken, 1., t.line);
            tile = tile.pad(10., 0.);
            images::logo(ui, tile.cut_left(42.).center(30., 30.), &c.image, true);
            tile.cut_left(6.);
            let mut first = tile.cut_top(tile.h * 0.5);
            let state = w.t(containers::state_key(c));
            let width = ui.text(state, ui.style()).width + 16.;
            let mut status = first.cut_right(width);
            let ink = if c.state == State::Running {
                t.green
            } else {
                t.muted
            };
            ui.p.rounded(status.cut_left(14.).center(6., 6.), 3., ink);
            ui.label(status, state, ui.style(), ink);
            ui.label(first, name, ui.style().weight(600), t.ink);
            if let Some(p) = c.ports.iter().flatten().next() {
                let port = format!(":{} → :{}", p.outside, p.inside);
                let style = ui.style().mono().with_size(11.5);
                let width = ui.text(&port, style).width + 3.;
                if tile.w - width > 104. {
                    ui.label(tile.cut_right(width), &port, style, t.muted);
                }
            }
            ui.label(tile, &c.image, ui.style().with_size(12.), t.muted);
        } else if let What::Files(files) = &step.what {
            scroll_view(
                ui,
                Id::of(("work-files", &step.id)),
                area,
                &mut self.files,
                |ui, mut r| {
                    let start = r.y;
                    let style = ui.style().mono().with_size(12.);
                    for change in files {
                        let file = view::file(change);
                        ui.label(
                            r.with_h(32.).pad(12., 0.),
                            &file.name,
                            style.weight(600),
                            t.ink,
                        );
                        r.y += 32.;
                        for (i, l) in file.lines.iter().enumerate() {
                            let mut row = r.with_h(21.).pad(3., 0.);
                            r.y += 21.;
                            if row.bottom() < area.y || row.y > area.bottom() {
                                continue;
                            }
                            let ink = match l.kind {
                                view::DiffKind::Added => t.green,
                                view::DiffKind::Removed => t.red,
                                _ => t.ink,
                            };
                            if ink != t.ink {
                                ui.p.fill(row, ink.with_alpha(0.12));
                            }
                            let number = l.new.or(l.old).map(|n| n.to_string()).unwrap_or_default();
                            ui.label(row.cut_left(46.).pad(9., 0.), &number, style, t.muted);
                            selectable_line(
                                ui,
                                Id::of((&step.id, &file.name, i)),
                                row,
                                &l.text,
                                style,
                                ink,
                            );
                        }
                        if file.cut {
                            ui.label(r.with_h(24.), w.t("ai.cut"), style, t.muted);
                            r.y += 24.;
                        }
                    }
                    r.y - start + 6.
                },
            );
        } else {
            let mut lines = Vec::new();
            if let Some(mono) = line.mono {
                lines.extend(mono.split('\n').map(str::to_owned));
            }
            if let What::Container { name, .. } = &step.what {
                lines.push(view::detail(name));
            }
            if step.output.cut > 0 {
                lines.push(w.t("ai.cut").into());
            }
            lines.extend(step.output.text.lines().map(view::detail));
            if self.source.as_ref() != Some(&step.id) || !lines.starts_with(&self.output.lines) {
                self.output.clear();
                self.output.follow = true;
                self.source = Some(step.id.clone());
            }
            if self.output.lines.len() < lines.len() {
                self.output
                    .push(lines.into_iter().skip(self.output.lines.len()));
            }
            log_view(
                ui,
                Id::of(("work-log", &step.id)),
                area.pad(6., 5.),
                &mut self.output,
                "",
            );
        }
        ui.theme = old;
    }
}
