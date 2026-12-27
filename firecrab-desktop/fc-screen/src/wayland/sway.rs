use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::PathBuf;
use std::process::Child;
use std::time::Duration;

use serde_json::{Value, json};

use crate::{
    browser,
    browser::Opening,
    session::{DIR, PROFILE, User},
    tools,
};

pub struct Sway {
    pub display: PathBuf,
    ipc: PathBuf,
    user: User,
    children: Vec<(Child, bool)>,
    opening: Option<Opening>,
}

impl Sway {
    pub fn find(child: &mut Child, user: User) -> io::Result<Self> {
        let uid = user.uid;
        let ipc = PathBuf::from(format!("{DIR}/sway-ipc.{uid}.{}.sock", child.id()));
        for _ in 0..200 {
            if child.try_wait()?.is_some() {
                break;
            }
            if ipc.exists() {
                for entry in std::fs::read_dir(DIR)? {
                    let path = entry?.path();
                    let Some(name) = path.file_name().and_then(|p| p.to_str()) else {
                        continue;
                    };
                    if name
                        .strip_prefix("wayland-")
                        .is_some_and(|n| n.parse::<u32>().is_ok())
                        && UnixStream::connect(&path).is_ok()
                    {
                        return Ok(Self {
                            display: path,
                            ipc,
                            user,
                            children: vec![],
                            opening: None,
                        });
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Err(io::Error::other("No headless sway display."))
    }

    fn ipc(&self, kind: u32, request: &str) -> io::Result<Value> {
        let mut sock = UnixStream::connect(&self.ipc)?;
        sock.set_read_timeout(Some(Duration::from_secs(1)))?;
        sock.write_all(b"i3-ipc")?;
        sock.write_all(&(request.len() as u32).to_le_bytes())?;
        sock.write_all(&kind.to_le_bytes())?;
        sock.write_all(request.as_bytes())?;
        let mut magic = [0; 6];
        let mut size = [0; 4];
        let mut reply = [0; 4];
        sock.read_exact(&mut magic)?;
        sock.read_exact(&mut size)?;
        sock.read_exact(&mut reply)?;
        let n = u32::from_le_bytes(size) as usize;
        if &magic != b"i3-ipc" || reply != kind.to_le_bytes() || n > crate::wire::MAX {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut data = vec![0; n];
        sock.read_exact(&mut data)?;
        Ok(serde_json::from_slice(&data)?)
    }

    pub fn command(&self, cmd: &str) -> io::Result<()> {
        let v = self.ipc(0, cmd)?;
        if v[0]["success"] != true {
            return Err(io::Error::other(
                v[0]["error"]
                    .as_str()
                    .unwrap_or("sway command failed.")
                    .to_owned(),
            ));
        }
        Ok(())
    }

    pub fn windows(&mut self) -> io::Result<Value> {
        let mut killed = false;
        self.children
            .retain_mut(|(child, browser)| match child.try_wait() {
                Ok(Some(exit)) => {
                    killed |= *browser && exit.signal() == Some(9);
                    false
                }
                Ok(None) => true,
                Err(_) => false,
            });
        if killed {
            return Err(io::Error::other(
                "The browser was killed. Open the screen again.",
            ));
        }
        let mut windows = vec![];
        collect(&self.ipc(4, "")?, &mut windows);
        Ok(Value::Array(windows))
    }

    pub fn open(&mut self, what: &str) -> io::Result<()> {
        let address = tools::address(what);
        let firefox = address || matches!(what.rsplit('/').next(), Some("firefox" | "firefox-esr"));
        let program = if address {
            browser().ok_or_else(|| io::Error::other("Firefox is not installed."))?
        } else {
            what
        };
        let command = || {
            let mut cmd = self.user.command(program);
            cmd.env("WAYLAND_DISPLAY", &self.display)
                .env("SWAYSOCK", &self.ipc);
            if firefox {
                cmd.args(["--profile", PROFILE]);
            }
            cmd
        };
        if !firefox {
            self.children
                .push((command().spawn().map_err(open_error)?, false));
            return Ok(());
        }
        if self.opening.is_some() {
            return Err(io::Error::other("Firefox is still opening a tab."));
        }
        let running = self
            .children
            .iter_mut()
            .any(|(child, browser)| *browser && matches!(child.try_wait(), Ok(None)));
        let address = if address { what } else { "about:blank" };
        let (opening, first) = Opening::start(command(), address, running).map_err(open_error)?;
        if let Some(child) = first {
            self.children.push((child, true));
        }
        self.opening = Some(opening);
        Ok(())
    }

    pub fn cancel_open(&mut self) {
        self.opening = None;
    }

    pub fn opened(&mut self) -> io::Result<bool> {
        let Some(mut request) = self.opening.take() else {
            return Ok(true);
        };
        if request.poll(|| {
            let Some((child, _)) = self.children.iter_mut().rev().find(|(_, browser)| *browser)
            else {
                return Err(io::Error::other(
                    "Firefox stopped before opening the address.",
                ));
            };
            if child.try_wait()?.is_some() {
                return Err(io::Error::other(
                    "Firefox stopped before opening the address.",
                ));
            }
            let pid = child.id();
            Ok(has_window(&self.ipc(4, "")?, pid))
        })? {
            return Ok(true);
        }
        self.opening = Some(request);
        Ok(false)
    }
}

impl Drop for Sway {
    fn drop(&mut self) {
        for (child, _) in &mut self.children {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn open_error(e: io::Error) -> io::Error {
    if e.kind() == io::ErrorKind::PermissionDenied {
        io::Error::other(
            "The screen has its own user. Copy the program to a place that everyone can read and run.",
        )
    } else {
        e
    }
}

fn collect(node: &Value, out: &mut Vec<Value>) {
    if node["type"] == "con" && !node["pid"].is_null() {
        out.push(json!({"id":node["id"],"title":node["name"].as_str().unwrap_or_default().chars().take(512).collect::<String>(),"focused":node["focused"]}));
    }
    for k in ["nodes", "floating_nodes"] {
        if let Some(children) = node[k].as_array() {
            for child in children {
                collect(child, out);
            }
        }
    }
}

fn has_window(node: &Value, pid: u32) -> bool {
    node["pid"] == pid
        || ["nodes", "floating_nodes"].iter().any(|key| {
            node[*key]
                .as_array()
                .is_some_and(|nodes| nodes.iter().any(|child| has_window(child, pid)))
        })
}
