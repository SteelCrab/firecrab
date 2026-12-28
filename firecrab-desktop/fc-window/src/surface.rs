use wayland_protocols::xdg::shell::server::{xdg_surface::XdgSurface, xdg_toplevel::XdgToplevel};
use wayland_server::protocol::{
    wl_buffer::WlBuffer,
    wl_callback::WlCallback,
    wl_compositor::{self, WlCompositor},
    wl_region::{self, WlRegion},
    wl_subcompositor::{self, WlSubcompositor},
    wl_subsurface::{self, WlSubsurface},
    wl_surface::{self, WlSurface},
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::picture::{Area, Damage, Image, View};
use crate::presentation::{Feedback, discard};
use crate::{Server, number, shell::State, shm::Buffer};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WlCompositor, _>(6, ());
    h.create_global::<Server, WlSubcompositor, _>(1, ());
}

global!(WlCompositor);
global!(WlSubcompositor);

#[derive(Default)]
struct Pending {
    buffer: Option<Option<(WlBuffer, Buffer)>>,
    surface_damage: Damage,
    buffer_damage: Damage,
    callbacks: Vec<WlCallback>,
    feedback: Vec<Feedback>,
    input: Option<Option<Region>>,
    geometry: Option<Area>,
    view: Option<View>,
}

#[derive(Default, Clone)]
pub(crate) struct Region(Vec<(Area, bool)>);

impl Region {
    fn contains(&self, x: f64, y: f64) -> bool {
        self.0
            .iter()
            .rev()
            .find(|(area, _)| area.contains(x, y))
            .is_some_and(|(_, in_region)| *in_region)
    }
}

pub(crate) struct Surface {
    pub object: WlSurface,
    pub image: Image,
    pub view: View,
    pub damage: Damage,
    pub geometry: Option<Area>,
    pub xdg: Option<XdgSurface>,
    pub top: Option<XdgToplevel>,
    pub popup: Option<crate::popup::Popup>,
    pub state: State,
    pub shell: crate::shell::Window,
    pub parent: Option<u32>,
    pub stack: Vec<u32>,
    pub pos: (i32, i32),
    pub callbacks: Vec<WlCallback>,
    pub feedback: Vec<Feedback>,
    pub viewport: crate::viewport::Viewport,
    pending: Pending,
    cached: Option<Pending>,
    input: Option<Region>,
    sync: bool,
    next_pos: Option<(i32, i32)>,
    next_stack: Option<Vec<u32>>,
}

impl Surface {
    pub(crate) fn new(object: WlSurface, id: u32) -> Self {
        Self {
            object,
            image: Image::default(),
            view: View::default(),
            damage: Damage::default(),
            geometry: None,
            xdg: None,
            top: None,
            popup: None,
            state: State::default(),
            shell: crate::shell::Window::default(),
            parent: None,
            stack: vec![id],
            pos: (0, 0),
            callbacks: vec![],
            pending: Pending::default(),
            cached: None,
            feedback: vec![],
            viewport: Default::default(),
            input: None,
            sync: false,
            next_pos: None,
            next_stack: None,
        }
    }

    pub fn bounds(&self) -> Area {
        self.view.bounds(&self.image)
    }

    pub fn accepts(&self, x: f64, y: f64) -> bool {
        self.bounds().contains(x, y) && self.input.as_ref().is_none_or(|r| r.contains(x, y))
    }

    pub fn geometry(&mut self, area: Area) {
        self.pending.geometry = Some(area);
    }

    pub fn next_view(&mut self) -> &mut View {
        let previous = self
            .cached
            .as_ref()
            .and_then(|c| c.view)
            .unwrap_or(self.view);
        self.pending.view.get_or_insert(previous)
    }

    pub fn feedback_request(&mut self, f: Feedback) {
        if self.pending.feedback.len() >= 128 {
            f.discarded();
        } else {
            self.pending.feedback.push(f);
        }
    }

