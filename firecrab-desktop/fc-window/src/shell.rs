use fc_wire::{Edge, Guest, Rect, Size, What};
use wayland_protocols::xdg::shell::server::{
    xdg_surface::{self, XdgSurface},
    xdg_toplevel::{self, XdgToplevel},
    xdg_wm_base::{self, XdgWmBase},
};
use wayland_server::{DisplayHandle, Resource};

use crate::{Server, number, picture::Area, size};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, XdgWmBase, _>(6, ());
}

#[derive(Clone, Copy, Default)]
pub(crate) struct State {
    pub size: Option<Size>,
    pub scale: u32,
    pub active: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub asleep: bool,
    pub room: Rect,
}

#[derive(Default)]
pub(crate) struct Window {
    pub acked: bool,
    pub configured: bool,
    pub sent: Option<Guest>,
    pub frame: bool,
    pub decoration: Option<crate::decoration::Decoration>,
    pub asks: Vec<Guest>,
    pub pending: Vec<u32>,
    title: String,
    app: String,
    parent: Option<u32>,
    min: Size,
    max: Size,
}

impl Window {
    pub fn packet(&self, id: u32) -> Guest {
        Guest::Window {
            id,
            title: self.title.clone(),
            app: self.app.clone(),
            parent: self.parent,
            frame: self.frame,
            min: self.min,
            max: self.max,
        }
    }
}

impl Server {
    pub(crate) fn ask(&mut self, id: u32, what: What, edge: Option<Edge>) {
        let Some(sf) = self.surfaces.get_mut(&id) else {
            return;
        };
        if sf.top.is_none() {
            return;
        }
        let request = Guest::Ask { id, what, edge };
        if sf.shell.sent.is_some() {
            self.packets.push_back(request);
        } else if sf.shell.asks.len() < 16 {
            sf.shell.asks.push(request);
        }
    }

    pub(crate) fn initial_configure(&mut self, id: u32) {
        if self
            .surfaces
            .get(&id)
            .is_some_and(|s| s.popup.is_some() && !s.shell.configured)
        {
            self.scale_tree(id);
            self.place(id, None);
        }
        if self
            .surfaces
            .get(&id)
            .is_some_and(|s| s.top.is_some() && !s.shell.configured)
        {
            self.scale_tree(id);
            self.configure(id);
        }
    }

    pub(crate) fn configure(&mut self, id: u32) {
        use xdg_toplevel::{State as Flag, WmCapabilities as Can};
        let serial = self.serial();
        let Some(s) = self.surfaces.get_mut(&id) else {
            return;
        };
        let (Some(top), Some(xdg)) = (&s.top, &s.xdg) else {
            return;
        };
        if !s.shell.configured {
            if top.version() >= 5 {
                top.wm_capabilities(
                    [Can::Maximize, Can::Minimize, Can::Fullscreen]
                        .into_iter()
                        .flat_map(|v| (v as u32).to_ne_bytes())
                        .collect(),
                );
            }
            if top.version() >= 4 {
                top.configure_bounds(self.output.size.w.into(), self.output.size.h.into());
            }
        }
        if let Some(d) = &mut s.shell.decoration {
            d.configure();
        }
        let mut flags = vec![];
        if top.version() >= 2 {
            flags.extend([
                Flag::TiledLeft,
                Flag::TiledRight,
                Flag::TiledTop,
                Flag::TiledBottom,
            ]);
        }
        if s.state.active {
            flags.push(Flag::Activated);
        }
        if s.state.maximized {
            flags.push(Flag::Maximized);
        }
        if s.state.fullscreen {
            flags.push(Flag::Fullscreen);
        }
        let size = s.state.size.unwrap_or_default();
        top.configure(
            size.w.into(),
            size.h.into(),
            flags
                .into_iter()
                .flat_map(|v| (v as u32).to_ne_bytes())
                .collect(),
        );
        xdg.configure(serial);
        s.shell.configured = true;
        if s.shell.pending.len() >= 256 {
            s.shell.pending.remove(0);
        }
        s.shell.pending.push(serial);
    }
}

