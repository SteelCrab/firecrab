//! The window process owns both ends of the SSH stream after START.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use fc_wire::{Args, Failure, Host, Report, Size};

use super::super::access::{Access, private_dir, store};
use super::super::shell::{Lack, Place, clean_line};
use super::query::last_lines;
use super::{App, Icon, Problem, launchers, server};

fn program_at(exe: &std::path::Path) -> PathBuf {
    #[cfg(target_os = "macos")]
    if let Some(bin) = exe.parent().filter(|p| p.ends_with("Contents/MacOS"))
        && let Some(contents) = bin.parent()
    {
        let helper = contents.join("Helpers/Firecrab App.app/Contents/MacOS/firecrab-app");
        if helper.is_file() {
            return helper;
        }
    }
    exe.with_file_name(format!("firecrab-desktop{}", std::env::consts::EXE_SUFFIX))
}

pub trait WindowHost {
    fn open(&self, vm: &Place, line: &str) -> Result<Command, Lack>;

    fn program(&self) -> Result<Command, Problem> {
        #[cfg(target_os = "linux")]
        if !["WAYLAND_DISPLAY", "DISPLAY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|s| !s.is_empty()))
        {
            return Err(Lack::NoScreen.into());
        }
        let exe = std::env::current_exe().map_err(|_| Problem::WindowMissing)?;
        let path = program_at(&exe);
        if !path.is_file() {
            return Err(Problem::WindowMissing);
        }
        Ok(Command::new(path))
    }
}

impl WindowHost for Access {
    fn open(&self, vm: &Place, line: &str) -> Result<Command, Lack> {
        let mut ssh = self.ssh(vm)?;
        ssh.args(["-T", "-o", "ClearAllForwardings=yes"])
            .arg(format!("root@{}", vm.address))
            .arg(line);
        Ok(ssh)
    }
}

pub struct Display {
    root: PathBuf,
}

impl Display {
    pub fn new(root: PathBuf) -> Result<Self, Problem> {
        if !root.is_absolute() {
            return Err(Problem::Invalid);
        }
        Ok(Self { root })
    }

    pub(super) fn args(
        &self,
        vm: &Place,
        app: &App,
        lang: &str,
        icon: Option<&Icon>,
        launcher: Option<&launchers::Launcher>,
    ) -> Args {
        let identity = if vm.id.is_empty() { &vm.name } else { &vm.id };
        let key = launcher.map_or_else(
            || launchers::key(identity, &app.id),
            launchers::Launcher::key,
        );
        let key = format!("firecrab-{key}");
        let folder = private_dir(&self.root).ok().map(|_| &self.root);
        let size = folder
            .map(|dir| dir.join(&key))
            .filter(|path| {
                path.symlink_metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= 128)
            })
            .and_then(|path| std::fs::File::open(path).ok())
            .and_then(|file| serde_json::from_reader::<_, Size>(file.take(128)).ok())
            .filter(|s| s.w != 0 && s.h != 0);
        let icon = icon.and_then(|icon| {
            let path = folder?.join(&key).with_extension("png");
            store(&path, &icon.bytes).ok()?;
            Some(path)
        });
        Args {
            key,
            sandbox: vm.name.clone(),
            app: app.name.clone(),
            terminal: app.categories.iter().any(|c| c == "TerminalEmulator"),
            lang: lang.into(),
            icon,
            size,
        }
    }

