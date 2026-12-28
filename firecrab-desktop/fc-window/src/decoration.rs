use wayland_protocols::xdg::activation::v1::server::{
    xdg_activation_token_v1::{self, XdgActivationTokenV1},
    xdg_activation_v1::{self, XdgActivationV1},
};
use wayland_protocols::xdg::decoration::zv1::server::{
    zxdg_decoration_manager_v1::{self, ZxdgDecorationManagerV1},
    zxdg_toplevel_decoration_v1::{self, Mode, ZxdgToplevelDecorationV1},
};
use wayland_server::{DisplayHandle, Resource, WEnum};

use crate::{Server, number};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, ZxdgDecorationManagerV1, _>(1, ());
    h.create_global::<Server, XdgActivationV1, _>(1, ());
}

pub(crate) struct Decoration {
    pub object: ZxdgToplevelDecorationV1,
    pub mode: Mode,
    pub configured: bool,
}

impl Decoration {
    pub fn configure(&mut self) {
        if !self.configured {
            self.object.configure(self.mode);
            self.configured = true;
        }
    }
}

global!(ZxdgDecorationManagerV1);
requests!(ZxdgDecorationManagerV1, (), |s, obj, req, _d, init| {
    if let zxdg_decoration_manager_v1::Request::GetToplevelDecoration { id, toplevel } = req {
        let n = number(&toplevel);
        let object = init.init(id, n);
        let Some(sf) = s.surfaces.get_mut(&n) else {
            obj.post_error(0u32, "dead toplevel");
            return;
        };
        if sf.shell.decoration.is_some() {
            obj.post_error(0u32, "duplicate decoration");
            return;
        }
        sf.shell.decoration = Some(Decoration {
            object,
            mode: Mode::ServerSide,
            configured: false,
        });
        sf.shell.frame = true;
        if sf.shell.configured {
            s.configure(n);
        }
    }
});

requests!(
    ZxdgToplevelDecorationV1,
    u32,
    |s, obj, req, id, _init| {
        use zxdg_toplevel_decoration_v1::Request::*;
        let Some(sf) = s.surfaces.get_mut(id) else {
            return;
        };
        let Some(d) = sf.shell.decoration.as_mut() else {
            return;
        };
        let mode = match req {
            SetMode {
                mode: WEnum::Value(mode),
            } => mode,
            UnsetMode => Mode::ServerSide,
            SetMode { .. } => {
                obj.post_error(0u32, "unknown mode");
                return;
            }
            _ => return,
        };
        d.mode = mode;
        d.configured = false;
        sf.shell.frame = mode == Mode::ServerSide;
        if sf.shell.configured {
            s.configure(*id);
        }
    },
    |s, _o, id| {
        if let Some(sf) = s.surfaces.get_mut(id) {
            sf.shell.decoration = None;
            sf.shell.frame = false;
        }
    }
);

global!(XdgActivationV1);
requests!(XdgActivationV1, (), |s, _o, req, _d, init| {
    match req {
        xdg_activation_v1::Request::GetActivationToken { id } => {
            init.init(id, ());
        }
        xdg_activation_v1::Request::Activate { token, surface } => {
            if let Some(i) = s.tokens.iter().position(|v| v == &token) {
                s.tokens.remove(i);
                s.ask(number(&surface), fc_wire::What::Attention, None);
            }
        }
        _ => {}
    }
});
requests!(XdgActivationTokenV1, (), |s, obj, req, _d, _init| {
    if let xdg_activation_token_v1::Request::Commit = req {
        let token = format!("fc-{}", s.serial());
        if s.tokens.len() >= 64 {
            s.tokens.pop_front();
        }
        s.tokens.push_back(token.clone());
        obj.done(token);
    }
});