    fn cache(&mut self) {
        let mut next = std::mem::take(&mut self.pending);
        if let Some(old) = self.cached.take() {
            match (next.buffer.as_ref(), old.buffer) {
                (None, b) => next.buffer = b,
                (_, Some(Some((buffer, _)))) if buffer.is_alive() => buffer.release(),
                _ => {}
            }
            next.surface_damage.extend(old.surface_damage);
            next.buffer_damage.extend(old.buffer_damage);
            next.callbacks.extend(old.callbacks);
            discard(old.feedback);
            next.geometry = next.geometry.or(old.geometry);
            next.view = next.view.or(old.view);
            next.input = next.input.or(old.input);
        }
        self.cached = Some(next);
    }

    fn apply(&mut self, used: &mut usize) -> bool {
        let Some(next) = self.cached.take() else {
            return true;
        };
        if let Some(input) = next.input {
            self.input = input;
        }
        if let Some(geometry) = next.geometry {
            self.geometry = Some(geometry);
        }
        let mut redraw = false;
        if let Some(view) = next.view {
            redraw = view != self.view;
            self.view = view;
        }
        self.callbacks.extend(next.callbacks);
        discard(std::mem::replace(&mut self.feedback, next.feedback));
        match next.buffer {
            Some(Some((resource, buffer))) => {
                let changed = (self.image.w, self.image.h) != (buffer.w, buffer.h);
                if changed {
                    let count = buffer.w as usize * buffer.h as usize;
                    let total = *used - self.image.bytes.len() / 4 + count;
                    if total > fc_wire::MAX_TOTAL_PIXELS {
                        self.object
                            .post_error(wl_surface::Error::InvalidSize, "surface memory limit");
                        return false;
                    }
                    *used = total;
                    self.image = Image {
                        w: buffer.w,
                        h: buffer.h,
                        bytes: vec![0; count * 4],
                    };
                }
                let mut damage = Damage::default();
                if changed || redraw {
                    damage.add(self.image.bounds());
                } else {
                    for r in next.buffer_damage.0 {
                        damage.add(r.clip(self.image.bounds()));
                    }
                    for r in next.surface_damage.0 {
                        damage.add(self.view.buffer_damage(&self.image, r));
                    }
                }
                let copied = buffer.copy(&mut self.image, &damage.0);
                if resource.is_alive() {
                    resource.release();
                }
                if copied.is_err() {
                    self.object
                        .post_error(wl_surface::Error::InvalidSize, "unreadable buffer");
                    return false;
                }
                for area in damage.0 {
                    self.damage.add(self.view.logical_damage(&self.image, area));
                }
            }
            Some(None) => {
                *used -= self.image.bytes.len() / 4;
                self.image = Image::default();
            }
            None => {}
        }
        if !self.viewport.valid(self.view, &self.image) {
            return false;
        }
        if redraw {
            self.damage.add(self.bounds());
        }
        true
    }
}

impl Server {
    pub(crate) fn root(&self, mut id: u32) -> Option<u32> {
        for _ in 0..64 {
            match self.surfaces.get(&id)?.parent {
                Some(parent) => id = parent,
                None => return Some(id),
            }
        }
        None
    }

    fn synced(&self, mut id: u32) -> bool {
        while let Some(s) = self.surfaces.get(&id) {
            let Some(parent) = s.parent else {
                break;
            };
            if s.sync {
                return true;
            }
            id = parent;
        }
        false
    }

    fn commit(&mut self, id: u32) {
        let Some(s) = self.surfaces.get_mut(&id) else {
            return;
        };
        // A commit can cross popup_done on the wire.
        if s.popup.as_ref().is_some_and(|p| p.dismissed) {
            let pending = std::mem::take(&mut s.pending);
            if let Some(Some((buffer, _))) = pending.buffer
                && buffer.is_alive()
            {
                buffer.release();
            }
            discard(pending.feedback);
            return;
        }
        if s.xdg.is_some() && !s.shell.acked && matches!(s.pending.buffer, Some(Some(_))) {
            s.object.post_error(3u32, "buffer before configure");
            return;
        }
        s.cache();
        if !self.synced(id) {
            self.apply_tree(id, false);
        }
    }

