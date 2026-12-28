//! ConPTY. Keep a reader alive until ClosePseudoConsole has flushed even a short command.
use std::ffi::OsStr;
use std::io::{self, Error, ErrorKind, Read};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::thread;

use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Console::{
    COORD, ClosePseudoConsole, CreatePseudoConsole, HPCON, ResizePseudoConsole,
};
use windows_sys::Win32::System::JobObjects::*;
use windows_sys::Win32::System::Threading::*;

use super::{Cancel, Exit, READ, Shared, Size, State, take, write};

fn coord(size: Size) -> COORD {
    COORD {
        X: size.cols as i16,
        Y: size.rows as i16,
    }
}

fn checked(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(Error::last_os_error())
    } else {
        Ok(())
    }
}

fn wide(s: &OsStr) -> io::Result<Vec<u16>> {
    let mut bytes: Vec<u16> = s.encode_wide().collect();
    if bytes.contains(&0) {
        return Err(ErrorKind::InvalidInput.into());
    }
    bytes.push(0);
    Ok(bytes)
}

struct Console(HPCON);

impl Drop for Console {
    fn drop(&mut self) {
        // SAFETY: Only a successful creation constructs Console. It owns this HPCON.
        unsafe { ClosePseudoConsole(self.0) }
    }
}

fn job() -> io::Result<OwnedHandle> {
    // SAFETY: An unnamed job with default security. A non-null handle is ours.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(Error::last_os_error());
    }
    // SAFETY: The new job handle has no other owner.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    // SAFETY: The pointer and byte count describe a live limit structure for this handle.
    checked(unsafe {
        SetInformationJobObject(
            job.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )
    })?;
    Ok(job)
}

struct Attributes(Vec<usize>);

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: The vector keeps the initialized list at the same address until deletion.
        unsafe { DeleteProcThreadAttributeList(self.0.as_mut_ptr().cast()) }
    }
}

fn startup(list: LPPROC_THREAD_ATTRIBUTE_LIST) -> STARTUPINFOEXW {
    let mut info = STARTUPINFOEXW::default();
    info.StartupInfo.cb = size_of_val(&info) as u32;
    // Redirected parent streams would otherwise take precedence over ConPTY.
    info.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    info.StartupInfo.hStdInput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE;
    info.StartupInfo.hStdError = INVALID_HANDLE_VALUE;
    info.lpAttributeList = list;
    info
}

fn start(command: &Command, console: &Console, job: &OwnedHandle) -> io::Result<OwnedHandle> {
    let program = wide(command.get_program())?;
    let mut line = String::new();
    for arg in std::iter::once(command.get_program()).chain(command.get_args()) {
        if !line.is_empty() {
            line.push(' ');
        }
        crate::commands::windows_argument(&mut line, arg.to_str().ok_or(ErrorKind::InvalidInput)?);
    }
    let mut line = wide(OsStr::new(&line))?;
    let dir = command
        .get_current_dir()
        .map(|path| path.as_os_str().to_owned())
        .or_else(|| std::env::var_os("USERPROFILE"));
    let cwd = dir.as_deref().map(wide).transpose()?;
    let job = job.as_raw_handle();
    let mut size = 0;
    // SAFETY: A null list asks for the required allocation in bytes.
    unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut size) };
    let mut buffer = vec![0_usize; size.div_ceil(size_of::<usize>())];
    let list = buffer.as_mut_ptr().cast();
    // SAFETY: This aligned allocation holds at least size bytes and is not moved or resized.
    checked(unsafe { InitializeProcThreadAttributeList(list, 2, 0, &mut size) })?;
    let _attributes = Attributes(buffer);
    // SAFETY: ConPTY takes the handle value. The job list takes a pointer to one HANDLE.
    // Both are live until the initialized attribute list is deleted after process creation.
    unsafe {
        checked(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize,
            console.0 as _,
            size_of::<HPCON>(),
            null_mut(),
            null(),
        ))?;
        checked(UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
            (&raw const job).cast(),
            size_of::<HANDLE>(),
            null_mut(),
            null(),
        ))?;
    }
    let info = startup(list);
    let mut process = PROCESS_INFORMATION::default();
    // SAFETY: All strings are terminated, the command line is mutable, the startup
    // attributes remain live and process is writable. No host handles are inherited.
    checked(unsafe {
        CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT,
            null(),
            cwd.as_ref().map_or(null(), |s| s.as_ptr()),
            &info.StartupInfo,
            &mut process,
        )
    })?;
    // SAFETY: CreateProcessW returned a new thread and process, each owned exactly once.
    unsafe {
        drop(OwnedHandle::from_raw_handle(process.hThread));
        Ok(OwnedHandle::from_raw_handle(process.hProcess))
    }
}

