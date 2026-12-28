use fc_wire::{Rect, Size};
use podbag_ui::winit::platform::windows::WindowAttributesExtWindows;
use podbag_ui::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use podbag_ui::winit::window::{Window, WindowAttributes};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, VK_CAPITAL, VK_LBUTTON, VK_NUMLOCK, VK_RBUTTON,
};
use windows_sys::Win32::UI::Shell::{
    DefSubclassProc, RemoveWindowSubclass, SetCurrentProcessExplicitAppUserModelID,
    SetWindowSubclass,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{MA_NOACTIVATE, WM_MOUSEACTIVATE, WM_NCDESTROY};

pub(super) fn identity(key: &str) {
    let name: Vec<_> = key.encode_utf16().chain([0]).collect();
    // SAFETY: name is a live, terminated UTF-16 string.
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(name.as_ptr());
    }
}

fn handle(window: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(raw) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    Some(raw.hwnd.get() as HWND)
}

pub(super) fn attributes(
    mut attrs: WindowAttributes,
    _key: &str,
    parent: Option<&Window>,
) -> WindowAttributes {
    if let Some(hwnd) = parent.and_then(handle) {
        return attrs
            .with_owner_window(hwnd as isize)
            .with_skip_taskbar(true);
    }
    if !attrs.decorations {
        attrs = attrs.with_undecorated_shadow(true);
    }
    let icon = attrs.window_icon.clone();
    attrs.with_taskbar_icon(icon)
}

// SAFETY: only called by comctl32 for the HWND registered in created().
unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    if msg == WM_MOUSEACTIVATE {
        return MA_NOACTIVATE as LRESULT;
    }
    // SAFETY: comctl32 calls this subclass with the original message and
    // registration id on the thread which owns hwnd.
    unsafe {
        if msg == WM_NCDESTROY {
            RemoveWindowSubclass(hwnd, Some(popup_proc), id);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

pub(super) fn created(window: &Window, parent: Option<&Window>) {
    let Some(hwnd) = handle(window) else { return };
    let corner = if parent.is_some() {
        DWMWCP_ROUNDSMALL
    } else {
        DWMWCP_ROUND
    };
    // SAFETY: hwnd lives on this thread. The subclass stores no pointer and
    // removes itself at WM_NCDESTROY. DWM copies a single preference value.
    unsafe {
        if parent.is_some() {
            SetWindowSubclass(hwnd, Some(popup_proc), 1, 0);
        }
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            std::ptr::from_ref(&corner).cast(),
            size_of_val(&corner) as u32,
        );
    }
}

pub(super) fn room(window: &Window) -> Option<Rect> {
    let hwnd = handle(window)?;
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: hwnd comes from this live window. info has its declared size.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            return None;
        }
    }
    let work = info.rcWork;
    let at = window.inner_position().ok()?;
    let logical = |v: i32| (f64::from(v) / window.scale_factor()).round();
    Some(super::scene::room(
        logical(work.left - at.x) as i32,
        logical(work.top - at.y) as i32,
        Size {
            w: logical(work.right - work.left) as u16,
            h: logical(work.bottom - work.top) as u16,
        },
    ))
}

pub(super) fn locks() -> (bool, bool) {
    // SAFETY: GetKeyState accepts both of these virtual key codes.
    unsafe {
        (
            GetKeyState(VK_CAPITAL.into()) & 1 != 0,
            GetKeyState(VK_NUMLOCK.into()) & 1 != 0,
        )
    }
}

pub(super) fn dragging() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    // SAFETY: SM_SWAPBUTTON takes no pointer and only reads the primary-button setting.
    let swapped = unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 };
    let key = match super::input::primary_button(swapped) {
        podbag_ui::winit::event::MouseButton::Right => VK_RBUTTON,
        _ => VK_LBUTTON,
    };
    // SAFETY: both constants are physical virtual-key codes.
    unsafe { GetAsyncKeyState(key.into()) < 0 }
}

pub(super) fn clipboard_count() -> Option<u64> {
    // SAFETY: this reads a process-independent counter without opening the clipboard.
    let count = unsafe { windows_sys::Win32::System::DataExchange::GetClipboardSequenceNumber() };
    (count != 0).then_some(u64::from(count))
}