    fn apply_tree(&mut self, id: u32, inherited: bool) {
        let Some(s) = self.surfaces.get_mut(&id) else {
            return;
        };
        let was_mapped = !s.image.bytes.is_empty();
        if !s.apply(&mut self.pixels) {
            return;
        }
        if let Some(stack) = s.next_stack.take() {
            s.stack = stack;
        }
        let children = s.stack.clone();
        let mapped = !s.image.bytes.is_empty();
        if was_mapped && !mapped {
            self.unmap(id);
        }
        if !was_mapped && mapped {
            self.enter_output(id);
        }
        self.initial_configure(id);
        self.cursor_picture(id);
        for child in children.into_iter().filter(|c| *c != id) {
            let Some(sub) = self.surfaces.get_mut(&child) else {
                continue;
            };
            if let Some(pos) = sub.next_pos.take() {
                sub.pos = pos;
            }
            if inherited || sub.sync {
                self.apply_tree(child, true);
            }
        }
        self.dirty(id);
    }

    fn detach(&mut self, id: u32) {
        let Some(s) = self.surfaces.get_mut(&id) else {
            return;
        };
        let Some(parent) = s.parent.take() else {
            return;
        };
        s.sync = false;
        if let Some(p) = self.surfaces.get_mut(&parent) {
            p.stack.retain(|c| *c != id);
            if let Some(stack) = &mut p.next_stack {
                stack.retain(|c| *c != id);
            }
        }
        self.dirty(parent);
    }

    fn remove(&mut self, id: u32) {
        self.detach(id);
        self.unmap(id);
        if let Some(s) = self.surfaces.remove(&id) {
            discard(s.pending.feedback);
            if let Some(c) = s.cached {
                discard(c.feedback);
            }
            discard(s.feedback);
            self.pixels -= s.image.bytes.len() / 4;
            for child in s.stack {
                if let Some(c) = self.surfaces.get_mut(&child) {
                    c.parent = None;
                }
            }
        }
    }

    fn reorder(&mut self, id: u32, sibling: u32, above: bool) -> bool {
        if sibling == id {
            return false;
        }
        let Some(parent) = self.surfaces.get(&id).and_then(|s| s.parent) else {
            return false;
        };
        let Some(p) = self.surfaces.get_mut(&parent) else {
            return false;
        };
        let order = p.next_stack.get_or_insert_with(|| p.stack.clone());
        if !order.contains(&sibling) {
            return false;
        }
        order.retain(|n| *n != id);
        if let Some(i) = order.iter().position(|n| *n == sibling) {
            order.insert(i + usize::from(above), id);
        }
        true
    }
}

requests!(WlCompositor, (), |s, object, req, _d, init| {
    match req {
        wl_compositor::Request::CreateSurface { id } => {
            let n = s.serial();
            let surface = init.init(id, n);
            if s.surfaces.len() >= 1024 {
                object.post_error(0u32, "surface limit");
                return;
            }
            s.surfaces.insert(n, Surface::new(surface, n));
        }
        wl_compositor::Request::CreateRegion { id } => {
            let n = s.serial();
            init.init(id, n);
            s.regions.insert(n, Region::default());
        }
        _ => {}
    }
});

requests!(
    WlRegion,
    u32,
    |s, object, req, id, _i| {
        let (x, y, w, h, add) = match req {
            wl_region::Request::Add {
                x,
                y,
                width,
                height,
            } => (x, y, width, height, true),
            wl_region::Request::Subtract {
                x,
                y,
                width,
                height,
            } => (x, y, width, height, false),
            _ => return,
        };
        if let Some(region) = s.regions.get_mut(id) {
            if region.0.len() < 1024 {
                region.0.push((Area::new(x, y, w, h), add));
            } else {
                object.post_error(0u32, "region limit");
            }
        }
    },
    |s, _o, id| {
        s.regions.remove(id);
    }
);

