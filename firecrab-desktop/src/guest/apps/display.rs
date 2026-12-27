use std::path::PathBuf;
use std::process::Command;

use super::super::access::Access;
#[cfg(any(target_os = "linux", windows))]
use super::super::shell::Screen;
use super::super::shell::{Lack, Place, Tool};
use super::Problem;

#[cfg(target_os = "macos")]
use std::sync::{Arc, Weak};
#[cfg(unix)]
use {
    super::launch::stop,
    std::{
        env, fs,
        os::unix::fs::{DirBuilderExt, FileTypeExt},
        path::Path,
        process::{Child, Stdio},
        time::{Duration, Instant},
    },
};

/// One per desktop. The directory must be private and short enough for Unix sockets.
pub struct Display {
    #[cfg(unix)]
    root: PathBuf,
    #[cfg(target_os = "macos")]
    compositor: Weak<Cocoa>,
}

impl Display {
    pub fn new(root: PathBuf) -> Result<Self, Problem> {
        if !root.is_absolute() {
            return Err(Problem::Invalid);
        }
        Ok(Self {
            #[cfg(unix)]
            root,
            #[cfg(target_os = "macos")]
            compositor: Weak::new(),
        })
    }
}

pub(super) struct Bridge {
    pub command: Command,
    pub input: Vec<u8>,
    #[cfg(unix)]
    client: Child,
    #[cfg(unix)]
    socket: PathBuf,
    #[cfg(target_os = "macos")]
    _cocoa: Arc<Cocoa>,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        #[cfg(unix)]
        {
            stop(&mut self.client);
            let _ = fs::remove_file(&self.socket);
        }
    }
}

#[cfg(unix)]
fn which(name: &str) -> Option<PathBuf> {
    env::split_paths(&env::var_os("PATH").unwrap_or_default())
        .chain([
            PathBuf::from("/opt/homebrew/bin"),
            PathBuf::from("/usr/local/bin"),
        ])
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(name))
        .find(|path| path.is_file())
}

#[cfg(unix)]
fn socket(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket())
}

#[cfg(unix)]
fn start(cmd: &mut Command, path: &Path) -> Result<Child, Problem> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(Lack::from)?;
    let began = Instant::now();
    while !socket(path) {
        if began.elapsed() >= Duration::from_secs(5) || !matches!(child.try_wait(), Ok(None)) {
            stop(&mut child);
            return Err(Problem::NoAnswer);
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(child)
}

#[cfg(target_os = "macos")]
struct Cocoa {
    child: Option<Child>,
    display: PathBuf,
}

#[cfg(target_os = "macos")]
impl Drop for Cocoa {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            stop(child);
        }
    }
}

#[cfg(target_os = "macos")]
fn missing(name: &str) -> Problem {
    let command = which("brew").map(|_| {
        vec![
            "brew".into(),
            "install".into(),
            "J-x-Z/tap/cocoa-way".into(),
            "J-x-Z/tap/waypipe-darwin".into(),
        ]
    });
    Lack::Computer(vec![Tool {
        name: name.into(),
        command,
    }])
    .into()
}

#[cfg(target_os = "macos")]
impl Display {
    fn cocoa(&mut self) -> Result<Arc<Cocoa>, Problem> {
        if let Some(cocoa) = self.compositor.upgrade() {
            return Ok(cocoa);
        }
        let runtime = env::temp_dir().join("cocoa-way");
        let mut child = None;
        let began = Instant::now();
        let display = loop {
            if let Some(display) = cocoa_display(&runtime) {
                break display;
            }
            if let Some(owned) = &mut child {
                if began.elapsed() >= Duration::from_secs(5)
                    || !matches!(Child::try_wait(owned), Ok(None))
                {
                    stop(owned);
                    return Err(Problem::NoAnswer);
                }
                std::thread::sleep(Duration::from_millis(50));
            } else {
                let mut cmd = Command::new(which("cocoa-way").ok_or_else(|| missing("cocoa-way"))?);
                child = Some(
                    cmd.env("COCOA_WAY_PRESENTATION", "rootless")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .map_err(Lack::from)?,
                );
            }
        };
        let server = Arc::new(Cocoa { child, display });
        self.compositor = Arc::downgrade(&server);
        Ok(server)
    }
}