    pub(super) fn bridge(
        &self,
        host: &dyn WindowHost,
        vm: &Place,
        mut program: Command,
        args: &Args,
        start: Host,
    ) -> Result<Window, Problem> {
        let mut packet = vec![];
        start.write(&mut packet).map_err(|_| Problem::Invalid)?;
        let json = serde_json::to_string(args).map_err(|_| Problem::Invalid)?;
        let mut ssh = host.open(vm, server::START)?;
        ssh.stdin(Stdio::piped()).stdout(Stdio::piped());
        let ssh = Process::spawn(ssh, None)?;
        let (mut input, output, errors) = {
            let mut child = ssh.0.lock().map_err(|_| Problem::Busy)?;
            (
                child.stdin.take().ok_or(Problem::Invalid)?,
                child.stdout.take().ok_or(Problem::Invalid)?,
                child.stderr.take().ok_or(Problem::Invalid)?,
            )
        };
        let tail = thread::Builder::new()
            .spawn(move || tail(errors))
            .map_err(Lack::from)?;
        let (sent, receive) = mpsc::channel();
        thread::Builder::new()
            .spawn(move || {
                let _ = sent.send(input.write_all(&packet).map(|_| input));
            })
            .map_err(Lack::from)?;
        let input = receive
            .recv_timeout(Duration::from_secs(10))
            .map_err(|_| Problem::NoAnswer)?
            .map_err(Lack::from)?;
        program
            .arg("--app-window")
            .arg(json)
            .stdin(output)
            .stdout(input);
        // Command retains its Stdio handles even after spawn.
        // stdin/stdout belong exclusively to the SSH stream. A private, per-viewer
        // mailbox carries the latest name even if several renames coalesce.
        let path = self
            .root
            .join(format!("{}.name", super::super::shell::nonce()?));
        program.env("FC_WINDOW_NAME", &path);
        let count = Arc::new(AtomicUsize::new(1));
        let control = Arc::new(Control {
            id: vm.id.clone(),
            name: Mutex::new(args.sandbox.clone()),
            path,
            count: count.clone(),
            listening: AtomicBool::default(),
            question: AtomicBool::default(),
        });
        let viewer = Process::spawn(program, Some(control.clone()))?;
        let reports = viewer
            .0
            .lock()
            .map_err(|_| Problem::Busy)?
            .stderr
            .take()
            .ok_or(Problem::Invalid)?;
        let (send, events) = mpsc::channel();
        let size = self.root.join(&args.key);
        let connection = ssh.0.clone();
        let process = viewer.0.clone();
        thread::Builder::new()
            .spawn(move || {
                let mut noise = Vec::new();
                let result = read_reports(reports, &send, size, &control, &mut noise);
                let viewer_status = reap(&process);
                let status = reap(&connection);
                let lines = tail.join().unwrap_or_default();
                let end = result.and_then(|end| match end {
                    Some(ended) => Ok(ended),
                    None if viewer_status? == Some(0) => Ok(Ended {
                        code: status?,
                        lines,
                    }),
                    None if noise.is_empty() => Err(Problem::WindowClosed),
                    None => Err(Problem::Ended(noise)),
                });
                let _ = send.send(Event::End(end));
            })
            .map_err(Lack::from)?;
        Ok(Window {
            count,
            _viewer: viewer,
            attempt: super::launch::Attempt::Remembered,
            shown: false,
            _ssh: ssh,
            events,
            end: None,
        })
    }
}

type Shared = Arc<Mutex<Child>>;
#[derive(Default)]
struct Control {
    count: Arc<AtomicUsize>,
    id: String,
    name: Mutex<String>,
    path: PathBuf,
    listening: AtomicBool,
    question: AtomicBool,
}

