//! One emulator and input queue, with an SSH connection or a local terminal device.
#[cfg(unix)]
#[path = "session/unix.rs"]
mod pty;
#[cfg(windows)]
#[path = "session/windows.rs"]
mod pty;

use crate::commands::{Exit, Stop as Cancel};

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::guest::account::{self, Account};
use crate::guest::shell::{End, Lack, Limit, Line, Output, Place, Shell, Stop};

use super::grid::Screen;
use super::{Kind, Size, Source, State, Wake};

/// Waits this long after the last change before the size goes to the sandbox.
const SETTLE: Duration = Duration::from_millis(100);
const READ: usize = 64 * 1024;
/// Writes waiting for the sandbox. A full queue drops the newest input, never the app.
const QUEUE: usize = 256;
/// A sandbox that just turned on answers within this, even on its first start.
const WAIT: Duration = crate::guest::access::FIRST_START;
const AGAIN: Duration = Duration::from_secs(1);
/// A program that ran this long ended on purpose, with whatever code.
const SHORT: Duration = Duration::from_secs(3);
const PROBE: Limit = Limit {
    time: Duration::from_secs(10),
    bytes: 4096,
    ..Limit::READ
};

/// Nothing once the program of the terminal is gone: its device may be another's by then.
const RESIZE: &str = r#"f=/run/firecrab/terminals/$1
[ -f "$f" ] || exit 3
read -r device pid < "$f" && kill -0 "$pid" 2>/dev/null || exit 4
exec stty -F "$device" rows "$2" cols "$3"
"#;

/// The process groups of every terminal, for an app that ends by a signal without its drops.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Ends every terminal's transport now: the app is about to exit.
pub fn end_all() {
    end(&RUNNING);
}

fn end(list: &Mutex<Vec<u32>>) {
    let groups = std::mem::take(&mut *list.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(unix)]
    for pid in groups {
        if let Some(pid) = rustix::process::Pid::from_raw(pid as i32) {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
    }
    #[cfg(windows)]
    drop(groups);
}

fn forget(pid: u32) {
    RUNNING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|p| *p != pid);
}

pub(super) struct Inner {
    pub screen: Screen,
    pub state: State,
    pub title: Option<String>,
    pub account: Option<String>,
    pub link: Option<String>,
    /// Why it never started.
    pub lack: Option<Lack>,
    /// Ended and nothing left to show: gone from the list.
    pub done: bool,
    pub generation: u64,
}

enum Transport {
    Ssh(Child),
    Command(Cancel),
}

pub(crate) struct Local(pub(super) Arc<Shared>);

impl Local {
    pub(crate) fn run(self, command: Result<Command, String>, stop: Cancel) -> Exit {
        let shared = self.0;
        *shared.child.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(Transport::Command(stop.clone()));
        let exit = match command {
            _ if stop.asked() || shared.closed() => Exit::Stopped,
            Ok(command) => match pty::run(&shared, command, &stop) {
                Ok(exit) => exit,
                Err(error) if shared.lock().state == State::Starting => {
                    Exit::NotStarted(error.to_string())
                }
                Err(error) => Exit::Failed(error.to_string()),
            },
            Err(reason) => Exit::NotStarted(reason),
        };
        let mut inner = shared.lock();
        inner.state = State::Ended(match exit {
            Exit::Code(code) => Some(code),
            Exit::Signal(signal) => Some(128 + signal),
            _ => None,
        });
        shared.row_changed(inner);
        shared
            .child
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        shared.close();
        exit
    }
}

pub(super) struct Shared {
    pub inner: Mutex<Inner>,
    child: Mutex<Option<Transport>>,
    input: Mutex<Option<SyncSender<Vec<u8>>>>,
    /// The other end of `input` until the program runs: what the person typed before waits.
    typed: Mutex<Option<Receiver<Vec<u8>>>>,
    size: Mutex<Option<(Size, Instant)>>,
    resized: Condvar,
    closed: AtomicBool,
    /// New output no face has drawn yet: `frame` clears it.
    pending: AtomicBool,
    /// A new title, state, link or end no face has read yet: `rows` clears it. A hidden
    /// terminal full of output still rings only once.
    row_pending: AtomicBool,
    /// Others waiting for the lock: the reader lets them in between two reads.
    waiting: AtomicUsize,
    /// Reads of output so far, for the test that the reader lets the faces in.
    #[cfg(test)]
    pub reads: AtomicUsize,
    wake: Wake,
}

