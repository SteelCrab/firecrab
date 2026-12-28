use fc_wire::Guest;
use wayland_protocols::xdg::shell::server::{
    xdg_popup::{self, XdgPopup},
    xdg_positioner::{self, XdgPositioner},
};
use wayland_server::{Resource, WEnum};

use crate::{Server, number, picture::Area};

#[derive(Default, Clone, Copy)]
pub(crate) struct Positioner {
    rect: Area,
    anchored: bool,
    size: (i32, i32),
    anchor: (i32, i32),
    gravity: (i32, i32),
    offset: (i32, i32),
    adjustments: u32,
    reactive: bool,
}

fn direction(v: u32) -> (i32, i32) {
    let x = match v {
        3 | 5 | 6 => -1,
        4 | 7 | 8 => 1,
        _ => 0,
    };
    let y = match v {
        1 | 5 | 7 => -1,
        2 | 6 | 8 => 1,
        _ => 0,
    };
    (x, y)
}

struct Axis {
    start: i32,
    span: i32,
    length: i32,
    anchor: i32,
    gravity: i32,
    offset: i32,
    flags: u32,
}

impl Axis {
    fn place(&self, min: i32, max: i32) -> (i32, i32) {
        let mut length = self.length;
        let pos = |sign: i32| {
            let anchor = match self.anchor * sign {
                -1 => 0,
                1 => self.span,
                _ => self.span / 2,
            };
            let gravity = match self.gravity * sign {
                -1 => length,
                1 => 0,
                _ => length / 2,
            };
            self.start + anchor + self.offset - gravity
        };
        let fits = |x: i32| x >= min && x + length <= max;
        let mut x = pos(1);
        if !fits(x) && self.flags & 4 != 0 && fits(pos(-1)) {
            x = pos(-1);
        }
        if !fits(x) && self.flags & 1 != 0 {
            x = if length <= max - min {
                x.clamp(min, max - length)
            } else if self.gravity < 0 {
                max - length
            } else {
                min
            };
        }
        if self.flags & 16 != 0 {
            let end = (x + length).min(max);
            x = x.clamp(min, max - 1);
            length = (end - x).clamp(1, length);
        }
        (x.clamp(-32768, 32768), length)
    }
}

impl Positioner {
    fn place(self, room: Area) -> Area {
        let (x, w) = Axis {
            start: self.rect.x,
            span: self.rect.w,
            length: self.size.0,
            anchor: self.anchor.0,
            gravity: self.gravity.0,
            offset: self.offset.0,
            flags: self.adjustments,
        }
        .place(room.x, room.right());
        let (y, h) = Axis {
            start: self.rect.y,
            span: self.rect.h,
            length: self.size.1,
            anchor: self.anchor.1,
            gravity: self.gravity.1,
            offset: self.offset.1,
            flags: self.adjustments >> 1,
        }
        .place(room.y, room.bottom());
        Area::new(x, y, w, h)
    }
}

pub(crate) struct Popup {
    pub object: XdgPopup,
    pub parent: u32,
    positioner: Positioner,
    pub area: Area,
    pub grab: bool,
    pub dismissed: bool,
}

impl Popup {
    pub fn packet(&self, id: u32) -> Guest {
        Guest::Popup {
            id,
            parent: self.parent,
            x: self.area.x,
            y: self.area.y,
            w: self.area.w as u16,
            h: self.area.h as u16,
        }
    }
}

impl Server {
    fn popup(&self, id: u32) -> Option<&Popup> {
        self.surfaces
            .get(&id)?
            .popup
            .as_ref()
            .filter(|p| !p.dismissed)
    }

    pub(crate) fn toplevel(&self, mut id: u32) -> (u32, i32, i32) {
        let (mut x, mut y) = (0, 0);
        for _ in 0..fc_wire::MAX_POPUPS {
            let Some(p) = self.popup(id) else {
                break;
            };
            x += p.area.x;
            y += p.area.y;
            id = p.parent;
        }
        (id, x, y)
    }

    fn room(&self, parent: u32) -> Area {
        let (root, x, y) = self.toplevel(parent);
        if let Some(s) = self.surfaces.get(&root) {
            let r = s.state.room;
            if r.w > 0 && r.h > 0 {
                return Area::new(r.x - x, r.y - y, r.w.into(), r.h.into());
            }
        }
        Area::new(-x, -y, self.output.size.w.into(), self.output.size.h.into())
    }

    pub(crate) fn new_popup(&mut self, id: u32, object: XdgPopup, parent: Option<u32>, pos: u32) {
        let parent = parent.unwrap_or_default();
        let Some(positioner) = self.positioners.get(&pos).copied() else {
            object.post_error(0u32, "unknown positioner");
            return;
        };
        if id == parent
            || self.popups.len() >= fc_wire::MAX_POPUPS
            || !positioner.anchored
            || positioner.size == (0, 0)
        {
            object.post_error(0u32, "invalid popup parent or position");
            return;
        }
        let visible = self
            .surfaces
            .get(&parent)
            .is_some_and(|s| s.shell.sent.is_some());
        if let Some(s) = self.surfaces.get_mut(&id) {
            if s.top.is_some() || s.popup.is_some() {
                object.post_error(0u32, "duplicate role");
                return;
            }
            s.popup = Some(Popup {
                object,
                parent,
                positioner,
                area: Area::default(),
                grab: false,
                dismissed: false,
            });
            if visible {
                self.popups.push(id);
            } else {
                self.dismiss(id);
            }
        }
    }

