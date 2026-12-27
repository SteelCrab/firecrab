use crate::session::{Jobs, Msg};
use crate::settings::reduced_motion;
use std::sync::Arc;

pub(crate) fn listen(jobs: &Jobs) {
    if let Jobs::Threads { send, .. } = jobs {
        let send = Arc::clone(send);
        on_focus(move || send(Msg::ReducedMotion(reduced_motion())));
    }
}

#[cfg(target_os = "macos")]
fn on_focus(focus: impl Fn() + Send + Sync + 'static) {
    use objc2_foundation::{NSNotification, NSNotificationCenter};
    let callback = block2::RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| focus());
    // SAFETY: AppKit posts this notification on the main thread. The center
    // retains the block, which owns its sender for the lifetime of the app.
    unsafe {
        NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
            Some(objc2_app_kit::NSWindowDidBecomeKeyNotification),
            None,
            None,
            &callback,
        );
    }
}

#[cfg(windows)]
fn on_focus(focus: impl Fn() + Send + Sync + 'static) {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EVENT_SYSTEM_FOREGROUND, WINEVENT_OUTOFCONTEXT,
    };
    static FOCUS: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
    extern "system" fn active(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
        if let Some(focus) = FOCUS.get() {
            focus();
        }
    }
    if FOCUS.set(Box::new(focus)).is_err() {
        return;
    }
    // SAFETY: This process alone receives its own foreground events on the UI
    // thread. The function and its sender live until that thread exits.
    unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            std::ptr::null_mut(),
            Some(active),
            std::process::id(),
            0,
            WINEVENT_OUTOFCONTEXT,
        );
    }
}
