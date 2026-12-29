//! The app and OpenSSH each get a pipe. The helper reads exactly one answer
//! so that the second prompt can use the same pipe.
use super::*;
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    terminal,
};
use std::io::{self, IsTerminal, Read, Write};
use std::process::{Command, Stdio};
use zeroize::Zeroizing;

pub(super) const BAD: Error = Error(
    "passphrase",
    "Use matching passphrases of at most 1023 bytes without line breaks.",
);
const FLAG: &str = "FIRECRAB_KEYGEN_PROMPT";
pub(super) type Secret = Zeroizing<Vec<u8>>;

#[derive(Clone, Copy, Default, clap::ValueEnum, PartialEq, Eq)]
pub(super) enum Kind {
    #[default]
    Ed25519,
    Rsa,
}

#[derive(Default, clap::Args)]
pub(super) struct Generation {
    /// Key type. RSA keys use 4096 bits.
    #[arg(long = "type", value_enum, default_value = "ed25519")]
    pub kind: Kind,
    /// Ask twice for the passphrase without displaying it.
    #[arg(long, conflicts_with = "passphrase_stdin")]
    pub passphrase: bool,
    /// Read one passphrase from standard input.
    #[arg(long)]
    pub passphrase_stdin: bool,
}

pub(super) fn read(mut input: impl Read) -> Result<Secret> {
    let mut value = Zeroizing::new(Vec::with_capacity(1024));
    let mut byte = [0u8; 1];
    loop {
        if input.read(&mut byte)? == 0 {
            if value.is_empty() {
                return Err(BAD);
            }
            break;
        }
        if byte[0] == b'\n' {
            break;
        }
        if byte[0] == 0 || value.len() == 1023 {
            return Err(BAD);
        }
        value.push(byte[0]);
    }
    if value.last() == Some(&b'\r') {
        value.pop();
    }
    if value.contains(&b'\r') {
        return Err(BAD);
    }
    Ok(value)
}

fn prompt(message: &str) -> Result<Secret> {
    if !io::stdin().is_terminal() {
        return Err(BAD);
    }
    eprint!("{message} ");
    terminal::enable_raw_mode()?;
    let result = (|| {
        let mut value = Zeroizing::new(String::with_capacity(1024));
        loop {
            let Event::Key(key) = event::read()? else {
                continue;
            };
            if key.kind == KeyEventKind::Release {
                continue;
            }
            match key.code {
                KeyCode::Enter => return Ok(Zeroizing::new(value.as_bytes().to_vec())),
                KeyCode::Esc => return Err(BAD),
                KeyCode::Backspace => {
                    value.pop();
                }
                KeyCode::Char(_) if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    return Err(BAD);
                }
                KeyCode::Char(c) if !c.is_control() && value.len() + c.len_utf8() < 1024 => {
                    value.push(c)
                }
                KeyCode::Char(_) => return Err(BAD),
                _ => {}
            }
        }
    })();
    terminal::disable_raw_mode()?;
    eprintln!();
    result
}

fn read_stdin() -> Result<Secret> {
    // StdinLock buffers both answers. Duplicate the raw pipe and read a byte at a time.
    #[cfg(unix)]
    let source = {
        use std::os::fd::AsFd;
        std::fs::File::from(io::stdin().as_fd().try_clone_to_owned()?)
    };
    #[cfg(windows)]
    let source = {
        use std::os::windows::io::AsHandle;
        std::fs::File::from(io::stdin().as_handle().try_clone_to_owned()?)
    };
    read(source)
}

impl Generation {
    pub fn answers(&self) -> Result<Secret> {
        let line = if self.passphrase_stdin && !io::stdin().is_terminal() {
            read_stdin()?
        } else if self.passphrase || self.passphrase_stdin {
            let first = prompt("Passphrase:")?;
            if first != prompt("Repeat passphrase:")? {
                return Err(BAD);
            }
            first
        } else {
            return Ok(Secret::default());
        };
        if line.is_empty() {
            return Ok(Secret::default());
        }
        let mut both = Zeroizing::new(Vec::with_capacity((line.len() + 1) * 2));
        for _ in 0..2 {
            both.extend_from_slice(&line);
            both.push(b'\n');
        }
        Ok(both)
    }
}

pub(crate) fn helper() -> Option<i32> {
    std::env::var_os(FLAG)?;
    let result = (|| {
        let line = read_stdin()?;
        if line.is_empty() {
            return Err(BAD);
        }
        let mut out = io::stdout().lock();
        out.write_all(&line)?;
        out.write_all(b"\n")?;
        Ok(())
    })();
    Some(i32::from(result.is_err()))
}

pub(super) fn run(cmd: &mut Command, answers: &[u8]) -> Result<()> {
    let tool = local::TOOL;
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    if answers.is_empty() {
        if cmd
            .args(["-N", ""])
            .stdin(Stdio::null())
            .status()
            .map_err(|_| tool)?
            .success()
        {
            return Ok(());
        }
        return Err(tool);
    }
    let mut child = cmd
        .env(FLAG, "1")
        .env("SSH_ASKPASS", std::env::current_exe()?)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("DISPLAY", "firecrab")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|_| tool)?;
    let sent = child.stdin.take().ok_or(tool)?.write_all(answers);
    if !child.wait()?.success() || sent.is_err() {
        return Err(tool);
    }
    Ok(())
}
