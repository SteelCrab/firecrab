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
use device::Device;
use std::time::{Duration, Instant};
pub(super) use strip::App;

const FRAME: Duration = Duration::from_nanos(16_666_667);
const IDLE: Duration = Duration::from_secs(3600);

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
    holder: Holder,
    follows: bool,
    other: bool,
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
    mine: bool,
    taking: Option<Instant>,
    device: Device,
    pointer: pointer::Arrow,
    suggest: Option<Instant>,
    address: Option<TextInput>,
    sheet: sheet::Sheet,
    problem: Option<(Text, Instant)>,
    details: bool,
    diagnostic: ScrollState,
    still: bool,
    strip_at: f32,
    strip_seen: Option<u64>,
    menu: MenuState,
    #[cfg(test)]
    sample: Option<(screen::Windows, Holder)>,
    pub focus_vm: Option<String>,
    pub repair: bool,
    pub images: bool,
}

impl Screen {
    pub fn focused(&self, ui: &Ui) -> bool {
        self.mine && ui.has_focus(frame_id(&self.vm))
    }

    pub fn editing(&self, ui: &Ui) -> bool {
        let id = frame_id(&self.vm);
        ui.has_focus(id.with("url")) || ui.has_focus(id.with("empty-url"))
    }

    pub fn disconnect(&mut self, desk: &mut Desk) {
        if self.watched {
            self.device.release(&mut desk.screens, &self.vm);
            self.device = Device::default();
            desk.screens.look(&self.vm, false);
        }
        self.watched = false;
        self.mine = false;
        self.taking = None;
        self.address = None;
        self.sheet = sheet::Sheet::default();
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
                self.taking = None;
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
            *self = Self {
                vm: vm.to_owned(),
                focus_vm: self.focus_vm.take(),
                #[cfg(test)]
                sample: self.sample.take(),
                unfocused: self.unfocused,
                ..Self::default()
            };
        }
        let rights = desk.rights(vm);
        let follows = head
            .and_then(|h| desk.shown(&h.chat))
            .is_some_and(|s| s.following.is_some());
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
        let windows = self.sheet.visible(windows, !picture.changed.is_empty());
        let empty = windows.count == 0;
        let first = self.sheet.update(id, empty, now, w);
        let available = !self.unfocused
            && ui.p.focused().is_none_or(|target| {
                target == id || target == id.with("take") || target == Id::of("work")
            });
        let focus = self.focus_vm.take().as_deref() == Some(vm) && available;
        if !available || self.taking.is_some_and(|until| now >= until) {
            self.taking = None;
        }
        if empty || windows.opening {
            self.address = None;
        }
        if first {
            self.device.release(screens, vm);
            self.device = Device::default();
            if ui.has_focus(id) {
                ui.focus(None);
            }
        }
        let agent = holder == Holder::Agent;
        let other = holder == Holder::Person && !screens.mine(vm);
        let mine = holder == Holder::Person && !other && !follows;
        let free = !agent && !other && !follows;
        if free {
            if bar.w < 240. || self.address.is_some() {
                bar = r.cut_top(34.);
                r.cut_top(6.);
            }
            let size = (picture.w, picture.h);
            self.controls(ui, screens, bar, (size, &windows, apps), style);
        } else {
            self.address = None;
        }
        if let Some(list) = windows.list.as_deref().filter(|list| !list.is_empty()) {
            let row = r.cut_top(28.);
            r.cut_top(6.);
            self.strip(ui, screens, (row, list), apps, free, w);
        }
        let trust = rights[Reach::Command] != Rule::Block;
        let height = (r.h - if trust { 145. } else { 110. })
            .max(60.)
            .min((ui.bounds().h - 200.).max(60.));
        let area = fit(*r, height, picture.w, picture.h);
        if area.intersect(&ui.p.current_clip()).h <= 0. {
            return;
        }
        if !self.watched {
            screens.look(vm, true);
            self.watched = true;
            ui.wake_at(now + FRAME);
        }
        self.painted = true;
        if mine != self.mine {
            self.device.release(screens, vm);
            if mine {
                self.device.last_input = Some(now);
            } else if ui.has_focus(id) {
                ui.focus(None);
            }
            self.mine = mine;
        }
        let take = mine && self.taking.take().is_some();
        if mine && !empty && (focus || take) {
            ui.focus(Some(id));
        }
        let coral = chat::coral(dark);
        let color = match holder {
            Holder::Agent => coral,
            Holder::Person => ui.theme.ink,
            Holder::Nobody => ui.theme.line,
        };
        let control = Control {
            holder,
            follows,
            other,
            provider: head.map(|h| h.provider),
            color,
        };
        if empty {
            if (first && focus || take) && !agent && !follows && !other && !windows.opening {
                ui.focus(Some(id.with("empty-url")));
            }
            self.empty(ui, screens, area, (&windows, apps), &control, style);
        } else {
            self.picture(ui, screens, area, &picture, &control, w);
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
        self.holder_line(ui, screens, r, &control, w);
        if trust {
            note(ui, r, w.t(screen::TRUST));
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
        w: Words,
    ) {
        let vm = &self.vm;
        let id = frame_id(vm);
        let now = ui.now();
        let mine = self.mine;
        ui.p.rounded(area.expand(2.), 10., control.color);
        match self.device.upload(picture, now) {
            Ok(Some(next)) => ui.repaint_at(next),
            Ok(None) => (),
            Err(_) => self.error(ui, "screen.input_failed"),
        }
        self.device.paint(ui, area);
        if mine && self.unfocused {
            ui.raw_input(id, area);
            ui.take_scroll_xy(id, 1.);
        } else if mine {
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
        } else if !control.follows && sidebar::hit(ui, id, area, w.t("ai.hold.take")) {
            self.suggest = Some(now + Duration::from_millis(600));
            ui.repaint();
        }
    }

    fn holder_line(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        r: &mut Rect,
        control: &Control,
        w: Words,
    ) {
        let now = ui.now();
        let vm = &self.vm;
        let id = frame_id(vm);
        let mine = self.mine;
        let Control {
            holder,
            follows,
            other,
            provider,
            color,
        } = *control;
        let idle = mine
            && self
                .device
                .last_input
                .is_some_and(|t| now.saturating_duration_since(t) >= IDLE);
        if mine
            && !idle
            && let Some(t) = self.device.last_input
        {
            ui.repaint_at(t + IDLE);
        }
        let line = if other {
            w.t("ai.screen.other").to_owned()
        } else if idle {
            w.t("ai.screen.wait").to_owned()
        } else if holder == Holder::Nobody {
            w.t("ai.screen.nobody").to_owned()
        } else if let Some(provider) = provider {
            let shown = ai::Shown {
                holder,
                ..Default::default()
            };
            view::holder(&shown, provider, w).0
        } else if holder == Holder::Person {
            w.t("scene.work.mine").to_owned()
        } else {
            w.fill("ai.hold.agent", &[("agent", w.t("ai.agent"))])
        };
        let label = w.t(if mine {
            "scene.work.give"
        } else {
            "ai.hold.take"
        });
        let button = look::button_width(ui, label);
        let style = ui.style().weight(500).line_height(18.);
        let height =
            ui.p.layout_wrapped(&line, style, (r.w - button - 24.).max(20.))
                .height;
        let mut row = r.cut_top((height + 8.).max(38.));
        if !follows {
            let at = row.cut_right(button).center_v(28.);
            if !mine && let Some(until) = self.suggest.filter(|&end| end > now) {
                ui.p.rounded(at.expand(2.), 8., ui.theme.ink);
                ui.repaint_at(until);
            }
            let action = id.with(if mine { "give" } else { "take" });
            if look::button(
                ui,
                action,
                at,
                label,
                if mine { Kind::Strong } else { Kind::Soft },
                true,
            ) {
                self.suggest = None;
                if mine {
                    self.device.release(screens, vm);
                    screens.give(vm);
                } else {
                    self.taking = Some(now + Duration::from_secs(3));
                    screens.take(vm);
                }
                ui.repaint();
            }
            row.cut_right(8.);
        }
        if !line.is_empty() {
            ui.p.rounded(row.cut_left(7.).center_v(7.), 4., color);
            row.cut_left(7.);
            ui.paragraph(
                row.x,
                row.y + (row.h - height) / 2.,
                row.w,
                &line,
                style,
                ui.theme.ink,
            );
        }
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        screens: &mut Screens,
        mut bar: Rect,
        (size, windows, apps): ((u16, u16), &screen::Windows, &[App]),
        (w, dark): (Words, bool),
    ) {
        let id = frame_id(&self.vm);
        let enter = enter(ui, id.with("url"));
        let label = w.t("ai.screen.address");
        let open = if windows.count == 0 {
            false
        } else if windows.opening {
            let width = look::button_width(ui, label);
            let at = bar.cut_right(width).center_v(28.);
            bar.cut_right(5.);
            ui.p.rounded(at, 7., ui.theme.gray_soft);
            work::spinner(ui, at);
            false
        } else {
            chat::right(ui, &mut bar, id.with("address"), label, Kind::Soft, true)
        };
        if let Some(field) = &mut self.address {
            text_field(ui, field, bar.center_v(28.), None, true);
            if ui.key_for(id.with("url"), NamedKey::Escape) {
                self.address = None;
            } else if open || enter {
                let value = field.content().trim().to_owned();
                if screen::address(&value).is_some() {
                    screens.open(&self.vm, &value);
                    self.address = None;
                } else {
                    self.error(ui, "screen.input_invalid");
                }
            }
            if self.address.is_none() {
                ui.focus(self.mine.then_some(id));
                ui.repaint();
            }
            return;
        }
        if open {
            self.address = Some(inside::input(id.with("url"), w.t("ai.screen.address")));
            ui.focus(Some(id.with("url")));
            ui.repaint();
        }
        if windows.count > 0 && windows.list.is_some() && !apps.is_empty() {
            let width = look::button_width(ui, w.t("ai.screen.open_app"));
            let at = bar.cut_right(width).center_v(28.);
            bar.cut_right(5.);
            let target = (id.with("apps"), at);
            self.apps_button(ui, screens, target, (apps, !windows.opening), (w, dark));
        }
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
        let items = names.iter().map(|s| Item::Option(s)).collect::<Vec<_>>();
        let at = bar.cut_right(bar.w.min(175.)).center_v(28.);
        if let Some(i) = select(ui, id.with("size"), at, &items, index, true)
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
