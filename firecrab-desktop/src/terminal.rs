//! Opens the user's own terminal on a command.

use std::ffi::OsString;
use std::path::Path;
use std::process::Command;
#[cfg(unix)]
use std::process::Stdio;

#[cfg(windows)]
use windows_sys::Win32::System::Console::{
    CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler, SetConsoleTitleW,
};

use crate::words::Words;

pub(crate) fn helper() -> Result<std::path::PathBuf, String> {
    let app = std::env::current_exe().map_err(|error| error.to_string())?;
    Ok(app.with_file_name(format!("firecrab-ui{}", std::env::consts::EXE_SUFFIX)))
}

/// Runs `program args` in a new terminal window, in `folder` or the home folder.
pub fn open(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return open_mac(program, args, folder, title, hold, words);
    #[cfg(windows)]
    return open_windows(program, args, folder, title, hold, words);
    #[cfg(all(unix, not(target_os = "macos")))]
    return open_linux(program, args, folder, title, hold, words, None).map(drop);
}

fn console_notice(
    words: Words,
    args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
) -> Option<String> {
    let hint = words.console_hint(args)?;
    Some(format!(
        "\x1b[2m{}\x1b[0m\n{hint}",
        words.t("account.console")
    ))
}

#[cfg(unix)]
fn quote(bytes: &[u8], into: &mut Vec<u8>) {
    into.push(b'\'');
    for byte in bytes {
        match byte {
            b'\'' => into.extend_from_slice(b"'\\''"),
            other => into.push(*other),
        }
    }
    into.push(b'\'');
}

#[cfg(unix)]
fn closing(text: &mut Vec<u8>, message: &str) {
    text.extend_from_slice(b"  printf '\\n%s\\n' ");
    if let Some((before, after)) = message.split_once("{code}") {
        quote(before.as_bytes(), text);
        text.extend_from_slice(b"\"$code\"");
        quote(after.as_bytes(), text);
    } else {
        quote(message.as_bytes(), text);
    }
    text.push(b'\n');
}

/// A shell session stays open on failure so the message can be read.
#[cfg(unix)]
pub fn script(program: &Path, args: &[OsString], folder: Option<&Path>) -> Vec<u8> {
    script_with(program, args, folder, "", false, Words::of_system())
}

#[cfg(unix)]
pub fn script_with(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
) -> Vec<u8> {
    shell_script(program, args, folder, title, hold, words, Script::default())
}

#[cfg(unix)]
#[derive(Default)]
struct Script {
    private_dir: bool,
    update: bool,
}

#[cfg(unix)]
fn shell_script(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
    script: Script,
) -> Vec<u8> {
    use std::os::unix::ffi::OsStrExt;
    let mut text = b"#!/bin/sh\nrm -f -- \"$0\"\n".to_vec();
    if script.private_dir && !script.update {
        text.extend_from_slice(b"rmdir -- \"${0%/*}\"\n");
    }
    text.extend_from_slice(b"cd -- ");
    match folder {
        Some(folder) => quote(folder.as_os_str().as_bytes(), &mut text),
        None => text.extend_from_slice(b"\"$HOME\""),
    }
    text.extend_from_slice(b" || exit 1\n");
    if !title.is_empty() {
        let title: String = title.chars().filter(|c| !c.is_control()).collect();
        text.extend_from_slice(b"printf '\\033]0;%s\\007' ");
        quote(title.as_bytes(), &mut text);
        text.push(b'\n');
    }
    text.extend_from_slice(b"trap : INT QUIT\n");
    if let Some(hint) = console_notice(words, args) {
        text.extend_from_slice(b"printf '%s\\n' ");
        quote(hint.as_bytes(), &mut text);
        text.push(b'\n');
    }
    quote(program.as_os_str().as_bytes(), &mut text);
    for arg in args {
        text.push(b' ');
        quote(arg.as_bytes(), &mut text);
    }
    text.extend_from_slice(b"\ncode=$?\n");
    if script.update {
        // A terminal may return before sudo finishes. Leave only an empty success marker.
        text.extend_from_slice(b"if [ \"$code\" -eq 0 ]; then mkdir -- \"${0%/*}/done\" 2>/dev/null; else rmdir -- \"${0%/*}\"; fi\n");
    }
    text.extend_from_slice(b"if [ \"$code\" -ne 0 ]; then\n");
    closing(&mut text, words.t("terminal.close_failed"));
    if hold {
        text.extend_from_slice(b"else\n");
        closing(&mut text, words.t("terminal.close_done"));
    } else {
        text.extend_from_slice(b"else\n  exit 0\n");
    }
    text.extend_from_slice(b"fi\nread -r _\nexit \"$code\"\n");
    text
}

