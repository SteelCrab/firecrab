use crate::session::{Jobs, Msg};
use std::sync::Arc;

#[cfg(target_os = "linux")]
static REDUCED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn override_motion() -> Option<bool> {
    std::env::var_os("REDUCE_MOTION").map(|v| v != "0" && !v.is_empty())
}

pub(crate) fn reduced_motion() -> bool {
    if let Some(value) = override_motion() {
        return value;
    }
    #[cfg(target_os = "linux")]
    {
        REDUCED.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(target_os = "macos")]
    {
        objc2_app_kit::NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
        };
        let mut enabled = 1_i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into the live i32.
        let ok = unsafe {
            SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0)
        };
        ok != 0 && enabled == 0
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        false
    }
}

pub(crate) struct Motion {
    #[cfg(target_os = "linux")]
    ask: Option<std::sync::mpsc::SyncSender<()>>,
    #[cfg(not(target_os = "linux"))]
    send: Option<Arc<dyn Fn(Msg) + Send + Sync>>,
}

impl Motion {
    pub(crate) fn new(jobs: &Jobs) -> Self {
        let send = match jobs {
            Jobs::Threads { send, .. } => Some(Arc::clone(send)),
            Jobs::Inline => None,
        };
        #[cfg(not(target_os = "linux"))]
        return Self { send };
        #[cfg(target_os = "linux")]
        {
            let ask = send.map(|send| {
                let (ask, requests) = std::sync::mpsc::sync_channel(1);
                std::thread::spawn(move || {
                    for () in requests {
                        let reduced = override_motion().unwrap_or_else(|| {
                            let mut command = std::process::Command::new("gsettings");
                            command.args([
                                "get",
                                "org.gnome.desktop.interface",
                                "enable-animations",
                            ]);
                            animations_disabled(command, std::time::Duration::from_secs(1))
                        });
                        REDUCED.store(reduced, std::sync::atomic::Ordering::Relaxed);
                        send(Msg::ReducedMotion(reduced));
                    }
                });
                ask
            });
            let motion = Self { ask };
            motion.refresh();
            motion
        }
    }

    pub(crate) fn refresh(&self) {
        #[cfg(target_os = "linux")]
        if let Some(ask) = &self.ask {
            let _ = ask.try_send(());
        }
        #[cfg(not(target_os = "linux"))]
        if let Some(send) = &self.send {
            send(Msg::ReducedMotion(reduced_motion()));
        }
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
fn animations_disabled(mut command: std::process::Command, timeout: std::time::Duration) -> bool {
    use std::io::Read;
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixStream;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // A wrapper may keep stdout open after gsettings exits.
    let Ok((mut reader, writer)) = UnixStream::pair() else {
        return false;
    };
    if reader.set_nonblocking(true).is_err() {
        return false;
    }
    let deadline = Instant::now() + timeout;
    let Ok(mut child) = command
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(OwnedFd::from(writer))
        .spawn()
    else {
        return false;
    };
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = [0; 32];
                return status.success()
                    && reader
                        .read(&mut out)
                        .is_ok_and(|n| out[..n].trim_ascii() == b"false");
            }
            Ok(None) if !left.is_zero() => std::thread::sleep(left.min(Duration::from_millis(10))),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

#[cfg(all(test, unix))]
mod motion_tests {
    use super::*;
    use std::{process::Command, time::Duration};

    #[test]
    fn only_a_successful_false_reply_requests_less_motion() {
        let query = |script: &str| {
            let mut command = Command::new("sh");
            command.args(["-c", script]);
            animations_disabled(command, Duration::from_secs(1))
        };
        assert!(!query("printf 'true\\n'"));
        assert!(!query("printf false; exit 1"));
        assert!(!query("printf 'false true'"));
        assert!(!query("exit 0"));
        assert!(!animations_disabled(Command::new(""), Duration::ZERO));
        let mut stuck = Command::new("sh");
        stuck.args(["-c", "while :; do :; done"]);
        assert!(!animations_disabled(stuck, Duration::ZERO));
        assert!(query("printf 'false\\n'"));
    }
}
