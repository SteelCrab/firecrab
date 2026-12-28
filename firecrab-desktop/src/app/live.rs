//! A screen is watched only while its work view is visible.
mod device;
mod keys;
mod pointer;
mod sheet;
mod status;
mod strip;
#[cfg(test)]
mod tests;

use super::*;
use crate::ai::{
    self, Desk, Head, Holder, Reach, Rule,
    screen::{self, Need, Picture, Screens, View},
    view,
};
use crate::look::grid::Caption;
use device::Device;
use std::time::{Duration, Instant};
pub(super) use strip::App;

const FRAME: Duration = Duration::from_nanos(16_666_667);

fn frame_id(vm: &str) -> Id {
    Id::of(("screen", vm))
}

fn enter(ui: &mut Ui, id: Id) -> bool {
    if !ui.has_focus(id) {
        return false;
    }
    let pressed = ui
        .keys()
        .find(|(_, k)| k.is(NamedKey::Enter) && k.plain())
        .map(|(i, k)| (i, k.repeat));
    let Some((i, repeat)) = pressed else {
        return false;
    };
    ui.consume_key(i);
    !repeat
}

struct Control {
    provider: Option<ai::Provider>,
    color: podbag_ui::Color,
}

#[derive(Default)]
pub(super) struct Screen {
    vm: String,
    watched: bool,
    last_frame: Option<Instant>,
    painted: bool,
    hidden: bool,
    unfocused: bool,
    device: Device,
    pointer: pointer::Arrow,
    agent: Option<ai::Provider>,
    pages: std::collections::HashMap<String, sheet::Sheet>,
    pub stop_chat: bool,
    sheet: sheet::Sheet,
    problem: Option<(Text, Instant)>,
    details: bool,
    diagnostic: ScrollState,
    still: bool,
    strip: super::chips::Strip,
    menu: MenuState,
    #[cfg(test)]
    sample: Option<(screen::Windows, Holder)>,
    pub focus_vm: Option<String>,
    pub repair: bool,
    pub images: bool,
}

impl Screen {
    pub fn focused(&self, ui: &Ui) -> bool {
        !self.unfocused && ui.has_focus(frame_id(&self.vm))
    }

    pub fn editing(&self, ui: &Ui) -> bool {
        let id = frame_id(&self.vm);
        self.watched && (self.sheet.open || ui.has_focus(id.with("empty-url")))
    }

    pub fn show_picture(&mut self, vm: &str, target: Option<screen::WindowTarget>) {
        let sheet = if self.vm == vm {
            &mut self.sheet
        } else {
            self.pages.entry(vm.to_owned()).or_default()
        };
        sheet.dismiss();
        sheet.target = target;
    }

    pub fn disconnect(&mut self, desk: &mut Desk) {
        if self.watched {
            self.device.release(&mut desk.screens, &self.vm);
            self.sheet.target = None;
            self.device = Device::default();
            desk.screens.look(&self.vm, false);
        }
        self.watched = false;
        self.sheet.reset_picture();
        self.pointer = pointer::Arrow::default();
    }

    pub fn finish(&mut self, desk: &mut Desk) {
        if !self.painted && self.watched {
            self.disconnect(desk);
        }
        self.painted = false;
    }

    // Desk advances the paste by one 2,000-character chunk per accepted frame.
    pub fn advance(&mut self, now: Instant) -> bool {
        if self
            .last_frame
            .is_some_and(|last| now.saturating_duration_since(last) < FRAME)
        {
            return false;
        }
        self.last_frame = Some(now);
        if self.device.paste == 0 {
            return false;
        }
        self.device.paste -= 1;
        self.device.paste == 0
    }