/// `open` on a `.command` file uses the terminal app the user chose for them, and needs
/// no permission to control another app.
#[cfg(target_os = "macos")]
fn open_mac(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!(
        "firecrab-{}-{}.command",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o700)
        .open(&file)
        .and_then(|mut out| out.write_all(&script_with(program, args, folder, title, hold, words)));
    written.map_err(|error| format!("{}: {error}", file.display()))?;
    let opened = Command::new("/usr/bin/open")
        .arg(&file)
        .stdin(Stdio::null())
        .status();
    match opened {
        Ok(status) if status.success() => Ok(()),
        other => {
            let _ = std::fs::remove_file(&file);
            Err(match other {
                Ok(status) => words.fill("terminal.failed", &[("reason", &status.to_string())]),
                Err(error) => words.fill("terminal.failed", &[("reason", &error.to_string())]),
            })
        }
    }
}

/// A new console: Windows shows it in the user's default terminal app.
#[cfg(windows)]
fn open_windows(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let helper = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name("firecrab-ui.exe"));
    let mut command = if let Some(helper) = helper.filter(|p| p.is_file()) {
        let mut command = Command::new(helper);
        command
            .args(["--in-terminal", title, if hold { "hold" } else { "shell" }])
            .arg(words.lang.tag())
            .arg(program);
        command
    } else {
        Command::new(program)
    };
    command.args(args).creation_flags(CREATE_NEW_CONSOLE);
    if let Some(folder) = folder
        .map(Path::to_path_buf)
        .or_else(|| std::env::var_os("USERPROFILE").map(Into::into))
    {
        command.current_dir(folder);
    }
    command
        .spawn()
        .map(drop)
        .map_err(|error| words.fill("terminal.failed", &[("reason", &error.to_string())]))
}

#[cfg(windows)]
pub(crate) struct ConsoleGuard;

#[cfg(windows)]
impl ConsoleGuard {
    pub(crate) fn install() -> std::io::Result<Self> {
        // A child inherits an ignored Ctrl+C, but not a handler.
        // SAFETY: The function has the console handler ABI and uses no borrowed state.
        if unsafe { SetConsoleCtrlHandler(Some(console), 1) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self)
    }
}

#[cfg(windows)]
extern "system" fn console(event: u32) -> i32 {
    i32::from(matches!(event, CTRL_C_EVENT | CTRL_BREAK_EVENT))
}

#[cfg(windows)]
impl Drop for ConsoleGuard {
    fn drop(&mut self) {
        // SAFETY: This removes the same static handler installed above.
        unsafe {
            SetConsoleCtrlHandler(Some(console), 0);
        }
    }
}

