//! A controlling terminal for the exact Command, including non-UTF-8 paths and arguments.
use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::os::fd::FromRawFd;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_setfd, ioctl_fionbio};
use rustix::process::{
    Pid, Signal, WaitId, WaitIdOptions, kill_process_group, test_kill_process_group, waitid,
};
use rustix::termios::{self, InputModes, OptionalActions, Winsize};

use super::{Cancel, Exit, READ, RUNNING, Shared, Size, State, forget, take};

const GRACE: Duration = Duration::from_secs(3);
const IDLE: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 10_000_000,
};

fn resize(file: &File, size: Size) -> io::Result<()> {
    termios::tcsetwinsize(
        file,
        Winsize {
            ws_row: size.rows,
            ws_col: size.cols,
            ws_xpixel: 0,
            ws_ypixel: 0,
        },
    )?;
    Ok(())
}

fn open(size: Size) -> io::Result<(File, File)> {
    let (mut master, mut slave) = (-1, -1);
    // SAFETY: Both descriptor outputs are writable. The optional name, mode and size are null.
    let result = unsafe {
        libc::openpty(
            &mut master,
            &mut slave,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: openpty succeeded and returned two fresh descriptors. Each File takes one once.
    let (master, slave) = unsafe { (File::from_raw_fd(master), File::from_raw_fd(slave)) };
    for fd in [&master, &slave] {
        fcntl_setfd(fd, FdFlags::CLOEXEC)?;
    }
    ioctl_fionbio(&master, true)?;
    let mut mode = termios::tcgetattr(&slave)?;
    mode.input_modes.insert(InputModes::IUTF8);
    termios::tcsetattr(&slave, OptionalActions::Now, &mode)?;
    resize(&master, size)?;
    Ok((master, slave))
}

fn start(mut command: Command, slave: File) -> io::Result<Child> {
    if command.get_current_dir().is_none()
        && let Some(home) = std::env::var_os("HOME")
    {
        command.current_dir(home);
    }
    command
        .env("TERM", "xterm-256color")
        .env("COLORTERM", "truecolor")
        .stdin(slave.try_clone()?)
        .stdout(slave.try_clone()?)
        .stderr(slave);
    // SAFETY: Only async-signal-safe calls in the child. Its fd 0 is now the slave. No
    // pointers cross exec, and all errors are captured directly from errno.
    unsafe {
        command.pre_exec(|| {
            if libc::setsid() == -1 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) == -1 {
                return Err(io::Error::last_os_error());
            }
            for signal in [libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM] {
                if libc::signal(signal, libc::SIG_DFL) == libc::SIG_ERR {
                    return Err(io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    command.spawn()
}

pub(super) fn run(shared: &Shared, command: Command, stop: &Cancel) -> io::Result<Exit> {
    let (master, slave) = open(shared.lock().screen.size())?;
    let mut child = start(command, slave)?;
    RUNNING
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(child.id());
    shared.set(State::Running);
    let result = drive(shared, master, &mut child, stop);
    forget(child.id());
    if result.is_err() {
        let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
        let _ = child.wait();
    }
    result
}

fn drive(shared: &Shared, mut file: File, child: &mut Child, stop: &Cancel) -> io::Result<Exit> {
    let rx = shared
        .typed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or(ErrorKind::BrokenPipe)?;
    let mut pending = Vec::new();
    let mut offset = 0;
    let mut data = vec![0; READ];
    let mut stopping = None;
    let group = Pid::from_child(child);
    loop {
        if stop.asked() && stopping.is_none() {
            let _ = kill_process_group(group, Signal::HUP);
            stopping = Some(Instant::now());
        }
        if stopping.is_some_and(|start| start.elapsed() >= GRACE) {
            let _ = kill_process_group(group, Signal::KILL);
            child.wait()?;
            return Ok(Exit::Stopped);
        }
        if let Some((size, _)) = shared.size.lock().unwrap_or_else(|e| e.into_inner()).take() {
            resize(&file, size)?;
        }
        if stopping.is_none() {
            send(&mut file, &rx, &mut pending, &mut offset)?;
        }
        let read = read_output(shared, &mut file, &mut data)?;
        if !read {
            let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
            match waitid(WaitId::Pid(group), options) {
                Ok(Some(_)) => {
                    // The last write may have raced the read.
                    if read_output(shared, &mut file, &mut data)? {
                        continue;
                    }
                    // On Linux a zombie leader keeps even an otherwise empty group alive.
                    let status = child.wait()?;
                    if let Some(start) = stopping {
                        finish_stop(group, start);
                        return Ok(Exit::Stopped);
                    }
                    return Ok(match status.signal() {
                        Some(signal) => Exit::Signal(signal),
                        None => Exit::Code(status.code().unwrap_or(1)),
                    });
                }
                Err(rustix::io::Errno::INTR) => continue,
                Err(e) => return Err(e.into()),
                Ok(None) => (),
            }
            let mut events = PollFlags::IN;
            if !pending.is_empty() && stopping.is_none() {
                events |= PollFlags::OUT;
            }
            let mut fds = [PollFd::new(&file, events)];
            match poll(&mut fds, Some(&IDLE)) {
                // A program can close every terminal descriptor before it exits.
                Ok(_) if fds[0].revents().contains(PollFlags::HUP) => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                Ok(_) | Err(rustix::io::Errno::INTR) => (),
                Err(e) => return Err(e.into()),
            }
        }
    }
}

fn finish_stop(group: Pid, start: Instant) {
    // A silent child may outlive the leader. Once the group is gone its ID can be reused.
    while test_kill_process_group(group) != Err(rustix::io::Errno::SRCH) {
        if start.elapsed() >= GRACE {
            let _ = kill_process_group(group, Signal::KILL);
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn read_output(shared: &Shared, file: &mut File, buf: &mut [u8]) -> io::Result<bool> {
    match file.read(buf) {
        Ok(0) => Ok(false),
        Ok(n) => {
            take(shared, &buf[..n], false);
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::Interrupted => Ok(true),
        // Linux returns EIO after the slave closes. macOS returns EOF.
        Err(e) if e.kind() == ErrorKind::WouldBlock || e.raw_os_error() == Some(libc::EIO) => {
            Ok(false)
        }
        Err(e) => Err(e),
    }
}

fn send(
    file: &mut File,
    rx: &Receiver<Vec<u8>>,
    pending: &mut Vec<u8>,
    offset: &mut usize,
) -> io::Result<()> {
    if pending.is_empty() {
        let Ok(bytes) = rx.try_recv() else {
            return Ok(());
        };
        *pending = bytes;
    }
    match file.write(&pending[*offset..]) {
        Ok(n) => *offset += n,
        Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => (),
        Err(e) if e.raw_os_error() == Some(libc::EIO) => pending.clear(),
        Err(e) => return Err(e),
    }
    if *offset >= pending.len() {
        pending.clear();
        *offset = 0;
    }
    Ok(())
}
