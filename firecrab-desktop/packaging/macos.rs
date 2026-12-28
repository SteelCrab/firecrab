//! Entry points for the two macOS bundles.
#[cfg(target_os = "macos")]
#[path = "../src/main.rs"]
mod desktop;

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "C" fn firecrab_main() {
    desktop::main();
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
pub extern "C" fn firecrab_app() {
    firecrab_desktop::appwin::run();
}
