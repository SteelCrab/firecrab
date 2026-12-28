use fc_wire::{Edge, Rect, Size};
use objc2::encode::Encode;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, Bool, Imp, Sel};
use objc2::{AnyThread, MainThreadMarker, sel};
use objc2_app_kit::{
    NSApplication, NSEvent, NSEventModifierFlags, NSEventType, NSImage, NSView, NSWindow,
};
use objc2_foundation::{NSData, NSPoint, NSRect};
use objc2_quartz_core::{CALayer, kCAGravityBottomLeft, kCAGravityTopLeft};
use podbag_ui::winit::event_loop::EventLoopBuilder;
use podbag_ui::winit::platform::macos::{
    ActivationPolicy, EventLoopBuilderExtMacOS, WindowAttributesExtMacOS,
};
use podbag_ui::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use podbag_ui::winit::window::{Window, WindowAttributes};

use super::Wake;

pub(super) fn prepare(builder: &mut EventLoopBuilder<Wake>, preview: bool) {
    builder
        .with_default_menu(false)
        .with_activate_ignoring_other_apps(false);
    if preview {
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
}

pub(super) fn identity(png: &[u8]) {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &NSData::with_bytes(png)) {
        // SAFETY: the event loop owns NSApplication on this thread. The setter retains the image.
        unsafe {
            NSApplication::sharedApplication(main).setApplicationIconImage(Some(&icon));
        }
    }
}

pub(super) fn attributes(
    attrs: WindowAttributes,
    _key: &str,
    parent: Option<&Window>,
) -> WindowAttributes {
    if let Some(parent) = parent {
        if let Ok(handle) = parent.window_handle() {
            // SAFETY: the parent is a live AppKit window on this thread. Only
            // popups have parents, and the guest must remove children first.
            return unsafe { attrs.with_parent_window(Some(handle.as_raw())) };
        }
        return attrs;
    }
    if attrs.decorations {
        return attrs;
    }
    attrs
        .with_decorations(true)
        .with_fullsize_content_view(true)
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_titlebar_buttons_hidden(true)
        .with_movable_by_window_background(false)
}

fn view(window: &Window) -> Option<&NSView> {
    let RawWindowHandle::AppKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: winit lends us the content view for the lifetime of this
    // window. All callers run on the event loop thread.
    Some(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
}

fn native(window: &Window) -> Option<Retained<NSWindow>> {
    view(window)?.window()
}

fn header() {
    let Some(class) = AnyClass::get(c"WinitView") else {
        return;
    };
    extern "C-unwind" fn area(view: &NSView, _cmd: Sel) -> NSRect {
        view.bounds()
    }
    extern "C-unwind" fn movable(_view: &NSView, _cmd: Sel) -> Bool {
        Bool::NO
    }
    type Area = extern "C-unwind" fn(&NSView, Sel) -> NSRect;
    type Movable = extern "C-unwind" fn(&NSView, Sel) -> Bool;
    let rect = format!("{}@:\0", NSRect::ENCODING);
    let boolean = format!("{}@:\0", Bool::ENCODING);
    let class = std::ptr::from_ref(class).cast_mut();
    // SAFETY: WinitView is an NSView subclass. Both no-argument selectors
    // have their actual return encodings. Only inherited methods are overridden.
    unsafe {
        objc2::ffi::class_addMethod(
            class,
            sel!(_opaqueRectForWindowMoveWhenInTitlebar),
            std::mem::transmute::<Area, Imp>(area),
            rect.as_ptr().cast(),
        );
        objc2::ffi::class_addMethod(
            class,
            sel!(mouseDownCanMoveWindow),
            std::mem::transmute::<Movable, Imp>(movable),
            boolean.as_ptr().cast(),
        );
    }
}

fn anchor(layer: &CALayer) {
    // SAFETY: these are constant QuartzCore strings.
    let gravity = unsafe {
        if layer.contentsAreFlipped() {
            kCAGravityBottomLeft
        } else {
            kCAGravityTopLeft
        }
    };
    layer.setContentsGravity(gravity);
}

pub(super) fn created(window: &Window, _parent: Option<&Window>) {
    header();
    if let Some(layer) = view(window).and_then(NSView::layer) {
        anchor(&layer);
        // SAFETY: all layers belong to this live view. No other thread
        // mutates its layer tree while the main thread sets up the surface.
        if let Some(children) = unsafe { layer.sublayers() } {
            for layer in children.iter() {
                anchor(&layer);
            }
        }
    }
}

#[cfg(debug_assertions)]
pub(super) fn preview(window: &Window) {
    if let Some(native) = native(window) {
        native.setIgnoresMouseEvents(true);
        if let Some(screen) = native.screen() {
            let visible = screen.visibleFrame();
            let size = native.frame().size;
            native.setFrameOrigin(NSPoint::new(
                visible.origin.x + visible.size.width - size.width - 20.,
                visible.origin.y + 20.,
            ));
        }
        native.orderBack(None);
        eprintln!("preview window {}", native.windowNumber());
        if let Some(view) = view(window) {
            // SAFETY: header installed the CGRect getter on this WinitView class.
            let opaque: NSRect =
                unsafe { objc2::msg_send![view, _opaqueRectForWindowMoveWhenInTitlebar] };
            let hit = [4., 14., 27.].map(|y| {
                let at = view.convertPoint_toView(NSPoint::new(100., y), None);
                // SAFETY: the window still owns this attached content view.
                let frame = unsafe { view.superview() };
                frame
                    .and_then(|parent| parent.hitTest(at))
                    .is_some_and(|v| std::ptr::eq(&*v, view))
            });
            let size = native.frame().size;
            eprintln!(
                "preview size {}x{} key {} shadow {} movable {} full header {} hits {:?}",
                size.width,
                size.height,
                native.isKeyWindow(),
                native.hasShadow(),
                view.mouseDownCanMoveWindow(),
                opaque == view.bounds(),
                hit
            );
        }
    }
}

pub(super) fn room(window: &Window) -> Option<Rect> {
    let view = view(window)?;
    let native = view.window()?;
    let visible = native.screen()?.visibleFrame();
    let bounds = native.convertRectToScreen(view.convertRect_toView(view.bounds(), None));
    let top = |r: NSRect| r.origin.y + r.size.height;
    Some(super::scene::room(
        (visible.origin.x - bounds.origin.x).round() as i32,
        (top(bounds) - top(visible)).round() as i32,
        Size {
            w: visible.size.width as u16,
            h: visible.size.height as u16,
        },
    ))
}

pub(super) fn return_focus(window: &Window) {
    if let Some(window) = native(window)
        && window.isKeyWindow()
        && let Some(parent) = window.parentWindow()
    {
        parent.makeKeyWindow();
    }
}

pub(super) fn hide() {
    if let Some(main) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main).hide(None);
    }
}