#[cfg(target_os = "linux")]
fn missing(name: &str) -> Problem {
    let command = [
        ("apt-get", "install"),
        ("dnf", "install"),
        ("pacman", "-Syu"),
        ("zypper", "install"),
        ("apk", "add"),
    ]
    .into_iter()
    .find(|(cmd, _)| which(cmd).is_some())
    .map(|(cmd, action)| vec![cmd.into(), action.into(), "waypipe".into()]);
    Lack::Computer(vec![Tool {
        name: name.into(),
        command,
    }])
    .into()
}

#[cfg(unix)]
impl Display {
    pub(super) fn bridge(
        &mut self,
        access: &Access,
        vm: &Place,
        remote: &str,
        guest: String,
        tag: &str,
    ) -> Result<Bridge, Problem> {
        let mut command = access.ssh(vm)?;
        use std::os::unix::fs::PermissionsExt;
        #[cfg(target_os = "linux")]
        if env::var_os("WAYLAND_DISPLAY").is_none() {
            return Err(Lack::NoScreen(if env::var_os("DISPLAY").is_some() {
                Screen::X11Only
            } else {
                Screen::NoWayland
            })
            .into());
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.root)
            .map_err(Lack::from)?;
        let meta = fs::symlink_metadata(&self.root).map_err(Lack::from)?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(Problem::Invalid);
        }
        let local = self.root.join(format!("w-{}", &tag[2..18]));
        let path = local.to_str().ok_or(Problem::Invalid)?;
        if path.len() >= 104 || path.contains(':') {
            return Err(Problem::Invalid);
        }
        let mut cmd = Command::new(which("waypipe").ok_or_else(|| {
            missing(if cfg!(target_os = "macos") {
                "waypipe-darwin"
            } else {
                "waypipe"
            })
        })?);
        #[cfg(target_os = "macos")]
        let cocoa = self.cocoa()?;
        #[cfg(target_os = "macos")]
        cmd.env("WAYLAND_DISPLAY", &cocoa.display).env(
            "XDG_RUNTIME_DIR",
            cocoa.display.parent().ok_or(Problem::Invalid)?,
        );
        cmd.args([
            "-n",
            "--title-prefix",
            &format!("[{}] ", vm.name),
            "-s",
            path,
            "client",
        ]);
        let client = start(&mut cmd, &local)?;
        command.args([
            "-T",
            "-o",
            "ExitOnForwardFailure=yes",
            "-R",
            &format!("{remote}:{path}"),
            &format!("root@{}", vm.address),
            "sh -s",
        ]);
        Ok(Bridge {
            command,
            input: guest.into_bytes(),
            client,
            socket: local,
            #[cfg(target_os = "macos")]
            _cocoa: cocoa,
        })
    }
}

#[cfg(any(windows, test))]
mod wsl {
    pub const ARGS: [&str; 8] = [
        "-d",
        "firecrab-debian",
        "-u",
        "root",
        "--exec",
        "sh",
        "-s",
        "--",
    ];
    pub const SESSION: &str = r#"
export WAYLAND_DISPLAY=wayland-0 XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir
umask 077
d=/run/firecrab-waypipe-@tag@
mkdir -m 700 "$d" || exit 1
trap 'if [ -n "$worker" ]; then kill "$worker" 2>/dev/null; wait "$worker"; fi; rm -f "$d/operator" "$d/known" "$d/socket"; rmdir "$d"' EXIT
base64 -d > "$d/operator" <<'IDENTITY'
@identity@
IDENTITY
base64 -d > "$d/known" <<'KNOWN'
@known@
KNOWN
waypipe -n -s "$d/socket" client </dev/null >/dev/null 2>&1 &
worker=$!
for n in 1 2 3 4 5; do [ ! -S "$d/socket" ] || break; sleep 1; done
[ -S "$d/socket" ] || exit 1
ssh -F none -T -o BatchMode=yes -o ExitOnForwardFailure=yes -o IdentitiesOnly=yes -o IdentityAgent=none -o ConnectTimeout=5 -o StrictHostKeyChecking=yes -o GlobalKnownHostsFile=/dev/null -o "UserKnownHostsFile=$d/known" -o HostKeyAlias=firecrab-microvm-@vm@ -i "$d/operator" -R "@remote@:$d/socket" root@@address@ 'sh -s' <<'GUEST_@tag@'
@guest@
GUEST_@tag@
"#;
}

