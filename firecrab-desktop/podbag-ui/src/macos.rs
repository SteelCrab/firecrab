//! macOS: what winit does not report. A click on the Dock icon of a running app
//! ("reopen") reaches the app delegate only, so the delegate winit installs gets
//! `applicationShouldHandleReopen:hasVisibleWindows:`, which calls back here.

use std::ffi::CStr;
use std::sync::Mutex;

use objc2::encode::Encode;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::sel;
use objc2_app_kit::{NSEventType, NSView, NSWindowButton};
use objc2_foundation::{NSUserDefaults, ns_string};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

fn content_view(window: &Window) -> Option<&NSView> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: winit owns this flipped content view. The event loop calls us on the
    // main thread while the window is alive.
    Some(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
}

/// Rightmost traffic light in the content view's top-left coordinate system.
pub(crate) fn titlebar_controls(window: &Window) -> Option<crate::Rect> {
    let view = content_view(window)?;
    let window = view.window()?;
    let button = window.standardWindowButton(NSWindowButton::ZoomButton)?;
    if button.isHiddenOrHasHiddenAncestor() {
        return None;
    }
    let frame = view.convertRect_fromView(button.bounds(), Some(&button));
    Some(crate::Rect::new(
        frame.origin.x as f32,
        frame.origin.y as f32,
        frame.size.width as f32,
        frame.size.height as f32,
    ))
}

/// The empty part of the toolbar gets the normal title bar gestures.
pub(crate) fn titlebar_press(window: &Window) {
    let Some(native) = content_view(window).and_then(NSView::window) else {
        return;
    };
    let Some(event) = native.currentEvent() else {
        return;
    };
    if event.r#type() != NSEventType::LeftMouseDown {
        return;
    }
    if event.clickCount() != 2 {
        native.performWindowDragWithEvent(&event);
        return;
    }
    let action = NSUserDefaults::standardUserDefaults()
        .stringForKey(ns_string!("AppleActionOnDoubleClick"))
        .map(|s| s.to_string());
    match action.as_deref() {
        Some("Minimize") => native.performMiniaturize(None),
        Some("Fill") => {
            // AppKit's Fill action applies the system tiling margins, including on
            // repeated clicks. Older versions that lack it fall back to Zoom.
            // SAFETY: this is a window action taking a nullable sender. The responder
            // chain checks whether the selector is supported before dispatching it.
            if !unsafe { native.tryToPerform_with(sel!(_zoomFill:), None) } {
                native.performZoom(None);
            }
        }
        None | Some("Maximize") => native.performZoom(None),
        _ => {}
    }
}

type Callback = Box<dyn Fn() + Send>;

static REOPEN: Mutex<Option<Callback>> = Mutex::new(None);

extern "C-unwind" fn should_handle_reopen(
    _this: *mut AnyObject,
    _cmd: Sel,
    _app: *mut AnyObject,
    _has_visible_windows: Bool,
) -> Bool {
    if let Some(f) = REOPEN.lock().unwrap_or_else(|p| p.into_inner()).as_ref() {
        f();
    }
    // Handled: AppKit does nothing more.
    Bool::NO
}

/// Call `f` on each reopen. Call it after the event loop exists (winit has made its
/// delegate class then).
pub(crate) fn on_reopen(f: impl Fn() + Send + 'static) {
    *REOPEN.lock().unwrap_or_else(|p| p.into_inner()) = Some(Box::new(f));
    const DELEGATE: &CStr = c"WinitApplicationDelegate";
    let Some(class) = AnyClass::get(DELEGATE) else {
        return;
    };
    let types = format!(
        "{}{}{}{}{}\0",
        Bool::ENCODING,
        <*mut AnyObject>::ENCODING,
        Sel::ENCODING,
        <*mut AnyObject>::ENCODING,
        Bool::ENCODING
    );
    type Method = extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, Bool) -> Bool;
    let method: Method = should_handle_reopen;
    // SAFETY: the types string describes `method`'s signature; adding a method to a
    // registered class is allowed, and it fails harmlessly if the class has one.
    unsafe {
        let imp: Imp = std::mem::transmute::<Method, Imp>(method);
        objc2::ffi::class_addMethod(
            class as *const AnyClass as *mut AnyClass,
            sel!(applicationShouldHandleReopen:hasVisibleWindows:),
            imp,
            types.as_ptr().cast(),
        );
    }
}