impl Shared {
    pub fn new(size: Size, wake: Wake) -> Arc<Self> {
        let (tx, rx) = sync_channel(QUEUE);
        Arc::new(Self {
            inner: Mutex::new(Inner {
                screen: Screen::new(size),
                state: State::Starting,
                title: None,
                account: None,
                link: None,
                lack: None,
                done: false,
                generation: 1,
            }),
            child: Mutex::new(None),
            input: Mutex::new(Some(tx)),
            typed: Mutex::new(Some(rx)),
            size: Mutex::new(None),
            resized: Condvar::new(),
            closed: AtomicBool::new(false),
            pending: AtomicBool::new(false),
            row_pending: AtomicBool::new(false),
            waiting: AtomicUsize::new(0),
            #[cfg(test)]
            reads: AtomicUsize::new(0),
            wake,
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.waiting.fetch_add(1, Ordering::AcqRel);
        let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        self.waiting.fetch_sub(1, Ordering::AcqRel);
        inner
    }

    /// Something changed: the face hears it once until it looks again. The lock goes first:
    /// a face reads the terminal when it hears.
    pub fn changed(&self, inner: MutexGuard<'_, Inner>) {
        self.told(inner, false);
    }

    /// A change of the row: its title, state, link or end.
    pub fn row_changed(&self, inner: MutexGuard<'_, Inner>) {
        self.told(inner, true);
    }

    fn told(&self, mut inner: MutexGuard<'_, Inner>, row: bool) {
        inner.generation += 1;
        drop(inner);
        let output = !self.pending.swap(true, Ordering::AcqRel);
        let row = row && !self.row_pending.swap(true, Ordering::AcqRel);
        if output || row {
            (self.wake)();
        }
    }

    pub fn seen(&self) {
        self.pending.store(false, Ordering::Release);
    }

    pub fn row_seen(&self) {
        self.row_pending.store(false, Ordering::Release);
    }

    fn set(&self, state: State) {
        let mut inner = self.lock();
        if inner.state != state {
            inner.state = state;
            self.row_changed(inner);
        }
    }

    /// Bytes for the program. False when they could not be queued.
    pub fn send(&self, bytes: Vec<u8>) -> bool {
        if bytes.is_empty() {
            return true;
        }
        let input = self.input.lock().unwrap_or_else(|e| e.into_inner());
        match input.as_ref().map(|tx| tx.try_send(bytes)) {
            Some(Ok(())) => true,
            Some(Err(TrySendError::Full(_) | TrySendError::Disconnected(_))) | None => false,
        }
    }

    pub fn resize(&self, size: Size) {
        let mut wanted = self.size.lock().unwrap_or_else(|e| e.into_inner());
        *wanted = Some((size, Instant::now() + SETTLE));
        self.resized.notify_all();
    }

    /// Ends the transport. The sandbox hangs up its side.
    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
        self.input.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.resized.notify_all();
        match self.child.lock().unwrap_or_else(|e| e.into_inner()).take() {
            Some(Transport::Ssh(mut child)) => stop(&mut child),
            Some(Transport::Command(stop)) => stop.ask(),
            None => (),
        }
    }

    pub fn closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }

    /// Sleeps for `time` unless the terminal closes first. False when it did.
    fn pause(&self, time: Duration) -> bool {
        let end = Instant::now() + time;
        let mut wanted = self.size.lock().unwrap_or_else(|e| e.into_inner());
        while !self.closed() && Instant::now() < end {
            let left = end.saturating_duration_since(Instant::now());
            wanted = self
                .resized
                .wait_timeout(wanted, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        !self.closed()
    }
}

pub(super) struct Start {
    pub id: String,
    pub vm: Place,
    pub kind: Kind,
    pub source: Source,
    pub words: crate::words::Words,
}

/// Connects, runs the terminal until it ends, and says how it ended.
pub(super) fn run(shared: Arc<Shared>, start: Start) {
    let child = match connect(&shared, &start) {
        Ok(Some(child)) => child,
        Ok(None) => return,
        Err(lack) => {
            let mut inner = shared.lock();
            if !shared.closed() {
                inner.state = State::Lost;
                inner.lack = Some(lack);
                shared.row_changed(inner);
            } else {
                drop(inner);
            }
            shared.close();
            return;
        }
    };
    let begun = Instant::now();
    let ended = serve(&shared, child, &start);
    let mut inner = shared.lock();
    if !shared.closed() {
        inner.state = ended;
        inner.done = done(&start.kind, begun.elapsed(), ended);
        shared.row_changed(inner);
    } else {
        drop(inner);
    }
    shared.close();
}

/// Whether an ended terminal goes away. A shell that ran for a while ends with the code of
/// its last command, so only a quick failure stays to be read.
fn done(kind: &Kind, ran: Duration, state: State) -> bool {
    match state {
        State::Ended(Some(0)) => true,
        State::Ended(_) => !matches!(kind, Kind::SignIn(_)) && ran >= SHORT,
        _ => false,
    }
}

/// A sandbox that is still starting, or whose SSH server does not listen yet.
fn starting(lack: &Lack) -> bool {
    match lack {
        Lack::Starting => true,
        Lack::NoAnswer(text) => crate::guest::access::not_listening(text),
        _ => false,
    }
}

/// Ask until the sandbox answers. A closed terminal needs no further work.
fn ask(
    shared: &Shared,
    shell: &dyn Shell,
    start: &Start,
) -> Result<Option<(String, String)>, Lack> {
    let end = Instant::now() + WAIT;
    let shell = &Waiting(shell);
    loop {
        let answer = match start.kind {
            Kind::Shell | Kind::Folder(_) => account::account(shell, &start.vm, &mut || {
                shared.set(State::Account);
            })
            .map(|answer| {
                let words = start.words;
                Some(match answer {
                    Account::User(user) => (user, words.t("account.earlier").to_owned()),
                    Account::Root(root) => {
                        let mut notice =
                            words.fill("account.terminal", &[("reason", words.t(root.reason))]);
                        if !root.detail.is_empty() {
                            notice.push_str("\r\n");
                            notice.push_str(&root.detail);
                        }
                        (String::new(), notice)
                    }
                })
            }),
            _ => shell
                .run(&start.vm, "exit 0", &[], PROBE)
                .map(|_| Some((String::new(), String::new()))),
        };
        match answer {
            Err(lack) if starting(&lack) => {
                if Instant::now() >= end {
                    return Err(Lack::Timeout);
                }
                shared.set(State::Waiting);
                if !shared.pause(AGAIN) {
                    return Ok(None);
                }
            }
            answer => return answer,
        }
    }
}

/// The questions of `ask`: only this terminal waits for the start, not every page of the sandbox.
struct Waiting<'a>(&'a dyn Shell);

impl Shell for Waiting<'_> {
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        self.0.run_waiting(vm, script, args, limit)
    }

    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        self.0.follow(vm, script, args, stop, line)
    }
}

fn connect(shared: &Arc<Shared>, start: &Start) -> Result<Option<Child>, Lack> {
    let shell = (start.source)()?;
    let Some((account, notice)) = ask(shared, shell.as_ref(), start)? else {
        return Ok(None);
    };
    shared.set(State::Starting);
    if start.kind == Kind::Shell {
        let mut inner = shared.lock();
        inner.account = Some(if account.is_empty() { "root" } else { &account }.into());
        shared.row_changed(inner);
    }
    let size = shared.lock().screen.size();
    let rows = size.rows.to_string();
    let cols = size.cols.to_string();
    let sandbox = format!("FIRECRAB_SANDBOX={}", start.vm.name);
    let mut args = vec![
        "env",
        &sandbox,
        "sh",
        "-c",
        include_str!("start.sh"),
        "firecrab-terminal",
        &start.id,
        &rows,
        &cols,
        &account,
    ];
    if matches!(start.kind, Kind::Shell | Kind::Folder(_)) {
        args.extend(["--notice", &notice]);
    }
    let line;
    match &start.kind {
        Kind::Command(_) => return Err(Lack::Invalid),
        Kind::Shell => (),
        Kind::Folder(folder) => args.extend([
            "--folder",
            folder.to_str().filter(|p| p.starts_with('/')).unwrap_or(""),
            start.words.t("term.folder_home"),
        ]),
        Kind::Container(name) => args.extend(crate::guest::podbag::exec(name)),
        Kind::SignIn(provider) => {
            line = crate::ai::setup::sign_in_line(
                &crate::ai::setup::login_line(*provider).ok_or(Lack::Invalid)?,
            );
            args.extend(["sh", "-lc", &line]);
        }
    }
    let base = shell.command(&start.vm, &args, true)?;
    let mut command = escape_free(&base);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    if shared.closed() {
        return Ok(None);
    }
    let child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    RUNNING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(child.id());
    let resizer = shared.clone();
    let (vm, id) = (start.vm.clone(), start.id.clone());
    std::thread::spawn(move || resizes(&resizer, shell.as_ref(), &vm, &id, size));
    Ok(Some(child))
}