    pub(crate) fn place(&mut self, id: u32, token: Option<u32>) {
        let Some(p) = self.popup(id) else {
            return;
        };
        let area = p.positioner.place(self.room(p.parent));
        if token.is_none() && area == p.area {
            return;
        }
        let serial = self.serial();
        let Some(s) = self.surfaces.get_mut(&id) else {
            return;
        };
        let (Some(p), Some(xdg)) = (&mut s.popup, &s.xdg) else {
            return;
        };
        if let Some(token) = token {
            p.object.repositioned(token);
        }
        p.area = area;
        p.object.configure(area.x, area.y, area.w, area.h);
        xdg.configure(serial);
        s.shell.configured = true;
        if s.shell.pending.len() >= 256 {
            s.shell.pending.remove(0);
        }
        s.shell.pending.push(serial);
        self.dirty(id);
    }

    pub(crate) fn reactive(&mut self, root: u32) {
        for id in self.popups.clone() {
            if self
                .popup(id)
                .is_some_and(|p| p.positioner.reactive && !p.area.empty())
                && self.toplevel(id).0 == root
            {
                self.place(id, None);
            }
        }
    }

    pub(crate) fn grab(&self) -> Option<u32> {
        self.popups
            .iter()
            .rev()
            .copied()
            .find(|n| self.popup(*n).is_some_and(|p| p.grab))
    }

    pub(crate) fn popup_target(&self, id: u32, x: f64, y: f64) -> Option<(u32, f64, f64)> {
        let grab = self.grab()?;
        let (root, ox, oy) = self.toplevel(id);
        if self.toplevel(grab).0 != root {
            return None;
        }
        for &n in self.popups.iter().rev() {
            let Some(p) = self.popup(n) else {
                continue;
            };
            if !p.grab {
                continue;
            }
            let (top, px, py) = self.toplevel(n);
            let (u, v) = (x + f64::from(ox - px), y + f64::from(oy - py));
            if root == top && Area::new(0, 0, p.area.w, p.area.h).contains(u, v) {
                return Some((n, u, v));
            }
        }
        None
    }

    pub(crate) fn dismiss(&mut self, id: u32) {
        if let Some(s) = self.surfaces.get_mut(&id)
            && let Some(p) = s.popup.as_mut()
            && !p.dismissed
        {
            if p.object.is_alive() {
                p.object.popup_done();
            }
            self.unmap(id);
        }
    }

    pub(crate) fn dismiss_grabs(&mut self) {
        while let Some(id) = self.grab() {
            self.dismiss(id);
        }
    }

    pub(crate) fn close_children(&mut self, id: u32) {
        for n in self.popups.clone().into_iter().rev() {
            if self.popup(n).is_some_and(|p| p.parent == id) {
                self.dismiss(n);
            }
        }
        self.popups.retain(|n| *n != id);
        if let Some(s) = self.surfaces.get_mut(&id)
            && let Some(p) = s.popup.as_mut()
        {
            p.dismissed = true;
            let parent = p.parent;
            if self.seat.focus == Some(id) {
                self.focus(Some(parent));
            }
        }
    }
}

requests!(
    XdgPositioner,
    u32,
    |s, o, req, id, _init| {
        use xdg_positioner::Request::*;
        let Some(p) = s.positioners.get_mut(id) else {
            return;
        };
        let coord = |n: i32| n.clamp(-32768, 32768);
        let dimension = |n: i32| n.clamp(1, 65535);
        match req {
            SetSize { width, height } if width > 0 && height > 0 => {
                p.size = (dimension(width), dimension(height))
            }
            SetAnchorRect {
                x,
                y,
                width,
                height,
            } if width >= 0 && height >= 0 => {
                p.anchored = true;
                p.rect = Area::new(coord(x), coord(y), width.min(65535), height.min(65535))
            }
            SetAnchor {
                anchor: WEnum::Value(v),
            } => p.anchor = direction(v as u32),
            SetGravity {
                gravity: WEnum::Value(v),
            } => p.gravity = direction(v as u32),
            SetConstraintAdjustment {
                constraint_adjustment: WEnum::Value(v),
            } => p.adjustments = v.bits(),
            SetOffset { x, y } => p.offset = (coord(x), coord(y)),
            SetReactive => p.reactive = true,
            SetParentSize {
                parent_width,
                parent_height,
            } if parent_width > 0 && parent_height > 0 => {}
            SetParentConfigure { .. } | Destroy => {}
            _ => o.post_error(xdg_positioner::Error::InvalidInput, "invalid position"),
        }
    },
    |s, _o, id| {
        s.positioners.remove(id);
    }
);

requests!(
    XdgPopup,
    u32,
    |s, o, req, id, _init| {
        let prior = s.grab();
        let Some(sf) = s.surfaces.get_mut(id) else {
            return;
        };
        let Some(p) = sf.popup.as_mut() else {
            return;
        };
        if p.dismissed {
            return;
        }
        match req {
            xdg_popup::Request::Grab { serial, .. } => {
                if sf.shell.sent.is_some() || serial == 0 {
                    s.dismiss(*id);
                    return;
                }
                if prior.is_some_and(|n| n != p.parent) {
                    s.dismiss_grabs();
                }
                if let Some(p) = s.surfaces.get_mut(id).and_then(|sf| sf.popup.as_mut())
                    && !p.dismissed
                {
                    p.grab = true;
                }
            }
            xdg_popup::Request::Reposition { positioner, token } => {
                if let Some(pos) = s.positioners.get(&number(&positioner))
                    && pos.anchored
                    && pos.size != (0, 0)
                {
                    p.positioner = *pos;
                    s.place(*id, Some(token));
                } else {
                    o.post_error(0u32, "invalid positioner");
                }
            }
            _ => {}
        }
    },
    |s, _o, id| {
        s.unmap(*id);
        if let Some(sf) = s.surfaces.get_mut(id) {
            sf.popup = None;
        }
    }
);

#[cfg(test)]
mod tests;
