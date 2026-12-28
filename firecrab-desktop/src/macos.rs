//! macOS: the window buttons at the height of the tabs.

use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};

use block2::RcBlock;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSApplication, NSToolbar, NSWindowDidExitFullScreenNotification, NSWindowStyleMask,
    NSWindowToolbarStyle, NSWindowWillEnterFullScreenNotification,
};
use objc2_foundation::{NSNotification, NSNotificationCenter};

/// macOS centers the window buttons in a title bar of its own height, above the middle of the
/// tabs. A window with a toolbar has a higher one, so this gives the window an empty toolbar.
/// In full screen macOS would show that toolbar over the tabs, so there it is away.
///
/// Call it on the main thread once the window is there.
pub fn lower_window_buttons() {
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    // The one that shares its title bar; a tray item has a window too.
    let shared = NSWindowStyleMask::FullSizeContentView;
    let windows = NSApplication::sharedApplication(main).windows();
    let Some(window) = windows.iter().find(|w| w.styleMask().contains(shared)) else {
        return;
    };
    if let Some(class) = objc2::runtime::AnyClass::get(c"WinitWindow") {
        align_titlebar(class);
    }
    let toolbar = NSToolbar::new(main);
    window.setToolbar(Some(&toolbar));
    window.setToolbarStyle(NSWindowToolbarStyle::Unified);

    let center = NSNotificationCenter::defaultCenter();
    // SAFETY: both are constants of AppKit.
    let (entering, left) = unsafe {
        (
            NSWindowWillEnterFullScreenNotification,
            NSWindowDidExitFullScreenNotification,
        )
    };
    for (event, shown) in [(entering, false), (left, true)] {
        let (window_, toolbar) = (window.clone(), toolbar.clone());
        let follow = RcBlock::new(move |_: NonNull<NSNotification>| {
            window_.setToolbar(shown.then_some(&*toolbar));
        });
        // SAFETY: the object is the window these notifications come from. Without a queue
        // the block runs where AppKit posts them, on the main thread. The center keeps the
        // observer as long as the app runs, like the window.
        unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(event),
                Some(&window),
                None,
                &follow,
            );
        }
    }
}

// NSWindow's titlebar direction is read-only. Override the inherited getter only on our window class.
fn align_titlebar(class: &objc2::runtime::AnyClass) {
    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2_app_kit::NSUserInterfaceLayoutDirection as Direction;

    type Method = extern "C-unwind" fn(*mut AnyObject, Sel) -> Direction;
    extern "C-unwind" fn left(_: *mut AnyObject, _: Sel) -> Direction {
        Direction::LeftToRight
    }
    // SAFETY: The getter takes only self and _cmd and returns NSInteger on 64-bit macOS.
    // Adding a method cannot replace a method already declared on this subclass.
    unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(class).cast_mut(),
            objc2::sel!(windowTitlebarLayoutDirection),
            std::mem::transmute::<Method, Imp>(left),
            c"q@:".as_ptr(),
        );
    }
}

#[test]
fn the_window_keeps_its_buttons_on_the_left_in_right_to_left_languages() {
    use objc2::ClassType;
    use objc2::runtime::{ClassBuilder, NSObject};
    use objc2_app_kit::NSUserInterfaceLayoutDirection as Direction;

    let class = ClassBuilder::new(c"FirecrabTestTitlebar", NSObject::class())
        .unwrap()
        .register();
    align_titlebar(class);
    assert!(
        class
            .instance_method(objc2::sel!(windowTitlebarLayoutDirection))
            .is_some()
    );
    // SAFETY: This test class inherits NSObject's initializer and has no extra fields.
    let object: objc2::rc::Retained<NSObject> = unsafe { objc2::msg_send![class, new] };
    // SAFETY: The method above has no arguments and returns a layout direction.
    let direction: Direction = unsafe { objc2::msg_send![&*object, windowTitlebarLayoutDirection] };
    assert_eq!(direction, Direction::LeftToRight);
}

/// The application's Quit menu item handles Cmd+Q before the window sees it.
/// Send it through the same confirmation as the tray.
pub fn on_quit(quit: impl Fn() + Send + Sync + 'static) {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2_app_kit::NSApplicationTerminateReply as Reply;
    use std::sync::OnceLock;

    static QUIT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
    type Method = extern "C-unwind" fn(*mut AnyObject, Sel, *mut NSApplication) -> Reply;
    extern "C-unwind" fn request(_: *mut AnyObject, _: Sel, _: *mut NSApplication) -> Reply {
        if let Some(send) = QUIT.get() {
            TERMINATING.store(true, Ordering::Release);
            quit_request(send)
        } else {
            Reply::TerminateNow
        }
    }
    let Some(delegate) = AnyClass::get(c"WinitApplicationDelegate") else {
        return;
    };
    let _ = QUIT.set(Box::new(quit));
    // SAFETY: applicationShouldTerminate: takes one application and returns
    // NSUInteger (Q on 64-bit macOS). Adding it cannot replace an existing method.
    unsafe {
        objc2::ffi::class_addMethod(
            std::ptr::from_ref(delegate).cast_mut(),
            objc2::sel!(applicationShouldTerminate:),
            std::mem::transmute::<Method, Imp>(request),
            c"Q@:@".as_ptr(),
        );
    }
}

static TERMINATING: AtomicBool = AtomicBool::new(false);

pub fn reply_to_quit(yes: bool) {
    if let Some(main) = MainThreadMarker::new()
        && TERMINATING.swap(false, Ordering::AcqRel)
    {
        NSApplication::sharedApplication(main).replyToApplicationShouldTerminate(yes);
    }
}

fn quit_request(send: impl Fn()) -> objc2_app_kit::NSApplicationTerminateReply {
    send();
    objc2_app_kit::NSApplicationTerminateReply::TerminateLater
}

pub fn language(words: crate::words::Words) {
    use objc2::sel;
    use objc2_foundation::NSString;
    let Some(main) = MainThreadMarker::new() else {
        return;
    };
    let Some(menu) = NSApplication::sharedApplication(main)
        .mainMenu()
        .and_then(|m| m.itemAtIndex(0))
        .and_then(|item| item.submenu())
    else {
        return;
    };
    let entries = [
        (sel!(orderFrontStandardAboutPanel:), "window.about_app"),
        (sel!(hide:), "window.hide_app"),
        (sel!(hideOtherApplications:), "window.hide_others"),
        (sel!(unhideAllApplications:), "window.show_all"),
        (sel!(terminate:), "window.quit_app"),
    ];
    for item in menu.itemArray().iter() {
        if let Some((_, key)) = entries
            .iter()
            .find(|(action, _)| item.action() == Some(*action))
        {
            item.setTitle(&NSString::from_str(words.t(key)));
        }
    }
}

#[test]
fn asking_an_open_application_to_quit_allows_time_for_a_save_prompt() {
    use objc2_app_kit::NSApplicationTerminateReply as Reply;
    assert_eq!(quit_request(|| {}), Reply::TerminateLater);
}
