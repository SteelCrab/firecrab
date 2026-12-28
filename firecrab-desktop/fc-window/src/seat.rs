use std::collections::BTreeSet;

use fc_wire::{Guest, Host};
use wayland_protocols::wp::cursor_shape::v1::server::{
    wp_cursor_shape_device_v1::{self, WpCursorShapeDeviceV1},
    wp_cursor_shape_manager_v1::{self, WpCursorShapeManagerV1},
};
use wayland_server::protocol::{
    wl_keyboard::{self, WlKeyboard},
    wl_pointer::{self, WlPointer},
    wl_seat::{self, WlSeat},
    wl_touch::WlTouch,
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::{Server, keys::Keys, number};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WlSeat, _>(9, ());
    h.create_global::<Server, WpCursorShapeManagerV1, _>(1, ());
}

#[derive(Default)]
pub(crate) struct Seat {
    pub focus: Option<u32>,
    pub pointer: Option<u32>,
    pub position: Option<(u32, f64, f64)>,
    pub button_serial: u32,
    pub key_serial: u32,
    pub buttons: BTreeSet<u32>,
    pointers: Vec<WlPointer>,
    keyboards: Vec<WlKeyboard>,
    held: BTreeSet<u32>,
    keys: Keys,
    pressed: u32,
    locked: u32,
    cursor: Option<(u32, i32, i32)>,
    enter: u32,
}

fn frame(p: &WlPointer) {
    if p.version() >= 5 {
        p.frame();
    }
}

impl Server {
    pub(crate) fn same_client(&self, id: u32, obj: &impl Resource) -> bool {
        self.surfaces
            .get(&id)
            .is_some_and(|s| obj.id().same_client_as(&s.object.id()))
    }

    fn keyboards(&self) -> impl Iterator<Item = &WlKeyboard> {
        self.seat
            .keyboards
            .iter()
            .filter(|k| self.seat.focus.is_some_and(|id| self.same_client(id, *k)))
    }

    fn pointers(&self) -> impl Iterator<Item = &WlPointer> {
        self.seat
            .pointers
            .iter()
            .filter(|p| self.seat.pointer.is_some_and(|id| self.same_client(id, *p)))
    }

    fn keyboard_enter(&self, keyboard: &WlKeyboard, serial: u32) {
        if let Some(id) = self.seat.focus
            && self.same_client(id, keyboard)
            && let Some(s) = self.surfaces.get(&id)
        {
            let keys = self
                .seat
                .held
                .iter()
                .flat_map(|key| key.to_ne_bytes())
                .collect();
            keyboard.enter(serial, &s.object, keys);
            keyboard.modifiers(serial, self.seat.pressed, 0, self.seat.locked, 0);
        }
    }

    pub(crate) fn focus(&mut self, id: Option<u32>) {
        if id == self.seat.focus {
            return;
        }
        let serial = self.serial();
        if let Some(old) = self.seat.focus.and_then(|n| self.surfaces.get(&n)) {
            for k in self.keyboards() {
                k.leave(serial, &old.object);
            }
        }
        self.seat.held.clear();
        self.text_focus(self.seat.focus, id);
        self.seat.focus = id;
        self.selection_focus();
        for k in self.keyboards() {
            self.keyboard_enter(k, serial);
        }
    }

    fn modifiers(&mut self, pressed: u32, locked: u32) {
        self.seat.pressed = pressed;
        self.seat.locked = locked;
        let serial = self.serial();
        for k in self.keyboards() {
            k.modifiers(serial, pressed, 0, locked, 0);
        }
    }

    fn key(&mut self, code: u32, down: bool) {
        if code > 767 {
            return;
        }
        let changed = if down {
            self.seat.held.insert(code)
        } else {
            self.seat.held.remove(&code)
        };
        if !changed {
            return;
        }
        let serial = self.serial();
        self.seat.key_serial = serial;
        let state = if down {
            wl_keyboard::KeyState::Pressed
        } else {
            wl_keyboard::KeyState::Released
        };
        let time = self.time();
        for k in self.keyboards() {
            k.key(serial, time, code, state);
        }
    }

    fn keymap(&mut self) {
        for k in &self.seat.keyboards {
            if self.seat.keys.send(k).is_err() {
                k.post_error(0u32, "keymap failed");
            }
        }
        self.modifiers(self.seat.pressed, self.seat.locked);
    }

    pub(crate) fn type_text(&mut self, text: &str) {
        let (pressed, locked) = (self.seat.pressed, self.seat.locked);
        self.modifiers(0, 0);
        let mut chars = text.chars().peekable();
        while chars.peek().is_some() {
            let (codes, changed) = self.seat.keys.codes(chars.by_ref());
            if changed {
                self.keymap();
            }
            for code in codes {
                self.key(code, true);
                self.key(code, false);
            }
        }
        self.modifiers(pressed, locked);
    }

