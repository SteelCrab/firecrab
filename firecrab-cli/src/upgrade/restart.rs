use super::{Command, Desktop, Events, Failure, Path, Stdio, cache, fs};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub fn listen(interactive: bool) -> Arc<AtomicBool> {
    let flag = Arc::new(AtomicBool::new(false));
    if interactive {
        let cancelled = flag.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).is_ok() && line.trim() == "cancel" {
                cancelled.store(true, Ordering::Release)
            }
        });
    }
    flag
}

#[cfg(target_os = "macos")]
pub fn copied() -> Result<Option<std::path::PathBuf>, Failure> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|_| "folder")?;
    let dir = cache()?.canonicalize().map_err(|_| "folder")?;
    if exe.parent() == Some(&dir)
        && exe
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|n| n.starts_with("installer-"))
    {
        let _ = fs::remove_file(exe);
        return Ok(std::env::var_os("FIRECRAB_INSTALLER_SOURCE").map(Into::into));
    }
    let copy = dir.join(format!("installer-{}", uuid::Uuid::new_v4()));
    fs::copy(&exe, &copy).map_err(|_| "space")?;
    let _ = Command::new(&copy)
        .env("FIRECRAB_INSTALLER_SOURCE", exe)
        .args(std::env::args_os().skip(1))
        .exec();
    let _ = fs::remove_file(copy);
    Err("folder")
}

pub fn closing(events: &Events, desktop: &Desktop) -> Result<(), Failure> {
    // A command issued in a terminal can also have a running window.
    // Ignore stale registrations and other copies of the application.
    let dir = cache()?;
    let active = (|| {
        let owner = dir.join("window");
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(dir.join("window.lock"))
            .ok()?;
        if !matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)) {
            return None;
        }
        let record = fs::read_to_string(&owner).ok()?;
        let (pid, exe) = record.trim_end().split_once('\n')?;
        let expected = super::app_path(desktop.desktop_path.as_deref())?;
        if Path::new(exe).canonicalize().ok()? != expected.canonicalize().ok()? {
            return None;
        }
        pid.parse::<u32>().ok()
    })();
    let exe = super::app_path(desktop.desktop_path.as_deref()).ok_or("close")?;
    let mut requests = Vec::new();
    for pid in [active, desktop.wait_for].into_iter().flatten() {
        if requests.iter().any(|(p, _)| *p == pid) {
            continue;
        }
        let path = dir.join(format!("close-{pid}"));
        if let Err(error) = request_close(&path) {
            for (_, marker) in requests {
                let _ = fs::remove_file(marker);
            }
            return Err(error);
        }
        requests.push((pid, path));
    }
    if desktop.wait_for.is_some() {
        events.event("closing", None);
    }
    let result = wait_until_closed(&exe, Duration::from_secs(30), |cancel| {
        if cancel {
            requests.retain(|(_, path)| !withdraw(path));
            !requests.is_empty()
        } else {
            requests.iter().any(|(pid, _)| alive(*pid))
        }
    });
    for (_, marker) in requests {
        let _ = fs::remove_file(marker);
    }
    result
}

pub(super) fn request_close(marker: &Path) -> Result<(), Failure> {
    if marker
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() == 0)
    {
        let _ = fs::remove_file(marker);
    }
    std::fs::File::create_new(marker)
        .map(|_| ())
        .map_err(|_| "close")
}

pub(super) fn withdraw(marker: &Path) -> bool {
    !matches!(fs::remove_file(marker), Err(e) if e.kind()==std::io::ErrorKind::NotFound)
}

#[cfg(unix)]
fn alive(pid: u32) -> bool {
    // SAFETY: signal zero only tests whether this positive process ID exists.
    pid > 0 && pid <= i32::MAX as u32 && unsafe { libc_kill(pid as i32, 0) } == 0
}

#[cfg(windows)]
fn alive(pid: u32) -> bool {
    Command::new("tasklist.exe")
        .args(["/nh", "/fi", &format!("PID eq {pid}")])
        .output()
        .map_or(true, |o| {
            !o.status.success()
                || String::from_utf8_lossy(&o.stdout)
                    .split_whitespace()
                    .any(|s| s == pid.to_string())
        })
}

pub(super) fn wait_until_closed(
    exe: &Path,
    limit: Duration,
    mut pending: impl FnMut(bool) -> bool,
) -> Result<(), Failure> {
    let start = Instant::now();
    while pending(false) {
        if start.elapsed() >= limit {
            // If the window took the signal, it has already committed to quitting.
            // Wait for shutdown without exchanging files or starting a duplicate.
            if !pending(true) {
                return Err("close");
            }
            while pending(false) {
                std::thread::sleep(Duration::from_millis(100));
            }
            return restore(exe, "close");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

#[cfg(unix)]
use nix::libc::kill as libc_kill;

fn launch(path: &Path) -> Command {
    let mut cmd = Command::new(path);
    cmd.env_remove("FIRECRAB_INSTALLER_SOURCE")
        .env_remove("FIRECRAB_UPDATE_RECEIPT")
        .env_remove("FIRECRAB_UPDATE_FAILED")
        .env_remove("FIRECRAB_UPDATE_PLACE");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd
}

pub fn restore(path: &Path, reason: Failure) -> Result<(), Failure> {
    launch(path)
        .env("FIRECRAB_UPDATE_FAILED", reason)
        .spawn()
        .map_err(|_| "restore")?;
    Err(reason)
}

pub fn open(path: &Path, version: &str, desktop: &Desktop) -> Result<(), Failure> {
    verify_launch(
        path,
        version,
        desktop,
        &cache()?,
        Duration::from_secs(30),
        cfg!(target_os = "macos"),
    )
}

pub(super) fn verify_launch(
    path: &Path,
    version: &str,
    desktop: &Desktop,
    folder: &Path,
    limit: Duration,
    rollback: bool,
) -> Result<(), Failure> {
    let id = uuid::Uuid::new_v4().to_string();
    let receipt = folder.join(&id);
    let mut child = launch(path)
        .env("FIRECRAB_UPDATE_RECEIPT", id)
        .env(
            "FIRECRAB_UPDATE_PLACE",
            desktop.destination.as_deref().unwrap_or_default(),
        )
        .spawn()
        .map_err(|_| "open")?;
    let start = Instant::now();
    loop {
        if fs::read_to_string(&receipt).is_ok_and(|v| v == version) {
            let _ = fs::remove_file(receipt);
            return Ok(());
        }
        if child.try_wait().map_err(|_| "open")?.is_some() {
            let valid = fs::read_to_string(&receipt).is_ok_and(|v| v == version);
            let _ = fs::remove_file(&receipt);
            return if valid { Ok(()) } else { Err("open") };
        }
        if start.elapsed() >= limit {
            if rollback {
                let _ = child.kill();
                let _ = child.wait();
            }
            let _ = fs::remove_file(&receipt);
            return Err("timeout");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}