global!(XdgWmBase);
requests!(XdgWmBase, (), |s, obj, req, _d, init| {
    match req {
        xdg_wm_base::Request::GetXdgSurface { id, surface } => {
            let n = number(&surface);
            let xdg = init.init(id, n);
            if let Some(sf) = s.surfaces.get_mut(&n)
                && sf.xdg.is_none()
                && sf.parent.is_none()
                && sf.image.bytes.is_empty()
            {
                sf.xdg = Some(xdg);
            } else {
                obj.post_error(xdg_wm_base::Error::Role, "surface already has a role");
            }
        }
        xdg_wm_base::Request::CreatePositioner { id } => {
            let n = s.serial();
            init.init(id, n);
            s.positioners.insert(n, crate::popup::Positioner::default());
        }
        _ => {}
    }
});

requests!(
    XdgSurface,
    u32,
    |s, object, req, id, init| {
        if matches!(req, xdg_surface::Request::GetToplevel { .. })
            && s.surfaces.values().filter(|v| v.top.is_some()).count() >= fc_wire::MAX_WINDOWS
        {
            object.post_error(0u32, "window limit");
            return;
        }
        let Some(sf) = s.surfaces.get_mut(id) else {
            object.post_error(0u32, "dead surface");
            return;
        };
        match req {
            xdg_surface::Request::GetToplevel { id: new } => {
                let top = init.init(new, *id);
                if sf.top.is_some() || sf.popup.is_some() {
                    object.post_error(xdg_surface::Error::AlreadyConstructed, "duplicate role");
                } else {
                    sf.top = Some(top);
                }
            }
            xdg_surface::Request::GetPopup {
                id: new,
                parent,
                positioner,
            } => {
                let popup = init.init(new, *id);
                s.new_popup(*id, popup, parent.as_ref().map(number), number(&positioner));
            }
            xdg_surface::Request::SetWindowGeometry {
                x,
                y,
                width,
                height,
            } => {
                if width <= 0 || height <= 0 {
                    object.post_error(xdg_surface::Error::InvalidSize, "invalid geometry");
                } else {
                    sf.geometry(Area::new(x, y, width, height));
                }
            }
            xdg_surface::Request::AckConfigure { serial } => {
                if let Some(i) = sf.shell.pending.iter().position(|&n| n == serial) {
                    sf.shell.pending.drain(..=i);
                    sf.shell.acked = true;
                } else {
                    object.post_error(xdg_surface::Error::InvalidSerial, "unknown configure");
                }
            }
            _ => {}
        }
    },
    |s, _o, id| {
        s.unmap(*id);
        if let Some(sf) = s.surfaces.get_mut(id) {
            sf.xdg = None;
        }
    }
);

requests!(
    XdgToplevel,
    u32,
    |s, _obj, req, id, _init| {
        use xdg_toplevel::Request::*;
        let Some(sf) = s.surfaces.get_mut(id) else {
            return;
        };
        match req {
            Move { serial, .. } if serial == s.seat.button_serial => {
                return s.ask(*id, What::Move, None);
            }
            Resize { serial, edges, .. } if serial == s.seat.button_serial => {
                use xdg_toplevel::ResizeEdge as R;
                let Ok(edge) = edges.into_result() else {
                    return;
                };
                let edge = match edge {
                    R::Top => Edge::Top,
                    R::Bottom => Edge::Bottom,
                    R::Left => Edge::Left,
                    R::Right => Edge::Right,
                    R::TopLeft => Edge::TopLeft,
                    R::TopRight => Edge::TopRight,
                    R::BottomLeft => Edge::BottomLeft,
                    R::BottomRight => Edge::BottomRight,
                    _ => return,
                };
                return s.ask(*id, What::Resize, Some(edge));
            }
            SetMaximized => return s.ask(*id, What::Maximize, None),
            UnsetMaximized if sf.state.maximized => return s.ask(*id, What::Restore, None),
            SetFullscreen { .. } => return s.ask(*id, What::Fullscreen, None),
            UnsetFullscreen if sf.state.fullscreen => return s.ask(*id, What::Window, None),
            SetMinimized => return s.ask(*id, What::Minimize, None),
            SetTitle { title } => sf.shell.title = title.chars().take(1024).collect(),
            SetAppId { app_id } => sf.shell.app = app_id.chars().take(512).collect(),
            SetParent { parent } => {
                sf.shell.parent = parent.as_ref().map(number).filter(|n| n != id)
            }
            SetMaxSize { width, height } => sf.shell.max = size(width, height),
            SetMinSize { width, height } => sf.shell.min = size(width, height),
            _ => return,
        }
        s.dirty(*id);
    },
    |s, _obj, id| {
        s.unmap(*id);
        if let Some(sf) = s.surfaces.get_mut(id) {
            sf.top = None;
            sf.shell = Window::default();
        }
    }
);
