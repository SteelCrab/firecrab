use super::Request;
use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{from_mut, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_DATA, ERROR_PIPE_BUSY, ERROR_PIPE_CONNECTED, GENERIC_WRITE,
    HANDLE, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidA, ConvertStringSecurityDescriptorToSecurityDescriptorA, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, SECURITY_ATTRIBUTES, SECURITY_MAX_SID_SIZE, TOKEN_QUERY, TOKEN_USER,
    TokenSessionId, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_READ_ATTRIBUTES, PIPE_ACCESS_INBOUND, SECURITY_ANONYMOUS,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeA, DisconnectNamedPipe, GetNamedPipeServerProcessId,
    PIPE_READMODE_MESSAGE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, WaitNamedPipeA,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow;

fn pipe_name(user: &str, session: u32, name: &str) -> String {
    format!(r"\\.\pipe\firecrab-desktop-{user}-{session}-{name}")
}

pub(super) fn open(name: &str, request: &Request) -> io::Result<Option<File>> {
    // SAFETY: The pseudo-handle refers to this process for its lifetime.
    let (user, session) = identity(unsafe { GetCurrentProcess() })?;
    let path = pipe_name(&user, session, name);
    if let Ok(file) = create(&path, &user) {
        return Ok(Some(file));
    }
    connect(&path, &user, session, request)
}

fn connect(path: &str, user: &str, session: u32, request: &Request) -> io::Result<Option<File>> {
    let client = || {
        OpenOptions::new()
            .access_mode(GENERIC_WRITE | FILE_READ_ATTRIBUTES)
            .security_qos_flags(SECURITY_ANONYMOUS)
            .open(path)
    };
    let result = match client() {
        Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
            let pipe = CString::new(path)?;
            // SAFETY: The name is terminated and remains allocated for the wait.
            unsafe { WaitNamedPipeA(pipe.as_ptr().cast(), 250) };
            client()
        }
        result => result,
    };
    let mut file = match result {
        // The first window closed between creating the pipe and connecting to it.
        Err(error) if error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND as i32) => {
            return create(path, user).map(Some);
        }
        result => result?,
    };
    // Another user could have created a pipe with our name first.
    let mut pid = 0;
    // SAFETY: The file owns the pipe handle and pid is writable.
    if unsafe { GetNamedPipeServerProcessId(file.as_raw_handle(), &mut pid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The kernel checks the process id and the requested rights.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcess returned a new handle, now owned only here.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let (server, server_session) = identity(process.as_raw_handle())?;
    if server != user || server_session != session {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    // SAFETY: The open process handle keeps the verified server PID in use.
    unsafe { AllowSetForegroundWindow(pid) };
    file.write_all(&request.bytes())?;
    Ok(None)
}

fn identity(process: HANDLE) -> io::Result<(String, u32)> {
    #[repr(C)]
    struct User {
        info: TOKEN_USER,
        sid: [u8; SECURITY_MAX_SID_SIZE as usize],
    }
    let mut token = null_mut();
    // SAFETY: The caller keeps process open, and token points to writable storage.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken returned an owned handle.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut user = User {
        info: TOKEN_USER::default(),
        sid: [0; SECURITY_MAX_SID_SIZE as usize],
    };
    let mut length = 0;
    let mut session = 0_u32;
    // SAFETY: The token is open for queries. Both outputs are writable DWORDs.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenSessionId,
            from_mut(&mut session).cast(),
            size_of::<u32>() as u32,
            &mut length,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut text = null_mut();
    // SAFETY: User is aligned for TOKEN_USER and its full size is passed. The SID points
    // into this buffer until the conversion ends. The returned string belongs to LocalFree.
    unsafe {
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            from_mut(&mut user).cast(),
            size_of::<User>() as u32,
            &mut length,
        ) == 0
            || ConvertSidToStringSidA(user.info.User.Sid, &mut text) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let value = CStr::from_ptr(text.cast()).to_string_lossy().into_owned();
        LocalFree(text.cast());
        Ok((value, session))
    }
}

