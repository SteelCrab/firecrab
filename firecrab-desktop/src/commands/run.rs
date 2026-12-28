//! Read both streams through one pipe so a diagnostic stays next to the line that caused it.

use std::io::{self, Read};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
use rustix::process::{Pid, Signal, kill_process_group};

use super::{Output, output::Buffer};

const TICK: Duration = Duration::from_millis(50);
pub(crate) const STOP_LIMIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, Default)]
pub struct Stop(Arc<AtomicBool>);

impl Stop {
    pub fn ask(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn asked(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct End {
    pub exit: Exit,
    pub elapsed: Duration,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Signal(i32),
    Stopped,
    /// Only a command known never to have run may offer to start in another terminal.
    NotStarted(String),
    Failed(String),
}

impl Exit {
    pub fn success(&self) -> bool {
        matches!(self, Self::Code(0))
    }
}

fn exit(status: ExitStatus) -> Exit {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            return Exit::Signal(signal);
        }
    }
    Exit::Code(status.code().unwrap_or(1))
}

pub(crate) fn run(
    command: Result<Command, String>,
    stop: &Stop,
    send: &mut dyn FnMut(Output),
) -> End {
    let start = Instant::now();
    let exit = command
        .and_then(|command| collect(command, stop, send).map_err(|e| e.to_string()))
        .unwrap_or_else(Exit::Failed);
    End {
        exit,
        elapsed: start.elapsed(),
    }
}

struct ChildGuard {
    child: Child,
    reaped: bool,
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        if !self.reaped {
            kill_tree(&mut self.child);
            let _ = self.child.wait();
        }
    }
}

fn collect(mut command: Command, stop: &Stop, send: &mut dyn FnMut(Output)) -> io::Result<Exit> {
    let (mut input, writer) = io::pipe()?;
    command
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        .env("NO_COLOR", "1");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.env("WSL_UTF8", "1").creation_flags(0x0800_0000);
    }
    if stop.asked() {
        return Ok(Exit::Stopped);
    }
    let mut guard = ChildGuard {
        child: command.spawn()?,
        reaped: false,
    };
    let child = &mut guard.child;
    drop(command);
    let (tx, rx) = sync_channel(8);
    thread::spawn(move || {
        let mut data = [0; 16384];
        loop {
            match input.read(&mut data) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(Ok(data[..n].to_vec())).is_err() {
                        break;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => {
                    let _ = tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let mut buffer = Buffer::default();
    let mut next = Instant::now() + TICK;
    let mut dirty = false;
    let mut closed = false;
    let mut stopping = None;
    let mut error = None;
    let status = loop {
        if stop.asked() && stopping.is_none() {
            interrupt(child);
            stopping = Some(Instant::now());
        }
        if let Some(start) = stopping
            && start.elapsed() >= STOP_LIMIT
        {
            kill_tree(child);
            break child.wait()?;
        }
        if closed {
            thread::sleep(Duration::from_millis(10));
        } else {
            match rx.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(Ok(bytes)) => {
                    buffer.push(&bytes);
                    dirty = true;
                }
                Ok(Err(e)) => error = Some(e),
                Err(RecvTimeoutError::Disconnected) => {
                    dirty |= buffer.finish();
                    closed = true;
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
        }
        if Instant::now() >= next {
            if dirty {
                send(buffer.output());
                dirty = false;
            }
            next = Instant::now() + TICK;
        }
        if !closed {
            continue;
        }
        #[cfg(unix)]
        if stopping.is_some() {
            use rustix::process::{WaitId, WaitIdOptions, waitid};

            // A silent child may still be running. Keep the leader's PID until the last signal.
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            match waitid(WaitId::Pid(Pid::from_child(child)), options) {
                Ok(None) | Err(rustix::io::Errno::INTR) => continue,
                Ok(Some(_)) => kill_tree(child),
                Err(error) => return Err(error.into()),
            }
            break child.wait()?;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
    };
    guard.reaped = true;
    if dirty {
        thread::sleep(next.saturating_duration_since(Instant::now()));
        send(buffer.output());
    }
    if stopping.is_some() {
        return Ok(Exit::Stopped);
    }
    if let Some(e) = error {
        return Err(e);
    }
    Ok(exit(status))
}

#[cfg(unix)]
fn interrupt(child: &mut Child) {
    let _ = kill_process_group(Pid::from_child(child), Signal::INT);
}

#[cfg(unix)]
fn kill_tree(child: &mut Child) {
    let _ = kill_process_group(Pid::from_child(child), Signal::KILL);
}

#[cfg(windows)]
fn interrupt(child: &mut Child) {
    kill_tree(child);
}

#[cfg(windows)]
fn kill_tree(child: &mut Child) {
    use std::os::windows::process::CommandExt;
    let killed = Command::new("taskkill.exe")
        .args(["/F", "/T", "/PID", &child.id().to_string()])
        .creation_flags(0x0800_0000)
        .output();
    if !killed.is_ok_and(|out| out.status.success()) {
        let _ = child.kill();
    }
}

#[cfg(all(test, windows))]
#[test]
fn commands_ask_wsl_for_utf8_output() {
    let mut command = Command::new("cmd.exe");
    command.args(["/D", "/C", "set", "WSL_UTF8"]);
    command.env_remove("WSL_UTF8");
    let mut text = String::new();
    let end = run(Ok(command), &Stop::default(), &mut |out| text = out.text);
    assert!(end.exit.success());
    assert!(text.lines().any(|line| line == "WSL_UTF8=1"));
}