requests!(
    WlSurface,
    u32,
    |s, object, req, id, init| {
        use wl_surface::Request::*;
        let Some(surface) = s.surfaces.get_mut(id) else {
            return;
        };
        match req {
            Attach { buffer, .. } => {
                surface.pending.buffer =
                    Some(buffer.and_then(|b| Some((b.clone(), b.data::<Buffer>()?.clone()))));
            }
            Damage {
                x,
                y,
                width,
                height,
            } => {
                surface
                    .pending
                    .surface_damage
                    .add(Area::new(x, y, width, height));
            }
            DamageBuffer {
                x,
                y,
                width,
                height,
            } => {
                surface
                    .pending
                    .buffer_damage
                    .add(Area::new(x, y, width, height));
            }
            SetInputRegion { region } => {
                surface.pending.input =
                    Some(region.and_then(|r| s.regions.get(&number(&r)).cloned()));
            }
            Frame { callback } => {
                let callback = init.init(callback, ());
                let cached = surface.cached.as_ref().map_or(0, |c| c.callbacks.len());
                if surface.callbacks.len() + surface.pending.callbacks.len() + cached >= 1024 {
                    object.post_error(0u32, "callback limit");
                } else {
                    surface.pending.callbacks.push(callback);
                }
            }
            SetBufferScale { scale } if (1..=64).contains(&scale) => {
                surface.next_view().scale = scale
            }
            SetBufferScale { .. } => {
                object.post_error(wl_surface::Error::InvalidScale, "invalid scale")
            }
            SetBufferTransform {
                transform: WEnum::Value(transform),
            } => surface.next_view().transform = transform as u32,
            SetBufferTransform { .. } => {
                object.post_error(wl_surface::Error::InvalidTransform, "invalid transform")
            }
            Commit => s.commit(*id),
            _ => {}
        }
    },
    |s, _o, id| {
        s.remove(*id);
    }
);

requests!(WlCallback, (), |_s, _o, _req, _id, _i| {});

requests!(WlSubcompositor, (), |s, obj, req, _d, init| {
    if let wl_subcompositor::Request::GetSubsurface {
        id,
        surface,
        parent,
    } = req
    {
        let n = number(&surface);
        let p = number(&parent);
        init.init(id, n);
        if s.root(p).is_none_or(|root| root == n)
            || s.surfaces
                .get(&n)
                .is_none_or(|v| v.xdg.is_some() || v.parent.is_some())
        {
            obj.post_error(wl_subcompositor::Error::BadSurface, "invalid subsurface");
            return;
        }
        if let Some(child) = s.surfaces.get_mut(&n) {
            child.parent = Some(p);
            child.sync = true;
        }
        if let Some(parent) = s.surfaces.get_mut(&p) {
            parent.stack.push(n);
            if let Some(stack) = &mut parent.next_stack {
                stack.push(n);
            }
        }
        s.scale_tree(n);
    }
});

requests!(
    WlSubsurface,
    u32,
    |s, obj, req, id, _i| {
        use wl_subsurface::Request::*;
        let Some(child) = s.surfaces.get_mut(id) else {
            return;
        };
        match req {
            SetPosition { x, y } => {
                child.next_pos = Some((x.clamp(-32768, 32768), y.clamp(-32768, 32768)))
            }
            PlaceAbove { sibling } => {
                if !s.reorder(*id, number(&sibling), true) {
                    obj.post_error(0u32, "invalid sibling");
                }
            }
            PlaceBelow { sibling } => {
                if !s.reorder(*id, number(&sibling), false) {
                    obj.post_error(0u32, "invalid sibling");
                }
            }
            SetSync => child.sync = true,
            SetDesync => {
                child.sync = false;
                if !s.synced(*id) {
                    s.apply_tree(*id, false);
                }
            }
            _ => {}
        }
    },
    |s, _o, id| {
        s.detach(*id);
    }
);