#[cfg(any(windows, test))]
fn session_input(
    access: &Access,
    vm: &Place,
    remote: &str,
    guest: &str,
    tag: &str,
) -> Result<String, Problem> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::fs;
    let (identity, known) = access.ssh_files(vm);
    let input = wsl::SESSION
        .replace("@tag@", tag)
        .replace(
            "@identity@",
            &STANDARD.encode(fs::read(identity).map_err(Lack::from)?),
        )
        .replace(
            "@known@",
            &STANDARD.encode(fs::read(known).map_err(Lack::from)?),
        )
        .replace("@vm@", &vm.id)
        .replace("@address@", &vm.address)
        .replace("@remote@", remote)
        .replace("@guest@", guest);
    Ok(input)
}

#[cfg(windows)]
impl Display {
    pub(super) fn bridge(
        &mut self,
        access: &Access,
        vm: &Place,
        remote: &str,
        guest: String,
        tag: &str,
    ) -> Result<Bridge, Problem> {
        use std::os::windows::process::CommandExt;
        if !super::valid_id(&vm.id) || vm.address.parse::<std::net::IpAddr>().is_err() {
            return Err(Problem::Invalid);
        }
        access.ssh(vm)?;
        let mut command = Command::new("wsl.exe");
        command.creation_flags(0x08000000).args(&wsl::ARGS[..5]);
        let check = command
            .args([
                "sh",
                "-c",
                "test -S /mnt/wslg/runtime-dir/wayland-0 || exit 2; command -v waypipe >/dev/null",
            ])
            .status()
            .map_err(Lack::from)?;
        if check.code() == Some(2) {
            return Err(Lack::NoScreen(Screen::NoWslg).into());
        }
        if !check.success() {
            return Err(Lack::Computer(vec![Tool {
                name: "waypipe".into(),
                command: Some(vec![
                    "wsl.exe".into(),
                    "-d".into(),
                    "firecrab-debian".into(),
                    "-u".into(),
                    "root".into(),
                    "--exec".into(),
                    "apt-get".into(),
                    "install".into(),
                    "waypipe".into(),
                ]),
            }])
            .into());
        }
        let mut command = Command::new("wsl.exe");
        command.creation_flags(0x08000000).args(wsl::ARGS);
        let input = session_input(access, vm, remote, &guest, tag)?;
        Ok(Bridge {
            command,
            input: input.into_bytes(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::wsl;
    #[test]
    fn the_bridge_input_contains_both_files_written_by_the_pinned_connection() {
        use super::{Access, Place};
        use base64::{Engine, engine::general_purpose::STANDARD};
        let dir = tempfile::tempdir().unwrap();
        let access = Access::at(dir.path().join("%h fixture"), "http://127.0.0.1").unwrap();
        let vm = Place {
            id: "dev".into(),
            address: "192.0.2.1".into(),
            ..Default::default()
        };
        let command = access.pinned(&vm, false, "fixture", b"sample").unwrap();
        assert!(!command.get_args().any(|arg| arg == "-i"));
        let input = super::session_input(&access, &vm, "/run/test", "example-guest", "example-tag")
            .unwrap();
        assert!(input.contains(&STANDARD.encode(b"sample")));
        assert!(input.contains(&STANDARD.encode(b"firecrab-microvm-dev ssh-ed25519 fixture\n")));
        assert!(
            input.contains("192.0.2.1")
                && input.contains("/run/test")
                && input.contains("example-guest")
        );
    }

    #[test]
    fn wslg_receives_no_credentials_in_the_command_line() {
        assert_eq!(
            &wsl::ARGS[..5],
            ["-d", "firecrab-debian", "-u", "root", "--exec"]
        );
        assert!(wsl::SESSION.contains("umask 077"));
        assert!(wsl::SESSION.contains("StrictHostKeyChecking=yes"));
        assert!(wsl::SESSION.contains("XDG_RUNTIME_DIR=/mnt/wslg/runtime-dir"));
        assert!(wsl::SESSION.contains("wayland-0"));
    }
}

#[cfg(target_os = "macos")]
fn cocoa_display(dir: &Path) -> Option<PathBuf> {
    use std::os::unix::net::UnixStream;
    fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        entry
            .file_name()
            .to_str()?
            .strip_prefix("wayland-")?
            .parse::<u32>()
            .ok()?;
        if !socket(&entry.path()) {
            return None;
        }
        UnixStream::connect(entry.path()).ok()?;
        Some(entry.path())
    })
}

#[cfg(target_os = "macos")]
#[test]
fn the_compositor_can_be_running_on_a_numbered_display() {
    let tmp = tempfile::Builder::new()
        .rand_bytes(5)
        .prefix("c")
        .tempdir()
        .unwrap();
    let path = tmp.path().join("wayland-7");
    let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert_eq!(cocoa_display(tmp.path()), Some(path));
}