impl Drop for Control {
    fn drop(&mut self) {
        if !self.path.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn viewers() -> Vec<Arc<Control>> {
    let children = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
    children
        .iter()
        .flat_map(|c| &c.list)
        .filter_map(|entry| entry.viewer.upgrade())
        .collect()
}

pub(crate) fn rename(vms: &[crate::host::Vm]) {
    for viewer in viewers() {
        let Some(vm) = vms
            .iter()
            .find(|vm| !viewer.id.is_empty() && viewer.id == vm.id)
        else {
            continue;
        };
        let mut name = viewer.name.lock().unwrap_or_else(|e| e.into_inner());
        if *name != vm.name
            && crate::host::valid_name(&vm.name)
            && viewer
                .path
                .parent()
                .is_some_and(|dir| private_dir(dir).is_ok())
            && store(&viewer.path, vm.name.as_bytes()).is_ok()
        {
            name.clone_from(&vm.name);
        }
    }
}

#[cfg(feature = "window")]
pub(crate) fn read_name(path: &std::path::Path) -> Option<String> {
    let mut name = String::new();
    // valid_name permits at most 63 ASCII bytes. Reject instead of truncating.
    std::fs::File::open(path)
        .ok()?
        .take(64)
        .read_to_string(&mut name)
        .ok()?;
    crate::host::valid_name(&name).then_some(name)
}

struct Entry {
    child: Weak<Mutex<Child>>,
    viewer: Weak<Control>,
}

struct Children {
    list: Vec<Entry>,
    closing: bool,
}

static CHILDREN: Mutex<Option<Children>> = Mutex::new(Some(Children {
    list: Vec::new(),
    closing: false,
}));

struct Process(Shared);

impl Process {
    fn spawn(mut command: Command, viewer: Option<Arc<Control>>) -> Result<Self, Problem> {
        let mut children = CHILDREN.lock().map_err(|_| Problem::Busy)?;
        let children = children
            .as_mut()
            .filter(|c| !c.closing)
            .ok_or(Lack::Stopped)?;
        let child = command.stderr(Stdio::piped()).spawn().map_err(Lack::from)?;
        let child = Arc::new(Mutex::new(child));
        children.list.retain(|p| p.child.strong_count() != 0);
        children.list.push(Entry {
            child: Arc::downgrade(&child),
            viewer: viewer.as_ref().map(Arc::downgrade).unwrap_or_default(),
        });
        Ok(Self(child))
    }
}

fn stop(child: &Mutex<Child>) {
    let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
    let _ = child.kill();
    let _ = child.wait();
}

impl Drop for Process {
    fn drop(&mut self) {
        stop(&self.0);
    }
}

// Signal handlers and the main thread can exit before the watcher threads get to Drop.
pub fn end_all() {
    let children = CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).take();
    for child in children
        .into_iter()
        .flat_map(|c| c.list)
        .filter_map(|p| p.child.upgrade())
    {
        stop(&child);
    }
}

fn reap(ssh: &Mutex<Child>) -> Result<Option<i32>, Problem> {
    let began = Instant::now();
    loop {
        let status = ssh
            .lock()
            .map_err(|_| Problem::Busy)?
            .try_wait()
            .map_err(Lack::from)?;
        if let Some(status) = status {
            return Ok(status.code());
        }
        if began.elapsed() >= Duration::from_secs(3) {
            stop(ssh);
            return Ok(None);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn tail(mut errors: impl Read) -> Vec<String> {
    let mut bytes = vec![];
    let mut buf = [0; 8192];
    loop {
        match errors.read(&mut buf) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Ok(0) | Err(_) => break,
            Ok(n) => {
                bytes.extend_from_slice(&buf[..n]);
                bytes.drain(..bytes.len().saturating_sub(65536));
            }
        }
    }
    last_lines(&String::from_utf8_lossy(&bytes))
}

fn read_reports(
    reader: impl Read,
    send: &mpsc::Sender<Event>,
    path: PathBuf,
    control: &Control,
    noise: &mut Vec<String>,
) -> Result<Option<Ended>, Problem> {
    let mut input = BufReader::new(reader);
    let mut line = vec![];
    let mut shown = false;
    let mut end = None;
    loop {
        line.clear();
        // Driver diagnostics can be arbitrarily long, even without a newline.
        let n = input
            .by_ref()
            .take(66_000)
            .read_until(b'\n', &mut line)
            .map_err(Lack::from)?;
        if n == 0 {
            return Ok(end);
        }
        if n == 66_000 && !line.ends_with(b"\n") {
            input.skip_until(b'\n').map_err(Lack::from)?;
            continue;
        }
        match std::str::from_utf8(&line).ok().and_then(Report::parse) {
            Some(Report::Listening) => control.listening.store(true, Ordering::Release),
            Some(Report::Question { open }) => control.question.store(open, Ordering::Release),
            Some(Report::Windows { count }) if count <= fc_wire::MAX_WINDOWS => {
                control.count.store(count, Ordering::Relaxed);
            }
            Some(Report::Shown) if !shown => {
                shown = true;
                let _ = send.send(Event::Shown);
            }
            Some(Report::Size { w, h }) if w != 0 && h != 0 => {
                if path.parent().is_some_and(|dir| private_dir(dir).is_ok())
                    && let Ok(bytes) = serde_json::to_vec(&Size { w, h })
                {
                    let _ = store(&path, &bytes);
                }
            }
            Some(Report::Ended { code, lines }) => {
                end = Some(Ended {
                    code,
                    lines: lines
                        .iter()
                        .map(|s| clean_line(s, 800))
                        .filter(|s| !s.is_empty())
                        .collect(),
                });
            }
            Some(Report::Failed { why }) => {
                return Err(match why {
                    Failure::NoScreen => Lack::NoScreen.into(),
                    Failure::Graphics => Problem::Graphics,
                    Failure::Limit | Failure::Broken => Problem::WindowLimit,
                    Failure::NoAnswer => Problem::NoAnswer,
                });
            }
            None => {
                let text = clean_line(String::from_utf8_lossy(&line).trim(), 800);
                if !text.is_empty() {
                    if noise.len() == 20 {
                        noise.remove(0);
                    }
                    noise.push(text);
                }
            }
            _ => {}
        }
    }
}

#[derive(Clone)]
pub struct Ended {
    pub code: Option<i32>,
    pub lines: Vec<String>,
}

enum Event {
    Shown,
    End(Result<Ended, Problem>),
}

pub struct Window {
    pub(crate) count: Arc<AtomicUsize>,
    _viewer: Process,
    pub(super) attempt: super::launch::Attempt,
    pub(super) shown: bool,
    _ssh: Process,
    events: mpsc::Receiver<Event>,
    end: Option<Result<Ended, Problem>>,
}

impl Window {
    pub(crate) fn notice(&self) -> Option<(&'static str, String)> {
        self.attempt.notice()
    }

    pub(super) fn started(&mut self, wait: Duration) -> Result<Option<Ended>, Problem> {
        match self.events.recv_timeout(wait) {
            Ok(Event::End(ended)) => self.end = Some(ended),
            Err(mpsc::RecvTimeoutError::Disconnected) => return Err(Problem::WindowClosed),
            Ok(Event::Shown) => self.shown = true,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        self.end.clone().transpose()
    }

    pub fn ended(&mut self) -> Result<Option<Ended>, Problem> {
        if self.end.is_some() {
            return self.end.clone().transpose();
        }
        self.started(Duration::ZERO)
    }
}

#[cfg(test)]
mod tests;

// No new bridge may appear between the last reply and the end of the session.
#[cfg(any(test, feature = "window"))]
pub(crate) fn quit_windows(wait: Duration, allow: impl FnOnce() -> bool) -> bool {
    let mut pending = {
        let mut guard = CHILDREN.lock().unwrap_or_else(|e| e.into_inner());
        let Some(children) = guard.as_mut() else {
            return allow();
        };
        if children.closing {
            return false;
        }
        children.closing = true;
        children
            .list
            .iter()
            .filter_map(|entry| Some((entry.child.upgrade()?, entry.viewer.upgrade()?, false)))
            .collect::<Vec<_>>()
    };
    let until = Instant::now() + wait;
    loop {
        let mut blocked = false;
        let mut waiting = false;
        pending.retain_mut(|(child, control, asked)| {
            let mut child = child.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(child.try_wait(), Ok(Some(_))) {
                return false;
            }
            if !*asked && control.listening.load(Ordering::Acquire) {
                *asked = super::quit::request(child.id());
            }
            if control.question.load(Ordering::Acquire) {
                blocked = true;
            } else {
                waiting = true;
            }
            true
        });
        if !waiting || Instant::now() >= until {
            if blocked || !allow() {
                if let Some(children) = CHILDREN.lock().unwrap_or_else(|e| e.into_inner()).as_mut()
                {
                    children.closing = false;
                }
                return false;
            }
            end_all();
            return true;
        }
        thread::sleep(Duration::from_millis(10));
    }
}