fn wait(
    child: OwnedHandle,
    job: OwnedHandle,
    console: Console,
    shared: &Shared,
    stop: &Cancel,
) -> io::Result<Exit> {
    while !stop.asked() {
        // SAFETY: The process handle belongs to child for the entire wait.
        match unsafe { WaitForSingleObject(child.as_raw_handle(), 10) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                // SAFETY: The process handle is still open and code is writable.
                checked(unsafe { GetExitCodeProcess(child.as_raw_handle(), &mut code) })?;
                // Close any remaining job handles before the console waits for their clients.
                drop(job);
                return Ok(Exit::Code(code as i32));
            }
            WAIT_TIMEOUT => (),
            _ => return Err(Error::last_os_error()),
        }
        if let Some((size, _)) = shared.size.lock().unwrap_or_else(|e| e.into_inner()).take() {
            // SAFETY: The console outlives the call. Only this thread changes its size.
            let result = unsafe { ResizePseudoConsole(console.0, coord(size)) };
            if result < 0 {
                return Err(Error::from_raw_os_error(result));
            }
        }
    }
    // Closing the console sends CTRL_CLOSE_EVENT and may wait for the program itself.
    let closing = thread::spawn(move || drop(console));
    // SAFETY: child owns the process handle until the wait finishes.
    unsafe { WaitForSingleObject(child.as_raw_handle(), 3000) };
    drop(job);
    let _ = closing.join();
    Ok(Exit::Stopped)
}

pub(super) fn run(shared: &Shared, command: Command, stop: &Cancel) -> io::Result<Exit> {
    let rx = shared
        .typed
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
        .ok_or(ErrorKind::BrokenPipe)?;
    let (input, writer) = io::pipe()?;
    let (mut reader, output) = io::pipe()?;
    let size = coord(shared.lock().screen.size());
    let mut handle = 0;
    // SAFETY: Both pipes are open in the required direction and handle is writable.
    let result = unsafe {
        CreatePseudoConsole(
            size,
            input.as_raw_handle(),
            output.as_raw_handle(),
            0,
            &mut handle,
        )
    };
    if result < 0 {
        return Err(Error::from_raw_os_error(result));
    }
    drop((input, output));
    let console = Console(handle);
    let job = job()?;
    let child = start(&command, &console, &job)?;
    shared.set(State::Running);
    thread::scope(|scope| {
        scope.spawn(move || write(writer, &rx));
        scope.spawn(move || {
            let mut buf = vec![0; READ];
            while let Ok(n @ 1..) = reader.read(&mut buf) {
                take(shared, &buf[..n], false);
            }
        });
        let exit = wait(child, job, console, shared, stop);
        shared
            .input
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        exit
    })
}

#[test]
fn a_pseudoconsole_does_not_use_the_parents_redirected_standard_handles() {
    let list = std::ptr::dangling_mut();
    let info = startup(list);
    assert_eq!(info.lpAttributeList, list);
    assert_eq!(info.StartupInfo.cb as usize, size_of_val(&info));
    assert_eq!(info.StartupInfo.dwFlags, STARTF_USESTDHANDLES);
    assert_eq!(info.StartupInfo.hStdInput, INVALID_HANDLE_VALUE);
    assert_eq!(info.StartupInfo.hStdOutput, INVALID_HANDLE_VALUE);
    assert_eq!(info.StartupInfo.hStdError, INVALID_HANDLE_VALUE);
}
