//! Ctrl+C can arrive while the terminal is waiting for Enter.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(unix)]
pub(super) struct Interrupt {
    flag: std::sync::Arc<AtomicBool>,
    exit: std::sync::Arc<AtomicBool>,
    ids: Vec<signal_hook::SigId>,
}

#[cfg(unix)]
impl Interrupt {
    pub fn listen() -> io::Result<Self> {
        use signal_hook::consts::SIGINT;

        let mut listener = Self {
            flag: std::sync::Arc::default(),
            exit: std::sync::Arc::default(),
            ids: Vec::new(),
        };
        for &signal in crate::session::exit_signals()? {
            let flag = if signal == SIGINT {
                &listener.flag
            } else {
                &listener.exit
            };
            listener
                .ids
                .push(signal_hook::flag::register(signal, flag.clone())?);
        }
        Ok(listener)
    }

    pub fn take(&self) -> bool {
        self.flag.swap(false, Ordering::AcqRel)
    }

    pub fn exiting(&self) -> bool {
        self.exit.load(Ordering::Acquire)
    }
}

#[cfg(unix)]
impl Drop for Interrupt {
    fn drop(&mut self) {
        for id in self.ids.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn a_server_started_with_nohup_ignores_a_hangup_but_still_stops_on_term() {
    use signal_hook::consts::{SIGHUP, SIGTERM};

    const CHILD: &str = "FIRECRAB_WEB_TEST_NOHUP";
    if std::env::var_os(CHILD).is_some() {
        let interrupt = Interrupt::listen().unwrap();
        signal_hook::low_level::raise(SIGHUP).unwrap();
        assert!(!interrupt.exiting());
        signal_hook::low_level::raise(SIGTERM).unwrap();
        assert!(interrupt.exiting());
        return;
    }
    let result = std::process::Command::new("sh")
        .args(["-c", "trap '' HUP; exec \"$@\"", "sh"])
        .arg(std::env::current_exe().unwrap())
        .args(["a_server_started_with_nohup", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[cfg(windows)]
use windows_sys::Win32::System::Console::{CTRL_C_EVENT, SetConsoleCtrlHandler};

#[cfg(windows)]
pub(super) struct Interrupt;

#[cfg(windows)]
static ASKED: AtomicBool = AtomicBool::new(false);

#[cfg(windows)]
extern "system" fn console(event: u32) -> i32 {
    if event != CTRL_C_EVENT {
        return 0;
    }
    ASKED.store(true, Ordering::Release);
    1
}

#[cfg(windows)]
impl Interrupt {
    pub fn listen() -> io::Result<Self> {
        // SAFETY: The callback has the console handler ABI and only sets a static flag.
        if unsafe { SetConsoleCtrlHandler(Some(console), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self)
    }

    pub fn take(&self) -> bool {
        ASKED.swap(false, Ordering::AcqRel)
    }
}

#[cfg(windows)]
impl Drop for Interrupt {
    fn drop(&mut self) {
        // SAFETY: This is the same static callback installed in listen.
        unsafe { SetConsoleCtrlHandler(Some(console), 0) };
    }
}