/// The same transport without the escape character: `~.` belongs to the program.
fn escape_free(base: &Command) -> Command {
    let mut command = Command::new(base.get_program());
    for (name, value) in base.get_envs() {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    if let Some(dir) = base.get_current_dir() {
        command.current_dir(dir);
    }
    for arg in base.get_args() {
        if arg == "-tt" {
            command.args(["-e", "none"]);
        }
        command.arg(arg);
    }
    command
}

fn serve(shared: &Arc<Shared>, mut child: Child, start: &Start) -> State {
    let (Some(mut out), Some(err), Some(input)) =
        (child.stdout.take(), child.stderr.take(), child.stdin.take())
    else {
        stop(&mut child);
        return State::Lost;
    };
    let Some(rx) = shared
        .typed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
    else {
        stop(&mut child);
        return State::Lost;
    };
    *shared.child.lock().unwrap_or_else(|e| e.into_inner()) = Some(Transport::Ssh(child));
    if shared.closed() {
        shared.close();
    }
    std::thread::spawn(move || write(input, &rx));
    let errors = shared.clone();
    let side = std::thread::spawn(move || {
        let mut err = err;
        let mut buf = [0; 4096];
        let mut within = false;
        while let Ok(n @ 1..) = err.read(&mut buf) {
            let text = String::from_utf8_lossy(&buf[..n]);
            let column = errors.lock().screen.column();
            take(&errors, apart(&text, column, within).as_bytes(), false);
            within = !text.ends_with('\n');
        }
    });
    let mut buf = vec![0; READ];
    let sign_in = matches!(start.kind, Kind::SignIn(_));
    loop {
        match out.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => take(shared, &buf[..n], sign_in),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let _ = side.join();
    let code = loop {
        let mut slot = shared.child.lock().unwrap_or_else(|e| e.into_inner());
        let Some(Transport::Ssh(child)) = slot.as_mut() else {
            return State::Ended(None);
        };
        match child.try_wait() {
            Ok(Some(status)) => {
                if let Some(Transport::Ssh(child)) = slot.take() {
                    forget(child.id());
                }
                break status.code();
            }
            Ok(None) => {
                drop(slot);
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(_) => break None,
        }
    };
    match code {
        Some(255) => State::Lost,
        code => State::Ended(code),
    }
}

/// ssh's own words on lines of their own, like a terminal shows them. `within` when its last
/// words ended in the middle of a line, which these go on with.
fn apart(text: &str, column: usize, within: bool) -> String {
    let text = text.replace('\n', "\r\n");
    if within || column == 0 {
        return text;
    }
    format!("\r\n{text}")
}

/// Output goes straight into the emulator. Its answers go back to the program.
fn take(shared: &Shared, bytes: &[u8], sign_in: bool) {
    let mut inner = shared.inner.lock().unwrap_or_else(|e| e.into_inner());
    #[cfg(test)]
    shared.reads.fetch_add(1, Ordering::Relaxed);
    let row = (inner.title.clone(), inner.link.clone(), inner.state);
    let heard = inner.screen.read(bytes);
    if let Some(title) = heard.title {
        let title = crate::guest::shell::clean(&title)
            .chars()
            .take(40)
            .collect::<String>();
        inner.title = (!title.trim().is_empty()).then_some(title);
    }
    if sign_in {
        let frame = inner.screen.frame(0);
        if let Some(link) = frame
            .links
            .iter()
            .rev()
            .find(|l| super::sign_in_address(&l.url))
        {
            inner.link = Some(link.url.clone());
        }
    }
    if matches!(inner.state, State::Starting | State::Account) {
        inner.state = State::Running;
    }
    if row != (inner.title.clone(), inner.link.clone(), inner.state) {
        shared.row_changed(inner);
    } else {
        shared.changed(inner);
    }
    shared.send(heard.answer);
    // A lock is not fair: without this, a flood of output keeps the face out.
    let until = Instant::now() + Duration::from_millis(5);
    while shared.waiting.load(Ordering::Acquire) > 0 && Instant::now() < until {
        std::thread::yield_now();
    }
}

fn write(mut input: impl Write, rx: &Receiver<Vec<u8>>) {
    for bytes in rx {
        if input
            .write_all(&bytes)
            .and_then(|()| input.flush())
            .is_err()
        {
            return;
        }
    }
}

/// The newest size, one at a time, after it stayed for a moment.
fn resizes(shared: &Shared, shell: &dyn Shell, vm: &Place, id: &str, mut sent: Size) {
    loop {
        let mut wanted = shared.size.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if shared.closed() {
                return;
            }
            match *wanted {
                Some((_, at)) if at <= Instant::now() => break,
                Some((_, at)) => {
                    let left = at.saturating_duration_since(Instant::now());
                    wanted = shared
                        .resized
                        .wait_timeout(wanted, left)
                        .unwrap_or_else(|e| e.into_inner())
                        .0;
                }
                None => {
                    wanted = shared
                        .resized
                        .wait(wanted)
                        .unwrap_or_else(|e| e.into_inner());
                }
            }
        }
        let Some((size, _)) = wanted.take() else {
            continue;
        };
        drop(wanted);
        if size == sent {
            continue;
        }
        let (rows, cols) = (size.rows.to_string(), size.cols.to_string());
        let limit = Limit {
            time: Duration::from_secs(5),
            bytes: 4096,
            ..Limit::READ
        };
        match shell.run(vm, RESIZE, &[id, &rows, &cols], limit) {
            Ok(out) if out.code == 0 => sent = size,
            // Not there yet: try again once the terminal is.
            Ok(out) if out.code == 3 => {
                std::thread::sleep(Duration::from_millis(200));
                let mut again = shared.size.lock().unwrap_or_else(|e| e.into_inner());
                again.get_or_insert((size, Instant::now()));
            }
            _ => (),
        }
    }
}

/// The transport and, on this computer, everything it started.
fn stop(child: &mut Child) {
    forget(child.id());
    #[cfg(unix)]
    if let Some(pid) = rustix::process::Pid::from_raw(child.id() as i32) {
        let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::Provider;

    #[test]
    fn only_a_quick_failure_or_a_lost_connection_stays() {
        let (quick, long) = (Duration::from_secs(1), SHORT);
        for kind in [Kind::Shell, Kind::Container("web".into())] {
            assert!(done(&kind, quick, State::Ended(Some(0))));
            assert!(!done(&kind, quick, State::Ended(Some(1))));
            assert!(!done(&kind, quick, State::Ended(None)));
            assert!(done(&kind, long, State::Ended(Some(1))));
            assert!(done(&kind, long, State::Ended(None)));
            assert!(!done(&kind, long, State::Lost));
        }
        let sign_in = Kind::SignIn(Provider::Claude);
        assert!(done(&sign_in, quick, State::Ended(Some(0))));
        assert!(!done(&sign_in, long, State::Ended(Some(1))));
    }

    #[test]
    fn only_a_starting_sandbox_or_a_refused_connection_is_asked_again() {
        assert!(starting(&Lack::Starting));
        assert!(starting(&Lack::NoAnswer(
            "ssh: connect to host 10.0.0.2 port 22: Connection refused".into()
        )));
        assert!(starting(&Lack::NoAnswer(String::new())));
        for lack in [
            Lack::Off,
            Lack::Invalid,
            Lack::Timeout,
            Lack::NoAnswer("Permission denied (publickey).".into()),
        ] {
            assert!(!starting(&lack), "{lack:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_broken_terminal_after_spawn_is_distinct_from_a_start_failure() {
        let make = || Shared::new(Size { rows: 24, cols: 80 }, Arc::new(|| {}));
        let shared = make();
        shared.typed.lock().unwrap().take();
        let broken = Local(shared).run(Ok(Command::new("/usr/bin/true")), Cancel::default());
        let reason = std::io::Error::from(std::io::ErrorKind::BrokenPipe).to_string();
        let refused = Local(make()).run(Err(reason.clone()), Cancel::default());
        assert_eq!(broken, Exit::Failed(reason.clone()));
        assert_eq!(refused, Exit::NotStarted(reason));
    }

    #[cfg(unix)]
    #[test]
    fn the_end_of_the_app_ends_every_transport() {
        use std::os::unix::process::CommandExt;
        let mut child = Command::new("/bin/sleep")
            .arg("30")
            .process_group(0)
            .spawn()
            .unwrap();
        let list = Mutex::new(vec![child.id()]);
        end(&list);
        assert!(!child.wait().unwrap().success());
        assert!(list.lock().unwrap().is_empty());
    }

    #[test]
    fn the_words_of_ssh_begin_on_a_line_of_their_own() {
        let words = "Connection to 10.0.0.2 closed.\n";
        assert_eq!(apart(words, 0, false), "Connection to 10.0.0.2 closed.\r\n");
        assert_eq!(
            apart(words, 5, false),
            "\r\nConnection to 10.0.0.2 closed.\r\n"
        );
        // The rest of a line it began.
        assert_eq!(apart("closed.\n", 14, true), "closed.\r\n");
    }
}
