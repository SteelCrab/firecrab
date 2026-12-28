#[cfg(any(target_os = "linux", test))]
mod browser;
#[cfg(any(target_os = "linux", test))]
mod profile;
#[cfg(target_os = "linux")]
use fc_screen::{launch, server, tools, windows};
use fc_screen::{mcp, picture, wire};

#[cfg(target_os = "linux")]
mod daemon;
#[cfg(target_os = "linux")]
mod session;
#[cfg(target_os = "linux")]
mod wayland;

use std::fs::{self, DirBuilder, File};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};
use std::thread;
use std::time::Duration;

use rustix::fs::{FlockOperation, flock};
use serde_json::{Value, json};

use picture::{DEFAULT, Point};
use wire::*;

const RUN: &str = "/run/fc-screen";
const SOCK: &str = "/run/fc-screen/sock";
#[cfg(target_os = "linux")]
const CONFIG: &str = "/run/fc-screen-user/config";
const PROGRAM: &str = "/usr/local/lib/firecrab/fc-screen";

fn main() -> ExitCode {
    if let Err(e) = run() {
        if e.kind() != io::ErrorKind::BrokenPipe {
            eprintln!("fc-screen: {e}");
        }
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn run() -> io::Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [cmd] if cmd == "check" => {
            let state = query(CHECK).ok();
            #[cfg(target_os = "linux")]
            let account = session::user().is_some();
            #[cfg(not(target_os = "linux"))]
            let account = false;
            let korean = Command::new("fc-list")
                .args([":lang=ko", "family"])
                .output()
                .is_ok_and(|o| o.status.success() && !o.stdout.is_empty());
            println!(
                "{}",
                json!({"user":account,"version":env!("CARGO_PKG_VERSION"),"sway":installed("sway"),"browser":browser(),"korean":korean,"shm":Path::new("/dev/shm").is_dir(),"running":state.is_some(),"server":state})
            );
            Ok(())
        }
        [cmd] if cmd == "serve" => serve(DEFAULT),
        [cmd, flag, value] if cmd == "serve" && flag == "--size" => {
            let size = value
                .split_once('x')
                .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
                .filter(|s| picture::size(*s))
                .ok_or_else(|| io::Error::other("Use WIDTHxHEIGHT up to 1920x1200."))?;
            serve(size)
        }
        [cmd, flags @ ..] if cmd == "mcp" && (flags.is_empty() || flags == ["--view-only"]) => {
            let mut socket = None;
            mcp::run(
                !flags.is_empty(),
                io::stdin().lock(),
                io::stdout().lock(),
                |body| {
                    if socket.is_none() {
                        socket = Some(connect()?);
                    }
                    let Some(peer) = socket.as_mut() else {
                        return Err(io::ErrorKind::NotConnected.into());
                    };
                    let result = call(peer, TOOL, body);
                    if result.is_err() {
                        socket = None;
                    }
                    result
                },
            )
        }
        [cmd] if cmd == "stream" => relay(connect()?),
        [cmd, what] if cmd == "open" => {
            let reply = call(
                &mut connect()?,
                TOOL,
                json!({"name":"open","arguments":{"what":what}}),
            )?;
            if reply["isError"] == true {
                return Err(io::Error::other(
                    reply["content"][0]["text"]
                        .as_str()
                        .unwrap_or("Could not open the program.")
                        .to_owned(),
                ));
            }
            Ok(())
        }
        [cmd] if cmd == "retire" => match query(RETIRE) {
            Ok(reply) if reply["retired"] == true => Ok(()),
            Ok(_) => Err(io::Error::other("Screen in use.")),
            Err(e)
                if matches!(
                    e.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) =>
            {
                Ok(())
            }
            Err(e) => Err(e),
        },
        _ => Err(io::Error::other(
            "Use check, serve [--size WIDTHxHEIGHT], mcp, stream or open PROGRAM-OR-URL.",
        )),
    }
}

fn installed(name: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| {
        std::env::split_paths(&p).any(|d| {
            let path = d.join(name);
            path.metadata()
                .is_ok_and(|m| m.is_file() && m.mode() & 0o111 != 0)
        })
    })
}

fn snap(version: &str) -> bool {
    version.contains("snap")
}

fn browser() -> Option<&'static str> {
    ["firefox-esr", "firefox"].into_iter().find(|name| {
        installed(name)
            && !Command::new("dpkg-query")
                .args(["-W", "-f=${Version}", name])
                .output()
                .is_ok_and(|out| {
                    out.status.success() && snap(&String::from_utf8_lossy(&out.stdout))
                })
    })
}

fn query(kind: u8) -> io::Result<Value> {
    let mut peer = UnixStream::connect(SOCK)?;
    peer.set_read_timeout(Some(Duration::from_secs(3)))?;
    call(&mut peer, kind, json!({}))
}