fn create(path: &str, user: &str) -> io::Result<File> {
    let pipe = CString::new(path)?;
    // The protected access list grants rights only to this user.
    let rules = CString::new(format!("O:{user}D:P(A;;GA;;;{user})"))?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        ..Default::default()
    };
    // SAFETY: Both strings are terminated. The descriptor is kept until CreateNamedPipe
    // copies it, then freed once. File takes ownership only on success.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorA(
            rules.as_ptr().cast(),
            SDDL_REVISION_1,
            &mut attributes.lpSecurityDescriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let handle = CreateNamedPipeA(
            pipe.as_ptr().cast(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS | PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE,
            1,
            0,
            512,
            0,
            &attributes,
        );
        let result = if handle == INVALID_HANDLE_VALUE {
            Err(io::Error::last_os_error())
        } else {
            Ok(File::from_raw_handle(handle))
        };
        LocalFree(attributes.lpSecurityDescriptor);
        result
    }
}

fn receive(pipe: &mut File) -> io::Result<Option<Request>> {
    let handle = pipe.as_raw_handle();
    // SAFETY: The file owns a synchronous pipe, so no OVERLAPPED is needed.
    if unsafe { ConnectNamedPipe(handle, null_mut()) } == 0 {
        let error = io::Error::last_os_error();
        match error.raw_os_error().map(|code| code as u32) {
            Some(ERROR_PIPE_CONNECTED | ERROR_NO_DATA) => {}
            _ => return Err(error),
        }
    }
    let mut bytes = [0; 260];
    let sent = pipe
        .read(&mut bytes)
        .ok()
        .and_then(|n| Request::read(&bytes[..n]));
    // SAFETY: No other thread reads or disconnects this live pipe.
    unsafe { DisconnectNamedPipe(handle) };
    Ok(sent)
}

pub(super) fn listen(mut pipe: File, send: impl Fn(Request)) {
    while let Ok(sent) = receive(&mut pipe) {
        if let Some(request) = sent {
            send(request);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_same_user_has_a_separate_pipe_in_each_session() {
        let user = "S-1-5-21-1";
        assert_ne!(pipe_name(user, 1, "app"), pipe_name(user, 2, "app"));
    }

    #[test]
    fn the_second_start_takes_over_if_the_first_one_just_ended() {
        // SAFETY: The pseudo-handle refers to this process for its lifetime.
        let (user, session) = identity(unsafe { GetCurrentProcess() }).unwrap();
        let name = format!("restart-{}", std::process::id());
        let pipe = pipe_name(&user, session, &name);
        let first = open(&name, &Request::Show).unwrap().unwrap();
        drop(first);
        let replacement = connect(&pipe, &user, session, &Request::Show)
            .unwrap()
            .unwrap();
        drop(replacement);
        assert!(open(&name, &Request::Show).unwrap().is_some());
    }

    #[test]
    fn another_start_reaches_the_same_pipe_and_the_pipe_can_be_reused() {
        let name = format!("test-{}", std::process::id());
        let mut first = open(&name, &Request::Show).unwrap().unwrap();
        let server = std::thread::spawn(move || {
            for _ in 0..2 {
                assert_eq!(receive(&mut first).unwrap(), Some(Request::Show));
            }
            assert_eq!(
                receive(&mut first).unwrap(),
                Some(Request::OpenApp("dev".into(), "gimp".into()))
            );
        });
        for _ in 0..2 {
            assert!(open(&name, &Request::Show).unwrap().is_none());
        }
        assert!(
            open(&name, &Request::OpenApp("dev".into(), "gimp".into()))
                .unwrap()
                .is_none()
        );
        server.join().unwrap();
        assert!(open(&name, &Request::Show).unwrap().is_some());
    }
}