    pub(crate) fn hit(&self, id: u32, x: f64, y: f64) -> Option<(u32, f64, f64)> {
        let (id, x, y) = self.popup_target(id, x, y).unwrap_or((id, x, y));
        let mut parts = vec![];
        self.tree(id, Some((0, 0)), &mut parts);
        let geometry = self.geometry(id);
        let x = x + f64::from(geometry.x);
        let y = y + f64::from(geometry.y);
        let pressed = !self.seat.buttons.is_empty() && self.grab().is_none() && !self.dragging();
        parts
            .into_iter()
            .rev()
            .filter(|(_, area)| !area.empty())
            .find_map(|(n, area)| {
                let (x, y) = (x - area.x as f64, y - area.y as f64);
                let accept = if pressed {
                    self.seat.pointer == Some(n)
                } else {
                    self.surfaces.get(&n)?.accepts(x, y)
                };
                accept.then_some((n, x, y))
            })
    }

    pub(crate) fn motion(&mut self, pos: Option<(u32, f64, f64)>) {
        self.seat.position = pos;
        let hit = pos.and_then(|(id, x, y)| self.hit(id, x, y));
        let serial = self.serial();
        if self.dragging() {
            self.drag_motion(hit);
            return;
        }
        let target = hit.map(|v| v.0);
        let changed = self.seat.pointer != target;
        if changed {
            if let Some(old) = self.seat.pointer.and_then(|id| self.surfaces.get(&id)) {
                for p in self.pointers() {
                    p.leave(serial, &old.object);
                    frame(p);
                }
            }
            self.seat.pointer = target;
            self.seat.cursor = None;
            self.seat.enter = serial;
        }
        if let Some((id, x, y)) = hit
            && let Some(s) = self.surfaces.get(&id)
        {
            let time = self.time();
            for p in self.pointers() {
                if changed {
                    p.enter(serial, &s.object, x, y);
                } else {
                    p.motion(time, x, y);
                }
                frame(p);
            }
        }
    }

    fn button(&mut self, button: u32, down: bool) {
        if button > 767 {
            return;
        }
        if down
            && self.grab().is_some()
            && self
                .seat
                .position
                .and_then(|(id, x, y)| self.popup_target(id, x, y))
                .is_none()
        {
            self.dismiss_grabs();
            return;
        }
        let changed = if down {
            self.seat.buttons.insert(button)
        } else {
            self.seat.buttons.remove(&button)
        };
        if !changed {
            return;
        }
        let serial = self.serial();
        self.seat.button_serial = serial;
        if !down && self.dragging() {
            self.drop_drag();
            self.motion(self.seat.position);
            return;
        }
        let state = if down {
            wl_pointer::ButtonState::Pressed
        } else {
            wl_pointer::ButtonState::Released
        };
        let time = self.time();
        for p in self.pointers() {
            p.button(serial, time, button, state);
            frame(p);
        }
        if self.seat.buttons.is_empty() {
            self.motion(self.seat.position);
        }
    }

    fn scroll(&self, x: f32, y: f32, sx: i32, sy: i32, end: bool) {
        use wl_pointer::{Axis, AxisSource};
        let time = self.time();
        for p in self.pointers() {
            let wheel = sx != 0 || sy != 0;
            if p.version() >= 5 {
                p.axis_source(if wheel {
                    AxisSource::Wheel
                } else {
                    AxisSource::Continuous
                });
            }
            for (axis, v, steps) in [
                (Axis::HorizontalScroll, x, sx),
                (Axis::VerticalScroll, y, sy),
            ] {
                if steps != 0 && p.version() >= 8 {
                    p.axis_value120(axis, steps);
                } else if steps != 0 && p.version() >= 5 && steps / 120 != 0 {
                    p.axis_discrete(axis, steps / 120);
                }
                if v != 0. || steps != 0 {
                    p.axis(
                        time,
                        axis,
                        if v == 0. {
                            f64::from(steps) / 12.
                        } else {
                            v.into()
                        },
                    );
                }
                if end && p.version() >= 5 {
                    p.axis_stop(time, axis);
                }
            }
            frame(p);
        }
    }

    pub(crate) fn cursor_picture(&mut self, id: u32) {
        let Some((n, x, y)) = self.seat.cursor else {
            return;
        };
        if id != n {
            return;
        }
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        let image = &s.image;
        if !(1..=256).contains(&image.w) || !(1..=256).contains(&image.h) {
            return;
        }
        let scale = s.view.scale.max(1);
        let hot = |v: i32, max: i32| v.saturating_mul(scale).clamp(0, max - 1) as u16;
        self.packets.push_back(Guest::CursorPicture {
            w: image.w as u16,
            h: image.h as u16,
            hot_x: hot(x, image.w),
            hot_y: hot(y, image.h),
            scale: scale as u8,
            bgra: image.bytes.clone(),
        });
    }