    pub fn tick(&mut self, cx: &mut Cx, desk: &mut Desk) -> bool {
        let (seen, focused) = device::window(cx);
        let hidden = !seen;
        let unfocused = !focused;
        let changed = (hidden, unfocused) != (self.hidden, self.unfocused);
        self.hidden = hidden;
        self.unfocused = unfocused;
        if !seen {
            self.disconnect(desk);
        } else if self.watched {
            if !focused && changed {
                self.focus_vm = None;
                self.device.release(&mut desk.screens, &self.vm);
            }
            cx.wake_at(Instant::now() + FRAME);
        }
        changed && seen
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        desk: &mut Desk,
        (target, apps): ((&str, Option<&Head>), &[App]),
        mut bar: Rect,
        r: &mut Rect,
        style: (Words, bool),
    ) {
        let (w, dark) = style;
        let (vm, head) = target;
        if self.hidden {
            return;
        }
        if self.vm != vm {
            desk.screens.need(vm);
            self.disconnect(desk);
            let mut pages = std::mem::take(&mut self.pages);
            let sheet = pages.remove(vm).unwrap_or_default();
            if !self.vm.is_empty() {
                pages.insert(
                    std::mem::take(&mut self.vm),
                    std::mem::take(&mut self.sheet),
                );
            }
            *self = Self {
                pages,
                sheet,
                vm: vm.to_owned(),
                focus_vm: self.focus_vm.take(),
                #[cfg(test)]
                sample: self.sample.take(),
                unfocused: self.unfocused,
                ..Self::default()
            };
        }
        let active = desk.screen_agent(vm);
        let can_stop = head.is_some_and(|h| {
            h.phase.running() && desk.shown(&h.chat).is_some_and(|s| s.following.is_none())
        });
        let rights = desk.rights(vm);
        let screens = &mut desk.screens;
        screens.language(w);

        let state = screens.view(vm);
        let now = ui.now();
        if let Some(key) = screens.problem(vm) {
            self.error(ui, key);
        }
        let View::On {
            picture,
            pointer,
            holder,
            ..
        } = state
        else {
            self.disconnect(desk);
            let off = screen::Windows {
                count: 0,
                ..Default::default()
            };
            self.strip(ui, &mut desk.screens, bar, (&off, &[]), None, w);
            self.status(ui, &mut desk.screens, &state, r, w);
            return;
        };
        if self.still {
            self.device = Device::default();
            self.still = false;
        }
        self.details = false;
        let id = frame_id(vm);
        let windows = screens.windows(vm);
        #[cfg(test)]
        let (windows, holder) = self.sample.clone().unwrap_or((windows, holder));
        if !windows.opening
            && let Some(list) = &windows.list
            && let Some(target) = self.sheet.target.take()
            && let Some(id) = target.find(list)
        {
            screens.show_window(vm, id);
        }
        let windows = self.sheet.visible(windows, !picture.changed.is_empty());
        self.sheet
            .settle(&windows, self.problem.map(|(key, _)| key));
        let agent = holder == Holder::Agent;
        let coral = chat::coral(dark);
        self.agent = active.or(self.agent.filter(|_| agent));
        let provider = self
            .agent
            .map(view::provider)
            .unwrap_or_else(|| w.t("ai.agent"));
        let available = !self.unfocused
            && ui
                .p
                .focused()
                .is_none_or(|target| target == id || target == Id::of("work"));
        let focus = self.focus_vm.take().as_deref() == Some(vm) && available;
        if self.sheet.open && windows.count > 0 && ui.key_pressed(NamedKey::Escape).is_some() {
            self.sheet.dismiss();
            ui.focus(None);
            ui.repaint();
        }
        let compact = bar.w < 560.;
        let size = if !self.sheet.shown(&windows) && windows.count > 0 {
            let width = if compact { 48. } else { 175. };
            Some(bar.cut_right(width + 8.).cut_right(width))
        } else {
            None
        };
        self.strip(
            ui,
            screens,
            bar,
            (&windows, apps),
            agent.then_some((provider, coral)),
            w,
        );
        let empty = self.sheet.shown(&windows) || windows.count == 0;
        let first = self.sheet.update(id, empty, now, w);
        if first {
            self.device.release(screens, vm);
            if ui.has_focus(id) {
                ui.focus(None);
            }
        }
        if let Some(at) = size.filter(|_| !empty) {
            self.size_menu(
                ui,
                screens,
                at,
                (picture.w, picture.h),
                !windows.opening,
                style,
            );
        }
        let trust = head.is_some() && self.focused(ui) && rights[Reach::Command] != Rule::Block;
        let height = (r.h - 54.).max(60.).min((ui.bounds().h - 200.).max(60.));
        let area = if empty {
            r.with_h(height)
        } else {
            fit(*r, height, picture.w, picture.h)
        };
        if area.intersect(&ui.p.current_clip()).h <= 0. {
            return;
        }
        if !self.watched {
            screens.look(vm, true);
            self.watched = true;
            ui.wake_at(now + FRAME);
        }
        self.painted = true;
        let color = if agent { coral } else { ui.theme.line };
        let control = Control {
            provider: self.agent,
            color,
        };
        if empty {
            if first && focus && !windows.opening {
                ui.focus(Some(id.with("empty-url")));
            }
            if let Ok(Some(next)) = self.device.upload(&picture, now) {
                ui.repaint_at(next);
            }
            self.empty(ui, screens, area, (&windows, apps), w);
        } else {
            self.picture(ui, screens, area, &picture, &control);
            self.sheet.uncover(ui, area);
        }
        if !empty
            && agent
            && let Some(cursor) = pointer.filter(|p| p.who == Holder::Agent)
        {
            self.pointer.show(
                ui,
                area,
                &picture,
                cursor,
                control
                    .provider
                    .map(view::provider)
                    .unwrap_or_else(|| w.t("ai.agent")),
                coral,
            );
        } else {
            self.pointer = pointer::Arrow::default();
        }
        r.cut_top(area.h + 10.);
        if !empty {
            let mut line = *r;
            if can_stop {
                let mut row = line.with_h(28.);
                self.stop_chat = chat::right(
                    ui,
                    &mut row,
                    id.with("stop"),
                    w.t("ai.stop"),
                    Kind::Soft,
                    true,
                );
                line.w = row.w;
            }
            if self.focused(ui) || holder == Holder::Agent {
                self.status_line(ui, &mut line, &control, w, trust);
            } else {
                ui.tooltip(id.with("control"), area, w.t("ai.screen.click"));
                if can_stop {
                    line.cut_top(28.);
                }
            }
            r.cut_top(line.y - r.y);
        }
        if self.device.paste > 0 {
            let mut line = r.cut_top(32.);
            if chat::right(
                ui,
                &mut line,
                id.with("paste"),
                w.t("ai.screen.paste"),
                Kind::Soft,
                true,
            ) {
                screens.stop_paste(vm);
                self.device.paste = 0;
            }
        }
        if let Some((key, until)) = self.problem
            && until > now
            && !empty
        {
            note(ui, r, w.t(key));
        }
    }