#[cfg(windows)]
pub fn in_terminal() -> Option<std::process::ExitCode> {
    use std::os::windows::ffi::OsStrExt;
    use std::process::ExitCode;
    let mut args = std::env::args_os().skip(1);
    if args.next()? != "--in-terminal" {
        return None;
    }
    let title: Vec<u16> = args.next()?.encode_wide().chain([0]).collect();
    let hold = args.next()? == "hold";
    let words = Words {
        lang: crate::lang::Lang::of(&args.next()?.to_string_lossy())?,
    };
    let program = args.next()?;
    let _guard = match ConsoleGuard::install() {
        Ok(guard) => guard,
        Err(error) => {
            eprintln!("{error}");
            return Some(ExitCode::FAILURE);
        }
    };
    // SAFETY: title is a live, NUL-terminated UTF-16 string for the duration of the call.
    unsafe {
        SetConsoleTitleW(title.as_ptr());
    }
    let mut command = Command::new(program);
    command.args(args);
    if let Some(hint) = console_notice(words, command.get_args()) {
        println!("{hint}");
    }
    let code = match command.status() {
        Ok(status) => status.code().unwrap_or(1),
        Err(error) => {
            eprintln!("{error}");
            1
        }
    };
    if hold || code != 0 {
        println!("\n{}", words.terminal_end(code, code == 0));
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    Some(helper_exit(code))
}

#[cfg(any(windows, test))]
fn helper_exit(code: i32) -> std::process::ExitCode {
    std::process::ExitCode::from(u8::try_from(code).unwrap_or(1))
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
pub(crate) struct Receipt {
    dir: std::path::PathBuf,
    before: String,
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
impl Receipt {
    pub(crate) fn applied(&self) -> Option<String> {
        self.dir.join("done").is_dir().then(|| self.before.clone())
    }
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
impl Drop for Receipt {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(self.dir.join("done"));
        let _ = std::fs::remove_dir(&self.dir);
    }
}

/// The terminals tried, with what each wants before a command. The first two follow the
/// user's choice.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn open_linux(
    program: &Path,
    args: &[OsString],
    folder: Option<&Path>,
    title: &str,
    hold: bool,
    words: Words,
    before: Option<String>,
) -> Result<Option<Receipt>, String> {
    let chosen = std::env::var_os("TERMINAL");
    let known: [(&str, &[&str]); 9] = [
        ("xdg-terminal-exec", &[]),
        ("ptyxis", &["--"]),
        ("kgx", &["--"]),
        ("gnome-terminal", &["--"]),
        ("konsole", &["-e"]),
        ("xfce4-terminal", &["-x"]),
        ("alacritty", &["-e"]),
        ("kitty", &[]),
        ("xterm", &["-e"]),
    ];
    let all = chosen
        .iter()
        .map(|name| (name.as_os_str(), ["-e"].as_slice()))
        .chain(known.iter().map(|(name, before)| (name.as_ref(), *before)));
    let terminals = all.map(|(name, before)| {
        let mut cmd = Command::new(name);
        cmd.args(before);
        cmd
    });
    let script = shell_script(
        program,
        args,
        folder,
        title,
        hold,
        words,
        Script {
            private_dir: true,
            update: before.is_some(),
        },
    );
    let (child, dir) = start_linux(terminals, script, words)?;
    // Some terminals stay the parent of their window: do not wait here.
    let path = dir.clone();
    let update = before.is_some();
    std::thread::spawn(move || wait_linux(child, &path, update));
    Ok(before.map(|before| Receipt { dir, before }))
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn wait_linux(mut child: std::process::Child, dir: &Path, update: bool) {
    // A successful launcher can hand the script off before another process reads it.
    if child.wait().is_ok_and(|status| !status.success()) {
        let _ = std::fs::remove_file(dir.join("command"));
        if !update {
            let _ = std::fs::remove_dir(dir);
        }
    }
}

#[cfg(all(unix, any(test, not(target_os = "macos"))))]
fn start_linux(
    terminals: impl IntoIterator<Item = Command>,
    text: Vec<u8>,
    words: Words,
) -> Result<(std::process::Child, std::path::PathBuf), String> {
    use std::fs::{DirBuilder, OpenOptions};
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

    let failed = |reason: String| words.fill("terminal.failed", &[("reason", &reason)]);
    let unique = getrandom::u64().map_err(|e| failed(e.to_string()))?;
    let dir = std::env::temp_dir().join(format!("firecrab-terminal-{unique:016x}"));
    DirBuilder::new()
        .mode(0o700)
        .create(&dir)
        .map_err(|e| failed(e.to_string()))?;
    let file = dir.join("command");
    let launch = || {
        OpenOptions::new()
            .mode(0o600)
            .write(true)
            .create_new(true)
            .open(&file)
            .and_then(|mut f| f.write_all(&text))
            .map_err(|e| failed(e.to_string()))?;
        for mut command in terminals {
            let started = command
                .arg("/bin/sh")
                .arg(&file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            match started {
                Ok(child) => return Ok((child, dir.clone())),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(failed(error.to_string())),
            }
        }
        Err(words.t("terminal.none").into())
    };
    let result = launch();
    if result.is_err() {
        let _ = std::fs::remove_file(&file);
        let _ = std::fs::remove_dir(&dir);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::ExitCode;

    #[cfg(windows)]
    #[test]
    fn only_the_command_should_stop_on_ctrl_c_or_ctrl_break() {
        use windows_sys::Win32::System::Console::CTRL_CLOSE_EVENT;

        assert_eq!(console(CTRL_C_EVENT), 1);
        assert_eq!(console(CTRL_BREAK_EVENT), 1);
        assert_eq!(console(CTRL_CLOSE_EVENT), 0);
    }

    #[test]
    fn a_large_error_code_is_still_a_failure_in_the_terminal() {
        assert_eq!(helper_exit(0), ExitCode::SUCCESS);
        assert_eq!(helper_exit(255), ExitCode::from(255));
        for code in [256, 65536, -256] {
            assert_ne!(helper_exit(code), ExitCode::SUCCESS);
        }
    }
}

#[cfg(unix)]
#[test]
fn a_session_message_is_an_argument_even_with_quotes_and_percent_signs() {
    let mut text = Vec::new();
    closing(&mut text, "it's 100% done ({code})");
    let output = Command::new("/bin/sh")
        .arg("-c")
        .arg(format!("code=42\n{}", String::from_utf8(text).unwrap()))
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"\nit's 100% done (42)\n");
    let bytes = script_with(Path::new("/bin/true"), &[], None, "", true, Words::EN);
    let script = String::from_utf8(bytes).unwrap();
    assert!(script.contains(r"printf '\n%s\n' 'Done. Press Enter to close.'"));
}

#[cfg(unix)]
#[test]
fn the_linux_terminal_gets_only_a_private_script_path_and_opening_it_removes_it() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("path");
    let mut probe = Command::new("/bin/sh");
    probe
        .arg("-c")
        .arg(r#"test "$#" = 2 && test "$1" = /bin/sh && printf %s "$2" > "$0""#)
        .arg(&path);
    let script = shell_script(
        Path::new("/bin/sh"),
        &["-c".into(), "exit 0".into()],
        None,
        "",
        false,
        Words::EN,
        Script {
            private_dir: true,
            update: false,
        },
    );
    let (mut child, _) = start_linux([probe], script, Words::EN).unwrap();
    assert!(child.wait().unwrap().success());
    let file = std::path::PathBuf::from(std::fs::read_to_string(path).unwrap());
    let dir = file.parent().unwrap();
    assert_eq!(dir.metadata().unwrap().permissions().mode() & 0o777, 0o700);
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(
        Command::new("/bin/sh")
            .arg(&file)
            .status()
            .unwrap()
            .success()
    );
    assert!(!file.exists());
    assert!(!dir.exists());
}

#[cfg(unix)]
#[test]
fn a_failed_terminal_leaves_no_script_and_a_successful_handoff_keeps_it() {
    for (program, update, kept) in [
        ("/usr/bin/false", false, false),
        ("/usr/bin/false", true, false),
        ("/usr/bin/true", false, true),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("terminal");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("command");
        std::fs::write(&file, b"").unwrap();
        let child = Command::new(program).spawn().unwrap();
        wait_linux(child, &dir, update);
        assert_eq!(file.exists(), kept);
        assert_eq!(dir.exists(), kept || update);
    }
}

#[cfg(unix)]
#[test]
fn only_a_successful_update_in_a_separate_terminal_leaves_a_receipt() {
    for success in [false, true] {
        let exit = if success { "exit 0" } else { "exit 1" };
        let script = shell_script(
            Path::new("/bin/sh"),
            &["-c".into(), exit.into()],
            None,
            "",
            true,
            Words::EN,
            Script {
                private_dir: true,
                update: true,
            },
        );
        let (mut child, dir) =
            start_linux([Command::new("/usr/bin/env")], script, Words::EN).unwrap();
        assert_eq!(child.wait().unwrap().success(), success);
        let receipt = Receipt {
            dir: dir.clone(),
            before: "0.4.3".into(),
        };
        assert_eq!(receipt.applied().as_deref(), success.then_some("0.4.3"));
        assert!(!dir.join("command").exists());
        drop(receipt);
        assert!(!dir.exists());
    }
}
