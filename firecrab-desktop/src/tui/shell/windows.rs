use std::io;
use std::os::windows::io::AsRawHandle;
use std::process::{Command, ExitStatus};

use windows_sys::Win32::System::Console::{
    ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode, SetConsoleMode,
};

use crate::terminal::ConsoleGuard;

#[derive(Clone)]
pub(super) struct Modes {
    input: u32,
    output: u32,
}

impl Modes {
    pub fn save() -> io::Result<Self> {
        let mut modes = Self {
            input: 0,
            output: 0,
        };
        // SAFETY: Both handles belong to the process and the outputs live through the calls.
        let saved = unsafe {
            GetConsoleMode(io::stdin().as_raw_handle(), &mut modes.input) != 0
                && GetConsoleMode(io::stdout().as_raw_handle(), &mut modes.output) != 0
        };
        if !saved {
            return Err(io::Error::last_os_error());
        }
        Ok(modes)
    }

    pub fn enable_vt(&self) {
        // Crossterm remembers its first probe even after a shell restores the original mode.
        // SAFETY: The process owns stdout. Legacy consoles can reject the extra flag.
        unsafe {
            SetConsoleMode(
                io::stdout().as_raw_handle(),
                self.output | ENABLE_VIRTUAL_TERMINAL_PROCESSING,
            );
        }
    }

    pub fn restore(&self) -> io::Result<()> {
        // SAFETY: Each mode came from the same process-owned console handle.
        let (input, output) = unsafe {
            (
                SetConsoleMode(io::stdin().as_raw_handle(), self.input),
                SetConsoleMode(io::stdout().as_raw_handle(), self.output),
            )
        };
        if input == 0 || output == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

pub(super) struct Listener {
    _console: ConsoleGuard,
}

impl Listener {
    pub fn listen(_: Modes) -> io::Result<Self> {
        Ok(Self {
            _console: ConsoleGuard::install()?,
        })
    }

    pub fn run(&self, command: &mut Command) -> io::Result<ExitStatus> {
        command.status()
    }
}