pub(super) fn discard(window: &Window) {
    if let Some(context) = view(window).and_then(NSView::inputContext) {
        context.discardMarkedText();
    }
}

pub(super) fn locks() -> (bool, bool) {
    (
        NSEvent::modifierFlags_class().contains(NSEventModifierFlags::CapsLock),
        true,
    )
}

#[derive(Default)]
pub(super) struct Drag {
    event: Option<Retained<NSEvent>>,
    resize: Option<(Edge, NSPoint, NSRect)>,
}

impl Drag {
    pub fn press(&mut self, window: &Window, composing: bool) {
        let Some(native) = native(window) else { return };
        let Some(event) = native
            .currentEvent()
            .filter(|e| e.windowNumber() == native.windowNumber())
        else {
            return;
        };
        if composing && let Some(context) = view(window).and_then(NSView::inputContext) {
            context.handleEvent(&event);
        }
        if event.r#type() == NSEventType::LeftMouseDown {
            self.event = Some(event);
        }
    }

    pub fn start(&mut self, window: &Window, edge: Option<Edge>) -> bool {
        let Some(native) = native(window) else {
            return false;
        };
        let Some(event) = self.event.take() else {
            return false;
        };
        if event.windowNumber() != native.windowNumber() || NSEvent::pressedMouseButtons() & 1 == 0
        {
            return false;
        }
        if let Some(edge) = edge {
            self.resize = Some((edge, NSEvent::mouseLocation(), native.frame()));
        } else {
            native.performWindowDragWithEvent(&event);
        }
        true
    }

    pub fn moved(&mut self, window: &Window) -> bool {
        let Some((edge, start, mut frame)) = self.resize else {
            return false;
        };
        if NSEvent::pressedMouseButtons() & 1 == 0 {
            self.resize = None;
            return false;
        }
        let Some(native) = native(window) else {
            return false;
        };
        let point = NSEvent::mouseLocation();
        let (dx, dy) = (point.x - start.x, point.y - start.y);
        let (min, max) = (native.minSize(), native.maxSize());
        let (w, h) = (frame.size.width, frame.size.height);
        if matches!(edge, Edge::Left | Edge::TopLeft | Edge::BottomLeft) {
            frame.size.width = (w - dx).max(min.width).min(max.width);
            frame.origin.x += w - frame.size.width;
        } else if matches!(edge, Edge::Right | Edge::TopRight | Edge::BottomRight) {
            frame.size.width = (w + dx).max(min.width).min(max.width);
        }
        if matches!(edge, Edge::Bottom | Edge::BottomLeft | Edge::BottomRight) {
            frame.size.height = (h - dy).max(min.height).min(max.height);
            frame.origin.y += h - frame.size.height;
        } else if matches!(edge, Edge::Top | Edge::TopLeft | Edge::TopRight) {
            frame.size.height = (h + dy).max(min.height).min(max.height);
        }
        native.setFrame_display(frame, true);
        true
    }
}

#[cfg(debug_assertions)]
pub(super) fn preview_layer(window: &Window) -> Option<(Retained<CALayer>, Retained<CALayer>)> {
    use objc2_quartz_core::CAMetalLayer;
    let parent = view(window)?.layer()?;
    // SAFETY: preview owns the only window and its layer tree on the main thread.
    let children = unsafe { parent.sublayers() }?;
    let child = children
        .iter()
        .find(|layer| layer.downcast_ref::<CAMetalLayer>().is_some())?;
    child.removeFromSuperlayer();
    Some((parent, child))
}

pub(super) fn clipboard_count() -> Option<u64> {
    Some(objc2_app_kit::NSPasteboard::generalPasteboard().changeCount() as u64)
}
