//! The terminal may disappear while the event reader is still waiting for input.

use std::io;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitStatus};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, WaitOptions, getpgrp, kill_process_group, waitid, waitpid,
};
use rustix::termios::{OptionalActions, Termios, tcgetattr, tcgetpgrp, tcsetattr, tcsetpgrp};
use signal_hook::consts::{SIGHUP, SIGINT, SIGQUIT, SIGTERM, SIGTSTP};
use signal_hook::iterator::{Handle, Signals};

use super::POLL;

#[derive(Clone)]
pub(super) struct Modes(Termios);

impl Modes {
    pub fn save() -> io::Result<Self> {
        Ok(Self(tcgetattr(io::stdin())?))
    }

    pub fn restore(&self) -> io::Result<()> {
        Ok(tcsetattr(io::stdin(), OptionalActions::Now, &self.0)?)
    }
}

pub(super) struct Listener {
    signals: Handle,
    thread: Option<JoinHandle<()>>,
    child: Arc<Mutex<Option<Pid>>>,
    handlers: Vec<signal_hook::SigId>,
}

impl Listener {
    pub fn listen(modes: Modes, shutdown: impl Fn() + Send + 'static) -> io::Result<Self> {
        let mut signals = Signals::new([SIGHUP, SIGINT, SIGTERM])?;
        let handle = signals.handle();
        let child = Arc::new(Mutex::new(None));
        let running = child.clone();
        let thread = thread::spawn(move || {
            loop {
                // A hangup can also arrive with SIGHUP blocked. Never read the shell's input.
                let signal = signals.pending().next().and_then(Signal::from_named_raw);
                if let Some(signal) = signal.or_else(hangup) {
                    let _screen = super::lock_screen();
                    let child = running.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(pid) = *child {
                        terminate(pid, signal);
                        let _ = foreground(getpgrp());
                    }
                    let _ = modes.leave_screen();
                    shutdown();
                    crate::guest::apps::end_all();
                    crate::guest::access::end_all_forwards();
                    crate::terminals::end_all();
                    std::process::exit(128 + signal.as_raw());
                }
                if signals.is_closed() {
                    break;
                }
                thread::park_timeout(POLL);
            }
        });
        let mut listener = Self {
            signals: handle,
            thread: Some(thread),
            child,
            handlers: Vec::new(),
        };
        // Caught dispositions reset on exec. Ignored signals would stay ignored in the shell.
        for signal in [SIGQUIT, SIGTSTP] {
            listener
                .handlers
                .push(signal_hook::flag::register(signal, Arc::default())?);
        }
        Ok(listener)
    }

