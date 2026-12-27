//! Session bus events arrive on the tray thread.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gtk::gio::{
    self, BusNameWatcherFlags, Cancellable, DBusCallFlags, DBusConnection, DBusSignalFlags,
};
use gtk::glib::{self, ToVariant, Variant, translate::ToGlibPtr};

use super::{Msg, WindowEvent};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const TRAY: &str = "/StatusNotifierWatcher";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const DESKTOP: &str = "/org/freedesktop/portal/desktop";
const SETTINGS: &str = "org.freedesktop.portal.Settings";
const GROUP: &str = "org.freedesktop.appearance";
const SCHEME: &str = "color-scheme";

type SendMessage = Arc<dyn Fn(Msg) + Send + Sync>;

pub(crate) fn watch(send: SendMessage, visible: Option<Arc<AtomicBool>>) {
    gio::bus_get(gio::BusType::Session, Cancellable::NONE, move |result| {
        let Ok(bus) = result else {
            return;
        };
        if let Some(visible) = visible {
            watch_tray(&bus, visible);
        }
        watch_appearance(&bus, send);
    });
}

fn watch_tray(bus: &DBusConnection, visible: Arc<AtomicBool>) {
    // Some watchers signal a host directly, others change the property.
    let shown = visible.clone();
    bus.signal_subscribe(
        Some(WATCHER),
        None,
        None,
        Some(TRAY),
        None,
        DBusSignalFlags::NONE,
        move |bus, _, _, _, signal, _| {
            if matches!(
                signal,
                "StatusNotifierHostRegistered"
                    | "StatusNotifierHostUnregistered"
                    | "PropertiesChanged"
            ) {
                read_tray(bus, shown.clone());
            }
        },
    );
    let shown = visible.clone();
    gio::bus_watch_name_on_connection(
        bus,
        WATCHER,
        BusNameWatcherFlags::NONE,
        move |bus, _, _| read_tray(&bus, shown.clone()),
        move |_, _| visible.store(false, Ordering::Relaxed),
    );
}

fn read_tray(bus: &DBusConnection, visible: Arc<AtomicBool>) {
    bus.call(
        Some(WATCHER),
        TRAY,
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&(WATCHER, "IsStatusNotifierHostRegistered").to_variant()),
        None,
        DBusCallFlags::NO_AUTO_START,
        1500,
        Cancellable::NONE,
        move |reply| visible.store(has_host(reply.ok()), Ordering::Relaxed),
    );
}

fn has_host(reply: Option<Variant>) -> bool {
    reply
        .and_then(|reply| reply.get::<(Variant,)>())
        .and_then(|(value,)| value.get::<bool>())
        .unwrap_or(false)
}

fn watch_appearance(bus: &DBusConnection, send: SendMessage) {
    let change = send.clone();
    bus.signal_subscribe(
        Some(PORTAL),
        Some(SETTINGS),
        Some("SettingChanged"),
        Some(DESKTOP),
        Some(GROUP),
        DBusSignalFlags::NONE,
        move |_, _, _, _, _, args| {
            if let Some(dark) = changed(args) {
                change(Msg::Window(WindowEvent::Appearance(Some(dark))));
            }
        },
    );
    let read = send.clone();
    gio::bus_watch_name_on_connection(
        bus,
        PORTAL,
        BusNameWatcherFlags::AUTO_START,
        move |bus, _, _| read_appearance(bus, "ReadOne", read.clone()),
        move |_, _| send(Msg::Window(WindowEvent::Appearance(None))),
    );
}

fn read_appearance(bus: DBusConnection, method: &'static str, send: SendMessage) {
    bus.clone().call(
        Some(PORTAL),
        DESKTOP,
        SETTINGS,
        method,
        Some(&(GROUP, SCHEME).to_variant()),
        None,
        DBusCallFlags::NONE,
        1500,
        Cancellable::NONE,
        move |reply| {
            if method == "ReadOne" && reply.as_ref().is_err_and(unknown_method) {
                read_appearance(bus, "Read", send);
                return;
            }
            let dark = reply.ok().as_ref().and_then(appearance);
            send(Msg::Window(WindowEvent::Appearance(dark)));
        },
    );
}

fn unknown_method(error: &glib::Error) -> bool {
    // SAFETY: GLib borrows the live error only for this comparison.
    unsafe {
        glib::ffi::g_error_matches(
            error.to_glib_none().0,
            gio::ffi::g_dbus_error_quark(),
            gio::ffi::G_DBUS_ERROR_UNKNOWN_METHOD,
        ) != 0
    }
}

fn appearance(reply: &Variant) -> Option<bool> {
    let (value,) = reply.get::<(Variant,)>()?;
    // Read on version 1 wraps the number in one more variant.
    let value = if value.is::<Variant>() {
        value.as_variant()?
    } else {
        value
    };
    Some(value.get::<u32>()? == 1)
}

fn changed(args: &Variant) -> Option<bool> {
    let (group, name, value) = args.get::<(String, String, Variant)>()?;
    if group != GROUP || name != SCHEME {
        return None;
    }
    Some(value.get::<u32>()? == 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_inactive_tray_host_cannot_bring_back_the_window() {
        assert!(!has_host(None));
        for active in [false, true, false] {
            let reply = (active.to_variant(),).to_variant();
            assert_eq!(has_host(Some(reply)), active);
        }
        assert!(!has_host(Some((1_u32.to_variant(),).to_variant())));
    }

    #[test]
    fn the_portal_can_switch_the_window_between_light_and_dark() {
        for (value, dark) in [(1_u32, true), (2, false), (0, false)] {
            let reply = (value.to_variant(),).to_variant();
            assert_eq!(appearance(&reply), Some(dark));
            let legacy = (value.to_variant().to_variant(),).to_variant();
            assert_eq!(appearance(&legacy), Some(dark));
            let signal = (
                "org.freedesktop.appearance",
                "color-scheme",
                value.to_variant(),
            )
                .to_variant();
            assert_eq!(changed(&signal), Some(dark));
        }
    }

    #[test]
    fn only_an_unknown_method_calls_for_the_older_portal() {
        use gtk::glib::translate::from_glib_full;
        for (name, retry) in [
            (c"org.freedesktop.DBus.Error.UnknownMethod", true),
            (c"org.freedesktop.DBus.Error.AccessDenied", false),
        ] {
            // SAFETY: Both strings are terminated. GLib returns a new, owned error.
            let error = unsafe {
                from_glib_full(gio::ffi::g_dbus_error_new_for_dbus_error(
                    name.as_ptr(),
                    c"ReadOne".as_ptr(),
                ))
            };
            assert_eq!(unknown_method(&error), retry);
        }
    }

    #[test]
    fn other_settings_leave_the_theme_alone() {
        for (group, setting) in [
            ("org.freedesktop.appearance", "contrast"),
            ("other", "color-scheme"),
        ] {
            let signal = (group, setting, 1_u32.to_variant()).to_variant();
            assert_eq!(changed(&signal), None);
        }
        assert_eq!(appearance(&("dark".to_variant(),).to_variant()), None);
    }
}