    fn picture(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        area: Rect,
        picture: &Picture,
        control: &Control,
    ) {
        let vm = &self.vm;
        let id = frame_id(vm);
        let now = ui.now();
        ui.p.rounded(area.expand(2.), 10., control.color);
        match self.device.upload(picture, now) {
            Ok(Some(next)) => ui.repaint_at(next),
            Ok(None) => (),
            Err(_) => self.error(ui, "screen.input_failed"),
        }
        self.device.paint(ui, area);
        if self.unfocused {
            ui.raw_input(id, area);
            ui.take_scroll_xy(id, 1.);
        } else {
            if !self
                .device
                .input(ui, screens, &self.vm, area, (picture.w, picture.h))
            {
                self.error(ui, "screen.input_failed");
            }
            if ui.has_focus(id) {
                ui.p.bordered(
                    area.expand(4.),
                    12.,
                    podbag_ui::Color::TRANSPARENT,
                    1.,
                    ui.theme.ink,
                );
            }
        }
    }

    fn status_line(&self, ui: &mut Ui, r: &mut Rect, control: &Control, w: Words, trust: bool) {
        let (line, tip, color) = if self.focused(ui) {
            (
                w.t("ai.screen.keys").to_string(),
                w.t("ai.screen.release"),
                ui.theme.ink,
            )
        } else {
            let name = control
                .provider
                .map(view::provider)
                .unwrap_or_else(|| w.t("ai.agent"));
            (
                w.fill("ai.screen.together", &[("agent", name)]),
                w.t("ai.screen.share"),
                control.color,
            )
        };
        let id = frame_id(&self.vm);
        let mut row = r.cut_top(28.);
        let dot = row.cut_left(14.);
        ui.p.rounded(dot.with_w(6.).center_v(6.), 3., color);
        ui.tooltip(
            id.with("trust"),
            dot,
            if trust { w.t(screen::TRUST) } else { tip },
        );
        ui.caption(row, &line, ui.style().with_size(13.), ui.theme.ink);
        ui.tooltip(id.with("control"), row, tip);
    }

