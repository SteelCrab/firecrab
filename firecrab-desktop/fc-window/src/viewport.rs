use wayland_protocols::wp::{
    fractional_scale::v1::server::{
        wp_fractional_scale_manager_v1::{self, WpFractionalScaleManagerV1},
        wp_fractional_scale_v1::WpFractionalScaleV1,
    },
    viewporter::server::{
        wp_viewport::{self, WpViewport},
        wp_viewporter::{self, WpViewporter},
    },
};
use wayland_server::{DisplayHandle, Resource};

use crate::{
    Server, number,
    picture::{Image, View},
};

pub fn register(h: &DisplayHandle) {
    h.create_global::<Server, WpViewporter, _>(1, ());
    h.create_global::<Server, WpFractionalScaleManagerV1, _>(1, ());
}

#[derive(Default)]
pub(crate) struct Viewport {
    pub viewport: Option<WpViewport>,
    pub fractional: Option<WpFractionalScaleV1>,
}

impl Viewport {
    pub fn valid(&self, view: View, image: &Image) -> bool {
        let (Some(object), Some([x, y, w, h])) = (&self.viewport, view.source) else {
            return true;
        };
        if view.destination.is_none() && (w.fract() != 0. || h.fract() != 0.) {
            object.post_error(
                wp_viewport::Error::BadSize,
                "fractional source needs a destination",
            );
            return false;
        }
        let scale = view.scale.max(1) as f64;
        let (width, height) = if view.transform.is_multiple_of(2) {
            (image.w, image.h)
        } else {
            (image.h, image.w)
        };
        if !image.bytes.is_empty()
            && ((x + w) * scale > f64::from(width) || (y + h) * scale > f64::from(height))
        {
            object.post_error(wp_viewport::Error::OutOfBuffer, "source outside buffer");
            return false;
        }
        true
    }
}

global!(WpViewporter);
requests!(WpViewporter, (), |s, o, req, _d, init| {
    if let wp_viewporter::Request::GetViewport { id, surface } = req {
        let n = number(&surface);
        let viewport = init.init(id, n);
        if let Some(sf) = s.surfaces.get_mut(&n)
            && sf.viewport.viewport.replace(viewport).is_some()
        {
            o.post_error(wp_viewporter::Error::ViewportExists, "duplicate viewport");
        }
    }
});
requests!(WpViewport, u32, |s, obj, req, n, _init| {
    use wp_viewport::Request::*;
    let Some(sf) = s.surfaces.get_mut(n) else {
        if !matches!(req, Destroy) {
            obj.post_error(wp_viewport::Error::NoSurface, "dead surface");
        }
        return;
    };
    let view = sf.next_view();
    match req {
        SetSource {
            x,
            y,
            width,
            height,
        } => {
            let src = [x, y, width, height];
            if src == [-1.; 4] {
                view.source = None;
            } else if x >= 0. && y >= 0. && width > 0. && height > 0. {
                view.source = Some(src);
            } else {
                obj.post_error(wp_viewport::Error::BadValue, "invalid source");
            }
        }
        SetDestination { width, height } => {
            if width == -1 && height == -1 {
                view.destination = None;
            } else if (1..=65535).contains(&width) && (1..=65535).contains(&height) {
                view.destination = Some((width, height));
            } else {
                obj.post_error(wp_viewport::Error::BadValue, "invalid destination");
            }
        }
        Destroy => {
            view.source = None;
            view.destination = None;
            sf.viewport.viewport = None;
        }
        _ => {}
    }
});

global!(WpFractionalScaleManagerV1);
requests!(WpFractionalScaleManagerV1, (), |s, o, req, _d, init| {
    if let wp_fractional_scale_manager_v1::Request::GetFractionalScale { id, surface } = req {
        let n = number(&surface);
        let scale = init.init(id, n);
        scale.preferred_scale(s.scale(n));
        if let Some(sf) = s.surfaces.get_mut(&n)
            && sf.viewport.fractional.replace(scale).is_some()
        {
            o.post_error(0u32, "duplicate fractional scale");
        }
    }
});
requests!(
    WpFractionalScaleV1,
    u32,
    |_s, _o, _r, _d, _i| {},
    |s, _o, n| {
        if let Some(sf) = s.surfaces.get_mut(n) {
            sf.viewport.fractional = None;
        }
    }
);
