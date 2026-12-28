use std::sync::OnceLock;

use fc_wire::{Rect, Size};
use podbag_ui::winit::platform::x11::{WindowAttributesExtX11, WindowType};
use podbag_ui::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use podbag_ui::winit::window::{Window, WindowAttributes};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, PropMode};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub(super) fn attributes(
    attrs: WindowAttributes,
    key: &str,
    parent: Option<&Window>,
) -> WindowAttributes {
    // winit uses the same name for WM_CLASS and the Wayland app_id.
    let attrs = attrs.with_name(key, key);
    if parent.is_some() {
        attrs
            .with_override_redirect(true)
            .with_x11_window_type(vec![WindowType::PopupMenu])
    } else {
        attrs
    }
}

fn xid(window: &Window) -> Option<u32> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Xlib(w) => u32::try_from(w.window).ok(),
        RawWindowHandle::Xcb(w) => Some(w.window.get()),
        _ => None,
    }
}

fn display() -> Option<&'static (RustConnection, usize)> {
    static X: OnceLock<Option<(RustConnection, usize)>> = OnceLock::new();
    X.get_or_init(|| x11rb::connect(None).ok()).as_ref()
}

// X11 ignores with_active(false). A user time of zero requests no
// automatic focus on the initial map.
pub(super) fn inactive(window: &Window) {
    let Some(id) = xid(window) else { return };
    let Some((x, _)) = display() else { return };
    if let Ok(cookie) = x.intern_atom(false, b"_NET_WM_USER_TIME")
        && let Ok(reply) = cookie.reply()
        && let Ok(set) =
            x.change_property32(PropMode::REPLACE, id, reply.atom, AtomEnum::CARDINAL, &[0])
    {
        let _ = set.check();
    }
}

pub(super) fn created(window: &Window, parent: Option<&Window>) {
    let Some(owner) = parent.and_then(xid) else {
        return;
    };
    let Some(id) = xid(window) else { return };
    let Some((x, _)) = display() else { return };
    let _ = x.change_property32(
        PropMode::REPLACE,
        id,
        AtomEnum::WM_TRANSIENT_FOR,
        AtomEnum::WINDOW,
        &[owner],
    );
    let _ = x.flush();
}

pub(super) fn room(window: &Window) -> Option<Rect> {
    xid(window)?;
    let (x, screen) = display()?;
    let root = x.setup().roots.get(*screen)?.root;
    let values = |name: &[u8], count: u32| {
        let atom = x.intern_atom(true, name).ok()?.reply().ok()?.atom;
        let reply = x
            .get_property(false, root, atom, AtomEnum::CARDINAL, 0, count)
            .ok()?
            .reply()
            .ok()?;
        Some(reply.value32()?.collect::<Vec<_>>())
    };
    let desktop = *values(b"_NET_CURRENT_DESKTOP", 1)?.first()? as usize;
    let work = values(b"_NET_WORKAREA", 4096)?;
    let area = work.get(desktop.checked_mul(4)?..)?.first_chunk::<4>()?;
    let at = window.inner_position().ok()?;
    let monitor = window.current_monitor()?;
    let m = monitor.position();
    let size = monitor.size();
    let left = m.x.max(area[0] as i32);
    let top = m.y.max(area[1] as i32);
    let right =
        m.x.saturating_add_unsigned(size.width)
            .min((area[0] as i32).saturating_add_unsigned(area[2]));
    let bottom =
        m.y.saturating_add_unsigned(size.height)
            .min((area[1] as i32).saturating_add_unsigned(area[3]));
    if right <= left || bottom <= top {
        return None;
    }
    let logical = |v: i32| (f64::from(v) / window.scale_factor()).round();
    Some(super::scene::room(
        logical(left.saturating_sub(at.x)) as i32,
        logical(top.saturating_sub(at.y)) as i32,
        Size {
            w: logical(right - left) as u16,
            h: logical(bottom - top) as u16,
        },
    ))
}

pub(super) fn clipboard_count() -> Option<u64> {
    use std::sync::atomic::{AtomicU64, Ordering};
    use x11rb::protocol::Event;
    use x11rb::protocol::xfixes::{ConnectionExt as _, SelectionEventMask as Mask};

    static WATCH: OnceLock<Option<u32>> = OnceLock::new();
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let (x, screen) = display()?;
    let clipboard = WATCH
        .get_or_init(|| {
            let root = x.setup().roots.get(*screen)?.root;
            let atom = x.intern_atom(false, b"CLIPBOARD").ok()?.reply().ok()?.atom;
            x.xfixes_query_version(2, 0).ok()?.reply().ok()?;
            let changes = Mask::SET_SELECTION_OWNER
                | Mask::SELECTION_WINDOW_DESTROY
                | Mask::SELECTION_CLIENT_CLOSE;
            x.xfixes_select_selection_input(root, atom, changes)
                .ok()?
                .check()
                .ok()?;
            Some(atom)
        })
        .as_ref()?;
    // The clipboard owner uses another X connection. Include its completed writes.
    x.get_input_focus().ok()?.reply().ok()?;
    while let Some(event) = x.poll_for_event().ok()? {
        if matches!(event, Event::XfixesSelectionNotify(e) if e.selection == *clipboard) {
            COUNT.fetch_add(1, Ordering::Relaxed);
        }
    }
    Some(COUNT.load(Ordering::Relaxed))
}
