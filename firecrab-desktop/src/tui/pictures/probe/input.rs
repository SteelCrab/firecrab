use std::io;
use std::time::Instant;

// One byte at a time so that keys after DA1 stay in the terminal input queue.
#[cfg(unix)]
pub(super) fn read_byte(deadline: Instant) -> io::Result<Option<u8>> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use rustix::io::{Errno, read};

    let input = io::stdin();
    let mut fds = [PollFd::new(&input, PollFlags::IN)];
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let wait = Timespec {
            tv_sec: left.as_secs() as _,
            tv_nsec: left.subsec_nanos().into(),
        };
        match poll(&mut fds, Some(&wait)) {
            Err(Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
            Ok(0) => break,
            Ok(_) => {}
        }
        let mut byte = [0];
        match read(&input, &mut byte) {
            Err(Errno::INTR | Errno::AGAIN) => continue,
            Err(error) => return Err(error.into()),
            Ok(n) => return Ok((n > 0).then_some(byte[0])),
        }
    }
    Ok(None)
}

#[cfg(windows)]
pub(super) fn read_byte(deadline: Instant) -> io::Result<Option<u8>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows_sys::Win32::System::Console::{INPUT_RECORD, KEY_EVENT, ReadConsoleInputW};
    use windows_sys::Win32::System::Threading::WaitForSingleObject;

    let input = io::stdin();
    let handle = input.as_raw_handle();
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        // SAFETY: The console handle stays open throughout the wait.
        match unsafe { WaitForSingleObject(handle, left.as_millis() as u32) } {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => break,
            _ => return Err(io::Error::last_os_error()),
        }
        let mut record = INPUT_RECORD::default();
        let mut count = 0;
        // SAFETY: There is room for one record and the count. This is the sole reader.
        if unsafe { ReadConsoleInputW(handle, &mut record, 1, &mut count) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if count == 1 && u32::from(record.EventType) == KEY_EVENT {
            // SAFETY: KEY_EVENT selects KeyEvent, and the W call wrote UnicodeChar.
            let (down, ch) = unsafe {
                (
                    record.Event.KeyEvent.bKeyDown,
                    record.Event.KeyEvent.uChar.UnicodeChar,
                )
            };
            if down != 0 && (1..=127).contains(&ch) {
                return Ok(Some(ch as u8));
            }
        }
    }
    Ok(None)
}