    fn size_menu(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        at: Rect,
        size: (u16, u16),
        enabled: bool,
        (w, dark): (Words, bool),
    ) {
        let id = frame_id(&self.vm).with("size");
        let sizes = [
            ("ai.screen.desktop", 1280, 800),
            ("guide.large", 1920, 1200),
            ("ai.screen.phone", 390, 844),
        ];
        let mut names = sizes
            .map(|(label, x, y)| format!("{} {x} × {y}", w.t(label)))
            .to_vec();
        let index = sizes
            .iter()
            .position(|&(_, x, y)| (x, y) == size)
            .unwrap_or_else(|| {
                names.push(format!("{} × {}", size.0, size.1));
                sizes.len()
            });
        let choice = if at.w < 60. {
            let open = ui.popup_open(id);
            if enabled && (open || ui.hovered(id)) {
                ui.p.rounded(at, 7., ui.theme.hover);
            }
            ui.p.icon(
                Icon::Monitor.id(),
                at.pad(5., 0.).cut_left(16.).center_v(16.),
                ui.theme.ink,
            );
            ui.p.icon(
                Icon::Down.id(),
                at.pad(5., 0.).cut_right(14.).center_v(14.),
                ui.theme.muted,
            );
            ui.tooltip(id, at, &names[index]);
            if enabled {
                ui.p.hitbox(at, id, CursorIcon::Pointer);
                ui.focusable(id, FocusKind::Activate, at, 7.);
                if ui.clicked(id) {
                    ui.open_popup((!open).then_some(id));
                }
            }
            let entries: Vec<_> = names
                .iter()
                .enumerate()
                .map(|(i, name)| Entry::new(id.with(i), name, true))
                .collect();
            look::popup(ui, id, at, &entries, Some(dark), &mut self.menu)
                .and_then(|hit| (0..sizes.len()).find(|&i| hit == id.with(i)))
        } else {
            let items = names.iter().map(|s| Item::Option(s)).collect::<Vec<_>>();
            select(ui, id, at, &items, index, enabled)
        };
        if let Some(i) = choice
            && let Some(&(_, x, y)) = sizes.get(i)
        {
            screens.size(&self.vm, x, y);
            ui.repaint();
        }
    }

    fn error(&mut self, ui: &mut Ui, key: Text) {
        let until = ui.now() + Duration::from_secs(6);
        self.problem = Some((key, until));
        ui.repaint_at(until);
    }
}

fn fit(r: Rect, max: f32, w: u16, h: u16) -> Rect {
    let ratio = f32::from(w) / f32::from(h);
    let width = r.w.min(max * ratio);
    r.center_h(width).with_h(width / ratio)
}

fn note(ui: &mut Ui, r: &mut Rect, text: &str) {
    let style = ui.style().with_size(12.).line_height(17.);
    let height = look::paragraph(ui, (r.x, r.y), r.w, text, style, ui.theme.muted);
    r.cut_top(height + 6.);
}
