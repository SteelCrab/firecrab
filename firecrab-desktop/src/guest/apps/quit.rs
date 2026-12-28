//! The viewer owns stdin and stdout. Ask it to quit without writing to the
//! guest protocol. Only a viewer that installed its handler receives a request.

#[cfg(unix)]
pub(super) fn request(pid: u32) -> bool {
    use rustix::process::{Pid, Signal, kill_process};
    Pid::from_raw(pid as i32).is_some_and(|pid| kill_process(pid, Signal::USR1).is_ok())
}

#[cfg(all(unix, feature = "window"))]
pub(crate) fn listen(wake: impl Fn() -> bool + Send + 'static) -> std::io::Result<()> {
    use signal_hook::{consts::SIGUSR1, iterator::Signals};
    let mut signals = Signals::new([SIGUSR1])?;
    std::thread::Builder::new().spawn(move || {
        for _ in signals.forever() {
            if !wake() {
                break;
            }
        }
    })?;
    Ok(())
}

#[cfg(windows)]
fn event(pid: u32) -> Vec<u16> {
    format!("Local\\Firecrab.App.Quit.{pid}\0")
        .encode_utf16()
        .collect()
}

#[cfg(windows)]
pub(super) fn request(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{EVENT_MODIFY_STATE, OpenEventW, SetEvent};
    // SAFETY: the name is NUL-terminated and the open handle is closed exactly once.
    unsafe {
        let handle = OpenEventW(EVENT_MODIFY_STATE, 0, event(pid).as_ptr());
        if handle.is_null() {
            return false;
        }
        let sent = SetEvent(handle);
        CloseHandle(handle);
        sent != 0
    }
}

#[cfg(all(windows, feature = "window"))]
pub(crate) fn listen(wake: impl Fn() -> bool + Send + 'static) -> std::io::Result<()> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
    use windows_sys::Win32::System::Threading::{CreateEventW, INFINITE, WaitForSingleObject};
    // SAFETY: default process permissions, auto-reset event, terminated local name.
    let raw = unsafe { CreateEventW(std::ptr::null(), 0, 0, event(std::process::id()).as_ptr()) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the new non-null handle moves into this single owner.
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    std::thread::Builder::new().spawn(move || {
        // SAFETY: handle lives until the last wait returns.
        while unsafe { WaitForSingleObject(handle.as_raw_handle(), INFINITE) } == WAIT_OBJECT_0 {
            if !wake() {
                break;
            }
        }
    })?;
    Ok(())
}
