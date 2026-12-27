use super::Request;
use std::fs;
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustix::io::Errno;

pub(super) fn open(name: &str, request: &Request) -> io::Result<Option<UnixListener>> {
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|dir| dir.is_absolute())
    {
        return open_in(&dir.join("firecrab-desktop"), name, request);
    }
    let folder = firecrab_desktop::settings::folder().ok_or(io::ErrorKind::NotFound)?;
    open_below(&folder, name, request)
}

fn open_below(folder: &Path, name: &str, request: &Request) -> io::Result<Option<UnixListener>> {
    open_in(&folder.join("firecrab-desktop").join("run"), name, request)
}

fn open_in(folder: &Path, name: &str, request: &Request) -> io::Result<Option<UnixListener>> {
    let path = folder.join(name);
    let address = SocketAddr::from_pathname(&path)?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(folder)?;
    let uid = rustix::process::geteuid().as_raw();
    let dir = folder.symlink_metadata()?;
    if !dir.is_dir() || dir.uid() != uid || dir.mode() & 0o022 != 0 {
        return Err(io::ErrorKind::PermissionDenied.into());
    }

    // Two simultaneous starts must not both replace a stale socket.
    let lock = fs::File::open(folder)?;
    lock.lock()?;
    if let Ok(old) = path.symlink_metadata() {
        if !old.file_type().is_socket() || old.uid() != uid {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        match UnixStream::connect(&path) {
            Ok(mut stream) => {
                if *request != Request::Show {
                    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
                    stream.write_all(&request.bytes())?;
                }
                return Ok(None);
            }
            Err(error) if error.kind() == io::ErrorKind::ConnectionRefused => {
                fs::remove_file(&path)?
            }
            Err(error) => return Err(error),
        }
    }
    let listener = UnixListener::bind_addr(&address)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).inspect_err(|_| {
        let _ = fs::remove_file(&path);
    })?;
    Ok(Some(listener))
}

fn temporary(error: &io::Error) -> bool {
    matches!(
        Errno::from_io_error(error),
        Some(
            Errno::MFILE
                | Errno::NFILE
                | Errno::NOBUFS
                | Errno::NOMEM
                | Errno::CONNABORTED
                | Errno::INTR
        )
    )
}

pub(super) fn listen(listener: UnixListener, send: impl Fn(Request)) {
    loop {
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(request) = read(stream) {
                    send(request);
                }
            }
            Err(error) if temporary(&error) => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return,
        }
    }
}

