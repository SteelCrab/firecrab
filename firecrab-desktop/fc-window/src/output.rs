use crate::Server;
use fc_wire::Size;
use wayland_protocols::xdg::xdg_output::zv1::server::{
    zxdg_output_manager_v1::{self, ZxdgOutputManagerV1},
    zxdg_output_v1::ZxdgOutputV1,
};
use wayland_server::protocol::wl_output::{self, WlOutput};
use wayland_server::{DisplayHandle, Resource};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WlOutput, _>(4, ());
    h.create_global::<Server, ZxdgOutputManagerV1, _>(3, ());
}

pub(crate) struct Output {
    pub size: Size,
    pub scale: u32,
    monitors: Vec<WlOutput>,
    logical: Vec<(ZxdgOutputV1, WlOutput)>,
}

impl Default for Output {
    fn default() -> Self {
        Self {
            size: Size { w: 1280, h: 800 },
            scale: 120,
            monitors: vec![],
            logical: vec![],
        }
    }
}

impl Output {
    fn describe(&self, output: &WlOutput) {
        let (w, h) = (i32::from(self.size.w), i32::from(self.size.h));
        output.geometry(
            0,
            0,
            w * 254 / 960,
            h * 254 / 960,
            wl_output::Subpixel::Unknown,
            "Firecrab".into(),
            "Display".into(),
            wl_output::Transform::Normal,
        );
        let scale = self.scale.div_ceil(120) as i32;
        output.mode(
            wl_output::Mode::Current | wl_output::Mode::Preferred,
            w * scale,
            h * scale,
            60000,
        );
        if output.version() >= 2 {
            output.scale(scale);
        }
    }

    fn logical(&self, obj: &ZxdgOutputV1) {
        obj.logical_position(0, 0);
        obj.logical_size(self.size.w.into(), self.size.h.into());
        if obj.version() < 3 {
            obj.done();
        }
    }
}

impl Server {
    pub(crate) fn screen(&mut self, size: Size, scale: u32) {
        let out = &mut self.output;
        out.size = size;
        out.scale = scale.clamp(1, 1920);
        for (obj, _) in &out.logical {
            out.logical(obj);
        }
        for monitor in &out.monitors {
            out.describe(monitor);
            if monitor.version() >= 2 {
                monitor.done();
            }
        }
        let ids: Vec<_> = self
            .surfaces
            .iter()
            .filter_map(|(id, s)| (s.parent.is_none() && s.state.scale == 0).then_some(*id))
            .collect();
        for id in ids {
            self.scale_tree(id);
            self.dirty(id);
        }
    }

    pub(crate) fn scale(&self, id: u32) -> u32 {
        self.root(id)
            .and_then(|n| self.surfaces.get(&self.toplevel(n).0))
            .map(|s| s.state.scale)
            .filter(|n| *n > 0)
            .unwrap_or(self.output.scale)
    }

    pub(crate) fn scale_tree(&self, id: u32) {
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        let scale = self.scale(id);
        if let Some(f) = &s.viewport.fractional {
            f.preferred_scale(scale);
        }
        if s.object.version() >= 6 {
            s.object.preferred_buffer_scale(scale.div_ceil(120) as i32);
        }
        for child in &s.stack {
            if *child != id {
                self.scale_tree(*child);
            }
        }
    }

    pub(crate) fn enter_output(&self, id: u32) {
        let Some(s) = self.surfaces.get(&id) else {
            return;
        };
        for o in &self.output.monitors {
            if o.id().same_client_as(&s.object.id()) {
                s.object.enter(o);
            }
        }
    }
}

global!(WlOutput, |s, obj| {
    s.output.describe(&obj);
    if obj.version() >= 4 {
        obj.name("FC-1".into());
        obj.description("Firecrab".into());
    }
    if obj.version() >= 2 {
        obj.done();
    }
    for surface in s
        .surfaces
        .values()
        .filter(|surf| !surf.image.bytes.is_empty() && obj.id().same_client_as(&surf.object.id()))
    {
        surface.object.enter(&obj);
    }
    s.output.monitors.push(obj);
});
requests!(WlOutput, (), |_s, _o, _r, _v, _i| {}, |s, o, _d| {
    s.output.monitors.retain(|v| v != o);
});

global!(ZxdgOutputManagerV1);
requests!(ZxdgOutputManagerV1, (), |s, _o, req, _d, init| {
    if let zxdg_output_manager_v1::Request::GetXdgOutput { id, output } = req {
        let logical = init.init(id, ());
        if logical.version() >= 2 {
            logical.name("FC-1".into());
            logical.description("Firecrab".into());
        }
        s.output.logical(&logical);
        if logical.version() >= 3 && output.version() >= 2 {
            output.done();
        }
        s.output.logical.push((logical, output));
    }
});
requests!(ZxdgOutputV1, (), |_s, _o, _r, _d, _i| {}, |s, o, _d| {
    s.output.logical.retain(|(v, _)| v != o);
});