fn call(peer: &mut UnixStream, kind: u8, body: Value) -> io::Result<Value> {
    Packet::json(kind, body).write(&mut *peer)?;
    let Packet(reply, data) = Packet::read(peer, MAX)?;
    if reply != kind {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(serde_json::from_slice(&data)?)
}

fn launcher() -> Command {
    Command::new(PROGRAM)
}

#[cfg(test)]
#[test]
fn an_old_mcp_process_starts_the_installed_binary() {
    assert_eq!(
        launcher().get_program(),
        "/usr/local/lib/firecrab/fc-screen"
    );
}

fn connect() -> io::Result<UnixStream> {
    if let Ok(peer) = UnixStream::connect(SOCK) {
        return Ok(peer);
    }
    let mut cmd = launcher();
    // SAFETY: setsid is async-signal-safe and needs no shared state.
    unsafe {
        cmd.pre_exec(|| rustix::process::setsid().map(|_| ()).map_err(Into::into));
    }
    let mut child = cmd
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    for _ in 0..250 {
        thread::sleep(Duration::from_millis(20));
        if let Ok(peer) = UnixStream::connect(SOCK) {
            thread::spawn(move || {
                let _ = child.wait();
            });
            return Ok(peer);
        }
        if child.try_wait()?.is_some_and(|s| !s.success()) {
            break;
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    Err(io::Error::other(
        "Could not start the screen. Check sway and /run/fc-screen.",
    ))
}

fn relay(mut peer: UnixStream) -> io::Result<()> {
    let mut input = peer.try_clone()?;
    thread::spawn(move || {
        let mut stdin = io::stdin().lock();
        while let Ok(p) = Packet::read(&mut stdin, mcp::REQUEST) {
            if !forwarded(p.0) || p.write(&mut input).is_err() {
                break;
            }
        }
        let _ = input.shutdown(std::net::Shutdown::Both);
    });
    let mut stdout = io::stdout().lock();
    while let Ok(packet) = Packet::read(&mut peer, MAX) {
        packet.write(&mut stdout)?;
    }
    Ok(())
}

/// A viewer may only send what a viewer sends. Tools and checks stay with root.
fn forwarded(kind: u8) -> bool {
    matches!(kind, HELLO | ACK | LOOK | MOVE..=WINDOW)
}

#[cfg(test)]
#[test]
fn a_viewer_can_send_window_requests_but_not_tools() {
    assert!([HELLO, ACK, OPEN, SIZE, WINDOW].into_iter().all(forwarded));
    assert!(
        ![FRAME, STATE, PROBLEM, 9, 18, TOOL, CHECK, RETIRE]
            .into_iter()
            .any(forwarded)
    );
}

fn shared_memory() -> io::Result<()> {
    let path = "/dev/shm";
    if Path::new(path).is_dir() {
        return Ok(());
    }
    if !rustix::process::geteuid().is_root() {
        return Err(io::Error::other(
            "Mount a tmpfs at /dev/shm as root before starting the screen.",
        ));
    }
    DirBuilder::new().mode(0o700).create(path)?;
    let status = Command::new("mount")
        .args([
            "-t",
            "tmpfs",
            "-o",
            "nosuid,nodev,size=256m,mode=1777",
            "tmpfs",
            path,
        ])
        .status();
    if !status.is_ok_and(|s| s.success()) {
        let _ = fs::remove_dir(path);
        return Err(io::Error::other("Could not mount /dev/shm."));
    }
    Ok(())
}

fn serve(size: Point) -> io::Result<()> {
    if !rustix::process::geteuid().is_root() {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    if !Path::new(RUN).exists() {
        DirBuilder::new().mode(0o700).create(RUN)?;
    }
    let stat = fs::symlink_metadata(RUN)?;
    if !stat.is_dir() || stat.uid() != 0 || stat.mode() & 0o777 != 0o700 {
        return Err(io::Error::other(
            "Use /run/fc-screen owned by root with mode 0700.",
        ));
    }
    let lock = File::open(RUN)?;
    match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
        Err(rustix::io::Errno::WOULDBLOCK) => {
            eprintln!("A screen is already running.");
            return Ok(());
        }
        Err(e) => return Err(e.into()),
        Ok(()) => {}
    }
    shared_memory()?;
    run_sway(size)
}

#[cfg(target_os = "linux")]
fn run_sway(size: Point) -> io::Result<()> {
    let session = session::Session::start(size)?;
    let mut child = session
        .user
        .command("sway")
        .args(["-c", CONFIG])
        .env("WLR_BACKENDS", "headless")
        .env("WLR_RENDERER", "pixman")
        .env("WLR_LIBINPUT_NO_DEVICES", "1")
        .env("WLR_HEADLESS_OUTPUTS", "1")
        .spawn()?;
    let result = wayland::Desktop::connect(&mut child, size, session.user)
        .and_then(|screen| daemon::listen(screen, session.policies));
    let _ = child.kill();
    let _ = child.wait();
    let _ = fs::remove_file(SOCK);
    result
}

#[cfg(not(target_os = "linux"))]
fn run_sway(_: Point) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod browser_tests {
    use super::snap;
    #[test]
    fn the_ubuntu_launcher_is_not_a_browser() {
        assert!(snap("1:1snap1-0ubuntu6"));
        assert!(!snap("143.0.4~build1"));
    }

    #[test]
    fn the_in_memory_profile_does_not_need_a_disk_cache() {
        assert!(super::profile::PREFS.contains(r#"user_pref("browser.cache.disk.enable", false)"#));
    }
}

#[test]
fn the_empty_screen_uses_the_page_background() {
    assert!(include_str!("session.rs").contains("output HEADLESS-1 bg #F7F6F3 solid_color"));
}