fn read(mut stream: UnixStream) -> Option<Request> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::time::Instant;

    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = [0; 260];
    let mut used = 0;
    while used < bytes.len() {
        let left = deadline.checked_duration_since(Instant::now())?;
        let wait = Timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos().into(),
        };
        let mut fds = [PollFd::new(&stream, PollFlags::IN)];
        if poll(&mut fds, Some(&wait)).ok()? == 0 {
            return None;
        }
        match stream.read(&mut bytes[used..]).ok()? {
            // Older clients simply connect and close.
            0 if used == 0 => return Some(Request::Show),
            0 => return Request::read(&bytes[..used]),
            n => used += n,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_temporary_accept_failure_does_not_end_the_listener() {
        for cause in [
            Errno::MFILE,
            Errno::NFILE,
            Errno::NOBUFS,
            Errno::NOMEM,
            Errno::CONNABORTED,
            Errno::INTR,
        ] {
            assert!(temporary(&cause.into()));
        }
        assert!(!temporary(&Errno::BADF.into()));
        assert!(!temporary(&Errno::INVAL.into()));
    }

    fn in_folder(test: &str, run: impl FnOnce(&Path)) {
        let folder = std::env::temp_dir().join(format!("fc-{}-{test}", std::process::id()));
        fs::DirBuilder::new().mode(0o700).create(&folder).unwrap();
        run(&folder);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn another_start_reaches_the_first_window_only_in_the_same_mode() {
        in_folder("second", |folder| {
            let first = open_in(folder, "app", &Request::Show).unwrap().unwrap();
            let sample = open_in(folder, "mock", &Request::Show).unwrap().unwrap();
            assert!(open_in(folder, "app", &Request::Show).unwrap().is_none());
            first.set_nonblocking(true).unwrap();
            sample.set_nonblocking(true).unwrap();
            let shown = std::cell::Cell::new(0);
            listen(first, |request| {
                assert_eq!(request, Request::Show);
                shown.set(shown.get() + 1);
            });
            assert_eq!(shown.get(), 1);
            assert_eq!(
                sample.accept().unwrap_err().kind(),
                io::ErrorKind::WouldBlock
            );
        });
    }

    #[test]
    fn a_launcher_reaches_the_running_window_once_without_a_show_request() {
        in_folder("launch", |folder| {
            let first = open_in(folder, "mock", &Request::Show).unwrap().unwrap();
            let launch = Request::OpenApp("dev".into(), "gimp".into());
            assert!(open_in(folder, "mock", &launch).unwrap().is_none());
            first.set_nonblocking(true).unwrap();
            let received = std::cell::RefCell::new(Vec::new());
            listen(first, |request| received.borrow_mut().push(request));
            assert_eq!(received.into_inner(), [launch]);
        });
    }

    #[test]
    fn a_socket_left_by_a_crash_does_not_prevent_a_restart() {
        in_folder("stale", |folder| {
            drop(UnixListener::bind(folder.join("app")).unwrap());
            let first = open_in(folder, "app", &Request::Show).unwrap().unwrap();
            assert!(open_in(folder, "app", &Request::Show).unwrap().is_none());
            first.set_nonblocking(true).unwrap();
            assert!(first.accept().is_ok());
        });
    }

    #[test]
    fn an_existing_settings_folder_keeps_its_mode_and_only_the_user_can_open_the_socket() {
        in_folder("existing", |folder| {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o755)).unwrap();
            let first = open_in(folder, "app", &Request::Show).unwrap().unwrap();
            assert_eq!(folder.metadata().unwrap().mode() & 0o777, 0o755);
            assert_eq!(folder.join("app").metadata().unwrap().mode() & 0o777, 0o600);
            assert!(open_in(folder, "app", &Request::Show).unwrap().is_none());
            first.set_nonblocking(true).unwrap();
            assert!(first.accept().is_ok());
        });
    }

    #[test]
    fn a_folder_writable_by_others_is_never_used() {
        in_folder("shared", |folder| {
            fs::set_permissions(folder, fs::Permissions::from_mode(0o777)).unwrap();
            assert!(open_in(folder, "app", &Request::Show).is_err());
            assert!(!folder.join("app").exists());
        });
    }

    #[test]
    fn a_group_writable_settings_folder_still_allows_only_one_window() {
        in_folder("umask", |folder| {
            let settings = folder.join("firecrab-desktop");
            fs::create_dir(&settings).unwrap();
            fs::set_permissions(&settings, fs::Permissions::from_mode(0o775)).unwrap();
            let first = open_below(folder, "app", &Request::Show).unwrap().unwrap();
            assert!(open_below(folder, "app", &Request::Show).unwrap().is_none());
            assert_eq!(settings.metadata().unwrap().mode() & 0o777, 0o775);
            let address = first.local_addr().unwrap();
            let dir = address.as_pathname().unwrap().parent().unwrap();
            assert_eq!(dir.parent(), Some(settings.as_path()));
            assert_eq!(dir.metadata().unwrap().mode() & 0o777, 0o700);
        });
    }

    #[test]
    fn a_new_socket_folder_is_private() {
        in_folder("private", |folder| {
            let dir = folder.join("config").join("firecrab-desktop");
            let _first = open_in(&dir, "app", &Request::Show).unwrap().unwrap();
            assert_eq!(dir.metadata().unwrap().mode() & 0o777, 0o700);
        });
    }

    #[test]
    fn a_path_too_long_for_a_socket_leaves_no_guard() {
        in_folder("long", |folder| {
            let name = "a".repeat(108);
            assert!(open_in(folder, &name, &Request::Show).is_err());
            assert!(!folder.join(name).exists());
        });
    }

    #[test]
    fn an_unrelated_file_is_left_alone() {
        in_folder("file", |folder| {
            let path = folder.join("app");
            fs::write(&path, "keep").unwrap();
            assert!(open_in(folder, "app", &Request::Show).is_err());
            assert_eq!(fs::read(&path).unwrap(), b"keep");
        });
    }
}