    pub(crate) fn seat_input(&mut self, p: Host) {
        match p {
            Host::Move { id, x, y } => self.motion(Some((id, x.into(), y.into()))),
            // A captured pointer leaves its surface only after the last release.
            Host::Leave {} if !self.seat.buttons.is_empty() && !self.dragging() => {
                self.seat.position = None;
            }
            Host::Leave {} => self.motion(None),
            Host::Button { button, down } => self.button(button, down),
            Host::Scroll {
                x,
                y,
                steps_x,
                steps_y,
                end,
            } => self.scroll(x, y, steps_x, steps_y, end),
            Host::Key { code, down } => self.key(code, down),
            Host::Mods {
                shift,
                ctrl,
                alt,
                logo,
                level3,
                caps,
                num,
            } => {
                let pressed = u32::from(shift)
                    | (u32::from(ctrl) << 2)
                    | (u32::from(alt) << 3)
                    | (u32::from(logo) << 6)
                    | (u32::from(level3) << 7);
                self.modifiers(pressed, (u32::from(caps) << 1) | (u32::from(num) << 4));
            }
            Host::Layout { keys } => {
                self.seat.keys.layout(keys);
                self.keymap();
            }
            Host::Commit { text } => self.text(text, None),
            Host::Preedit { text, cursor } => self.text(text, Some(cursor)),
            _ => {}
        }
    }

    fn cursor_allowed(&self, obj: &impl Resource, serial: u32) -> bool {
        self.seat
            .pointer
            .is_some_and(|id| self.same_client(id, obj))
            && self.seat.enter == serial
    }
}

global!(WlSeat, |_s, obj| {
    if obj.version() >= 2 {
        obj.name("seat0".into());
    }
    obj.capabilities(wl_seat::Capability::Keyboard | wl_seat::Capability::Pointer);
});

requests!(WlSeat, (), |s, _o, req, _d, init| {
    match req {
        wl_seat::Request::GetPointer { id } => {
            s.seat.pointers.push(init.init(id, ()));
        }
        wl_seat::Request::GetKeyboard { id } => {
            let k = init.init(id, ());
            if s.seat.keys.send(&k).is_err() {
                k.post_error(0u32, "keymap failed");
                return;
            }
            if k.version() >= 4 {
                k.repeat_info(30, 400);
            }
            let serial = s.serial();
            s.keyboard_enter(&k, serial);
            s.seat.keyboards.push(k);
        }
        wl_seat::Request::GetTouch { id } => {
            init.init(id, ());
        }
        _ => {}
    }
});

requests!(
    WlPointer,
    (),
    |s, o, req, _d, _i| {
        if let wl_pointer::Request::SetCursor {
            serial,
            surface,
            hotspot_x,
            hotspot_y,
        } = req
            && s.cursor_allowed(o, serial)
        {
            s.seat.cursor = surface.as_ref().map(|v| (number(v), hotspot_x, hotspot_y));
            if let Some(surface) = surface {
                s.cursor_picture(number(&surface));
            } else {
                s.packets.push_back(Guest::Cursor {
                    shape: "hidden".into(),
                });
            }
        }
    },
    |s, o, _d| {
        s.seat.pointers.retain(|v| v != o);
    }
);
requests!(WlKeyboard, (), |_s, _o, _r, _d, _i| {}, |s, o, _d| {
    s.seat.keyboards.retain(|v| v != o);
});
requests!(WlTouch, (), |_s, _o, _r, _d, _i| {});

global!(WpCursorShapeManagerV1);
requests!(WpCursorShapeManagerV1, (), |_s, _o, req, _d, init| {
    use wp_cursor_shape_manager_v1::Request::*;
    match req {
        GetPointer {
            cursor_shape_device,
            ..
        }
        | GetTabletToolV2 {
            cursor_shape_device,
            ..
        } => {
            init.init(cursor_shape_device, ());
        }
        _ => {}
    }
});

requests!(WpCursorShapeDeviceV1, (), |s, o, req, _d, _init| {
    const SHAPES: &[&str] = &[
        "default",
        "default",
        "context-menu",
        "help",
        "pointer",
        "progress",
        "wait",
        "cell",
        "crosshair",
        "text",
        "vertical-text",
        "alias",
        "copy",
        "move",
        "no-drop",
        "not-allowed",
        "grab",
        "grabbing",
        "e-resize",
        "n-resize",
        "ne-resize",
        "nw-resize",
        "s-resize",
        "se-resize",
        "sw-resize",
        "w-resize",
        "ew-resize",
        "ns-resize",
        "nesw-resize",
        "nwse-resize",
        "col-resize",
        "row-resize",
        "all-scroll",
        "zoom-in",
        "zoom-out",
    ];
    if let wp_cursor_shape_device_v1::Request::SetShape {
        serial,
        shape: WEnum::Value(shape),
    } = req
        && s.cursor_allowed(o, serial)
        && let Some(shape) = SHAPES.get(shape as usize)
    {
        s.seat.cursor = None;
        s.packets.push_back(Guest::Cursor {
            shape: (*shape).into(),
        });
    }
});
