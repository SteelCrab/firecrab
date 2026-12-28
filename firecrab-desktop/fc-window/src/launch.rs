use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, ErrorKind, Read};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt, chown};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use fc_wire::Guest;
use rustix::event::{PollFd, PollFlags};
use rustix::fs::{OFlags, fcntl_setfl};
use rustix::pipe::{PipeFlags, pipe_with};
use rustix::process::{Gid, Pid, PidfdFlags, Signal, Uid, kill_process_group, pidfd_open};
use rustix::thread::{set_thread_groups, set_thread_res_gid, set_thread_res_uid};

const APPS: &str = "/run/firecrab/apps";
const SOCKET: &str = "wayland-0";

struct Runtime(PathBuf);

fn sessions(path: &Path) -> io::Result<()> {
    match fs::create_dir(path) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => return Err(e),
        _ => {}
    }
    let folder = OpenOptions::new()
        .read(true)
        .custom_flags((OFlags::DIRECTORY | OFlags::NOFOLLOW).bits() as i32)
        .open(path)?;
    let info = folder.metadata()?;
    if info.uid() != rustix::process::geteuid().as_raw() {
        return Err(ErrorKind::PermissionDenied.into());
    }
    // Older installations used 0711. Each account must be able to remove
    // its own directory, but cannot rename or remove another account's.
    if info.mode() & 0o7777 != 0o1733 {
        folder.set_permissions(Permissions::from_mode(0o1733))?;
    }
    Ok(())
}

impl Runtime {
    fn create(dir: &str) -> io::Result<Self> {
        let tag = dir
            .strip_prefix("/run/firecrab/apps/")
            .ok_or(ErrorKind::InvalidInput)?;
        if tag.is_empty()
            || tag.len() > 64
            || !tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(ErrorKind::InvalidInput.into());
        }
        fs::create_dir_all("/run/firecrab")?;
        sessions(Path::new(APPS))?;
        fs::DirBuilder::new().mode(0o700).create(dir)?;
        Ok(Self(dir.into()))
    }

    fn code(&self) -> Option<i32> {
        let mut file = OpenOptions::new()
            .read(true)
            .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
            .open(self.0.join("code"))
            .ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        let mut s = String::new();
        file.by_ref().take(5).read_to_string(&mut s).ok()?;
        let digits = s.strip_suffix('\n').unwrap_or(&s);
        if digits.len() > 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        digits.parse::<u8>().ok().map(i32::from)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // Toolkits also leave files here. This private directory was made
        // exclusively for the session. remove_dir_all does not follow links.
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn account(user: &str) -> io::Result<(u32, u32)> {
    let id = |kind| -> io::Result<u32> {
        let out = Command::new("id")
            .args([kind, "--", user])
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(ErrorKind::NotFound.into());
        }
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n != u32::MAX)
            .ok_or(ErrorKind::InvalidData.into())
    };
    let uid = id("-u")?;
    if uid == 0 {
        return Err(ErrorKind::PermissionDenied.into());
    }
    Ok((uid, id("-g")?))
}

#[derive(Default)]
struct Lines {
    current: Vec<u8>,
    last: VecDeque<String>,
}

impl Lines {
    fn append(&mut self, bytes: &[u8]) {
        for &b in bytes {
            if b == b'\n' {
                self.finish_line();
            } else if self.current.len() < 3200 {
                self.current.push(b);
            }
        }
    }

    fn finish_line(&mut self) {
        if self.last.len() == 20 {
            self.last.pop_front();
        }
        let line = String::from_utf8_lossy(&self.current);
        // Escaping arbitrary control bytes could exceed the JSON packet limit.
        self.last.push_back(
            line.trim_end_matches('\r')
                .chars()
                .take(800)
                .map(|c| {
                    if c.is_control() && c != '\t' {
                        char::REPLACEMENT_CHARACTER
                    } else {
                        c
                    }
                })
                .collect(),
        );
        self.current.clear();
    }
}

pub struct App {
    pub socket: UnixListener,
    pub output: File,
    pub child: Child,
    runtime: Runtime,
    lines: Lines,
}

impl App {
    pub fn start(dir: &str, script: &str, user: Option<&str>) -> io::Result<Self> {
        let ids = user.map(account).transpose()?;
        let runtime = Runtime::create(dir)?;
        let path = Path::new(dir).join(SOCKET);
        let socket = UnixListener::bind(&path)?;
        socket.set_nonblocking(true)?;
        if let Some((uid, gid)) = ids {
            chown(&path, Some(uid), Some(gid))?;
            chown(dir, Some(uid), Some(gid))?;
        }
        let (read, write) = pipe_with(PipeFlags::CLOEXEC)?;
        fcntl_setfl(&read, OFlags::NONBLOCK)?;
        let mut command = Command::new("sh");
        if std::env::var_os("GSK_RENDERER").is_none() {
            // Avoid software GL shader compilation during GTK startup.
            command.env("GSK_RENDERER", "cairo");
        }
        let child = command
            .args(["-c", script])
            .process_group(0)
            .env_remove("FIRECRAB_APP")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_SOCKET")
            .env("XDG_RUNTIME_DIR", dir)
            .env("WAYLAND_DISPLAY", SOCKET)
            .env("GDK_BACKEND", "wayland")
            .env("QT_QPA_PLATFORM", "wayland")
            .env("MOZ_ENABLE_WAYLAND", "1")
            .env("ELECTRON_OZONE_PLATFORM_HINT", "wayland")
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .stdin(Stdio::null())
            .stdout(write.try_clone()?)
            .stderr(write)
            .spawn()?;
        let app = Self {
            socket,
            output: read.into(),
            child,
            runtime,
            lines: Lines::default(),
        };
        // Do this while single threaded, before the first accept or writer.
        if let Some((uid, gid)) = ids {
            let gid = Gid::from_raw(gid);
            let uid = Uid::from_raw(uid);
            set_thread_res_gid(gid, gid, gid)?;
            set_thread_groups(&[])?;
            set_thread_res_uid(uid, uid, uid)?;
        }
        Ok(app)
    }

    pub fn pid(&self) -> io::Result<Pid> {
        Pid::from_raw(self.child.id() as i32).ok_or(ErrorKind::InvalidData.into())
    }

    pub fn collect(&mut self) -> io::Result<bool> {
        let mut bytes = [0; 8192];
        for _ in 0..128 {
            match self.output.read(&mut bytes) {
                Ok(0) => return Ok(false),
                Ok(n) => self.lines.append(&bytes[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(true)
    }

    pub fn ended(&mut self) -> io::Result<Guest> {
        self.collect()?;
        if !self.lines.current.is_empty() {
            self.lines.finish_line();
        }
        Ok(Guest::Ended {
            code: self.runtime.code(),
            lines: self.lines.last.drain(..).collect(),
        })
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None))
            && let Ok(pid) = self.pid()
        {
            let _ = kill_process_group(pid, Signal::TERM);
            if let Ok(fd) = pidfd_open(pid, PidfdFlags::empty()) {
                let mut fds = [PollFd::new(&fd, PollFlags::IN)];
                let _ = crate::transport::wait(&mut fds, Some(Duration::from_secs(3)));
            }
            let _ = kill_process_group(pid, Signal::KILL);
            let _ = self.child.try_wait();
        }
    }
}

#[cfg(test)]
mod tests;