    pub fn run(&self, command: &mut Command) -> io::Result<ExitStatus> {
        // Signal delivery and reaping share the lock so a reused PID is never signalled.
        let pid = {
            let mut current = self.child.lock().unwrap_or_else(|e| e.into_inner());
            let pid = Pid::from_child(&command.process_group(0).spawn()?);
            if let Err(error) = foreground(pid) {
                terminate(pid, Signal::TERM);
                return Err(error);
            }
            *current = Some(pid);
            pid
        };
        loop {
            {
                let mut current = self.child.lock().unwrap_or_else(|e| e.into_inner());
                let result = status(pid);
                if !matches!(result, Ok(None)) {
                    *current = None;
                    foreground(getpgrp())?;
                }
                if let Some(status) = result? {
                    return Ok(status);
                }
            }
            thread::sleep(POLL);
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.signals.close();
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
        for id in self.handlers.drain(..) {
            signal_hook::low_level::unregister(id);
        }
    }
}

fn hangup() -> Option<Signal> {
    let input = io::stdin();
    let mut fds = [PollFd::new(&input, PollFlags::IN)];
    let _ = poll(&mut fds, Some(&Timespec::default()));
    let end = PollFlags::HUP | PollFlags::ERR | PollFlags::NVAL;
    fds[0].revents().intersects(end).then_some(Signal::HUP)
}

fn foreground(group: Pid) -> io::Result<()> {
    let input = io::stdin();
    if matches!(tcgetpgrp(&input), Err(Errno::NOTTY)) {
        return Ok(());
    }
    // Taking the terminal back from a child would otherwise stop the parent with SIGTTOU.
    // SAFETY: The sets live across both calls. sigemptyset initializes the mask and
    // pthread_sigmask writes the old mask before we use it on the same thread.
    unsafe {
        let mut mask = std::mem::zeroed();
        let mut old = std::mem::zeroed();
        libc::sigemptyset(&mut mask);
        libc::sigaddset(&mut mask, libc::SIGTTOU);
        let rc = libc::pthread_sigmask(libc::SIG_BLOCK, &mask, &mut old);
        if rc != 0 {
            return Err(io::Error::from_raw_os_error(rc));
        }
        let result = tcsetpgrp(input, group);
        libc::pthread_sigmask(libc::SIG_SETMASK, &old, std::ptr::null_mut());
        result.map_err(Into::into)
    }
}

fn status(pid: Pid) -> io::Result<Option<ExitStatus>> {
    match waitpid(Some(pid), WaitOptions::NOHANG | WaitOptions::UNTRACED) {
        Ok(None) | Err(Errno::INTR) => Ok(None),
        Ok(Some((_, status))) if status.stopped() => {
            kill_process_group(pid, Signal::CONT)?;
            Ok(None)
        }
        Ok(Some((_, status))) => Ok(Some(ExitStatus::from_raw(status.as_raw()))),
        Err(error) => Err(error.into()),
    }
}

fn terminate(pid: Pid, signal: Signal) {
    let start = Instant::now();
    let _ = kill_process_group(pid, signal);
    let _ = kill_process_group(pid, Signal::CONT);
    // Keep the leader's PID reserved until even a stubborn grandchild has been signalled.
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    while start.elapsed() < Duration::from_millis(1450) {
        if matches!(waitid(WaitId::Pid(pid), options), Ok(Some(_))) {
            // The leader can end before its children had their turn.
            thread::sleep(Duration::from_millis(300));
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = kill_process_group(pid, Signal::KILL);
    while start.elapsed() < Duration::from_millis(1900) && matches!(status(pid), Ok(None)) {
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::process::{Child, Stdio};

    fn with_grandchild(script: &str) -> Child {
        Command::new("/bin/sh")
            .args(["-c", "sh -c \"$1\"; exit $?", "sh", script])
            .process_group(0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap()
    }

    #[test]
    fn continuing_a_stopped_shell_also_continues_its_child() {
        let mut child = with_grandchild("kill -STOP 0; echo continued");
        let pid = Pid::from_child(&child);
        let start = Instant::now();
        while status(pid).unwrap().is_none() {
            if start.elapsed() > Duration::from_secs(5) {
                terminate(pid, Signal::TERM);
                panic!("the foreground group did not continue");
            }
            thread::sleep(POLL);
        }
        assert_eq!(child.wait().unwrap_err().raw_os_error(), Some(libc::ECHILD));
        let output = io::read_to_string(child.stdout.take().unwrap()).unwrap();
        assert_eq!(output.trim(), "continued");
    }

    #[test]
    fn the_shells_child_gets_the_same_ending_signal() {
        for (signal, name) in [(Signal::TERM, "TERM"), (Signal::HUP, "HUP")] {
            // The child has 300 ms to answer. A busy computer can need longer, so try again.
            let answer = (0..5).find_map(|_| {
                let mut child = with_grandchild(
                    "trap 'echo TERM; exit' TERM; trap 'echo HUP; exit' HUP; echo ready; read -r line",
                );
                let pid = Pid::from_child(&child);
                let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
                assert_eq!(lines.next().unwrap().unwrap(), "ready");
                terminate(pid, signal);
                assert_eq!(child.wait().unwrap_err().raw_os_error(), Some(libc::ECHILD));
                lines.next().map(Result::unwrap)
            });
            assert_eq!(answer.as_deref(), Some(name));
        }
    }
}
