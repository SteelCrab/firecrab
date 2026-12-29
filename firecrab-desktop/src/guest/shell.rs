//! One invocation, on the caller's worker. Scripts and their input never enter argv.

pub(crate) mod upload;

use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub id: String,
    pub name: String,
    pub address: String,
    pub image: String,
    pub on: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Limit {
    pub time: Duration,
    pub bytes: usize,
    /// Keep an approved write running even if SSH goes away.
    pub cancel_on_disconnect: bool,
}

impl Limit {
    pub const READ: Self = Self {
        time: Duration::from_secs(10),
        bytes: 8 * 1024 * 1024,
        cancel_on_disconnect: true,
    };
    pub const PACKAGES: Self = Self {
        time: Duration::from_secs(90),
        ..Self::READ
    };

    pub const fn write(time: Duration, bytes: usize) -> Self {
        Self {
            time,
            bytes,
            cancel_on_disconnect: false,
        }
    }

    pub(super) fn script(self, script: &str) -> Result<String, Lack> {
        remote_script(script, self.cancel_on_disconnect, Some(self.time))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Overlay,
    Bridge,
    Veth,
    Nftables,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lack {
    Off,
    Stopping,
    Starting,
    Elsewhere,
    NoAnswer(String),
    Timeout,
    TooLarge,
    Busy,
    Invalid,
    Asleep,
    Stopped,
    Podbag { found: Option<String> },
    Kernel(Vec<Part>),
    Cgroup,
    Newer(String),
    Windows,
    NoScreen,
}

impl From<io::Error> for Lack {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => Self::Timeout,
            _ => Self::NoAnswer(clean(&error.to_string())),
        }
    }
}

#[derive(Clone, Default)]
pub struct Stop(Arc<AtomicBool>, Option<Duration>);
impl Stop {
    /// Share cancellation, with a separate maximum gap between output lines.
    pub fn with_idle(&self, time: Duration) -> Self {
        Self(Arc::clone(&self.0), Some(time))
    }
    pub fn ask(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn asked(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum End {
    Code(i32),
    Stopped,
    Failed(Lack),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Account,
    Downloading { part: u64, of: Option<u64> },
    Installing,
    Starting,
    Checking,
    Removing,
    Layer { done: u64, of: u64, size: u64 },
}

pub struct Output {
    pub code: i32,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

pub struct Line {
    pub text: String,
    pub stderr: bool,
}

pub trait Shell: Send + Sync {
    /// Runs sh -s -- args as root. Only the transport quotes remote arguments.
    /// Access cancels reads on disconnect. Approved writes finish independently.
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack>;
    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End;
    fn command(&self, _vm: &Place, _args: &[&str], _terminal: bool) -> Result<Command, Lack> {
        Err(Lack::Invalid)
    }
    /// `run` for a caller that asks again until its own deadline: a sandbox without its address
    /// or key yet, or whose SSH server does not listen yet, is one that starts.
    fn run_waiting(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        limit: Limit,
    ) -> Result<Output, Lack> {
        self.run(vm, script, args, limit)
    }
}

/// Plain text. Views must still use text nodes, never HTML.
pub fn clean(s: &str) -> String {
    clean_line(s, 200)
}

pub(super) fn clean_line(s: &str, limit: usize) -> String {
    s.chars().filter(|c| !c.is_control() && !matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        .take(limit).map(|c| match c {'<' => '‹', '>' => '›', _ => c}).collect()
}

pub fn nonce() -> Result<String, Lack> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map(|_| u128::from_ne_bytes(bytes))
        .map(|n| format!("fc{n:032x}"))
        .map_err(|_| Lack::Invalid)
}

pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Run only test scripts. A stand-in directory goes before system programs.
#[derive(Default)]
pub struct Local {
    path: Option<OsString>,
    dir: Option<std::path::PathBuf>,
}

impl Local {
    pub fn new(bin: impl AsRef<Path>) -> Self {
        let mut path = bin.as_ref().as_os_str().to_owned();
        path.push(if cfg!(windows) { ";" } else { ":" });
        path.push(std::env::var_os("PATH").unwrap_or_default());
        Self {
            path: Some(path),
            dir: Some(bin.as_ref().to_owned()),
        }
    }
}

impl Shell for Local {
    fn command(&self, vm: &Place, args: &[&str], _: bool) -> Result<Command, Lack> {
        if !vm.on {
            return Err(Lack::Off);
        }
        let (program, args) = args.split_first().ok_or(Lack::Invalid)?;
        let mut command = Command::new(program);
        command.args(args).env("LC_ALL", "C");
        if let Some(path) = &self.path {
            command.env("PATH", path);
        }
        if let Some(dir) = &self.dir {
            command.current_dir(dir).env("TMPDIR", dir);
        }
        Ok(command)
    }

    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        let mut cmd = self.command(vm, &["sh", "-s", "--"], false)?;
        collect(cmd.args(args), script, limit, true)
    }

    fn follow(
        &self,
        vm: &Place,
        script: &str,
        args: &[&str],
        stop: &Stop,
        line: &mut dyn FnMut(Line),
    ) -> End {
        match self.command(vm, &["sh", "-s", "--"], false) {
            Ok(mut cmd) => stream(cmd.args(args), script, stop, line, true),
            Err(e) => End::Failed(e),
        }
    }
}

/// A command may change state only after the complete script arrived.
/// The SSH channel remains open for reads and followers. Only EOF cancels them.
pub(super) fn remote_script(
    script: &str,
    watch: bool,
    time: Option<Duration>,
) -> Result<String, Lack> {
    let word = nonce()?;
    if !watch {
        // Keep draining both streams after sshd closes them. Otherwise a write can
        // fail halfway through a sequence of changes, even with SIGPIPE ignored.
        return Ok(format!(
            r#"if :; then
trap '' HUP
drain() {{ cat 2>/dev/null || cat >/dev/null; }}
exec 3>&1 4>&2
code=$(
    exec 5>&1
    {{
        {{
            sh -s -- "$@" 2>&1 >&6 <<'{word}'
exec 3>&- 4>&- 5>&- 6>&-
{script}
{word}
            printf '%s' "$?" >&5
        }} | drain >&4
    }} 6>&1 | drain >&3
)
exit "$code"
fi
"#
        ));
    }
    let seconds = time.map_or(0, |t| t.as_secs().saturating_sub(1).max(1));
    Ok(format!(
        r#"if :; then
exec 8<&0
set -- sh -s -- "$@"
if [ {seconds} -ne 0 ] && command -v timeout >/dev/null 2>&1; then
    set -- timeout {seconds} "$@"
fi
if command -v setsid >/dev/null 2>&1; then set -- setsid "$@"; fi
"$@" <<'{word}' &
{script}
{word}
job=$!
(
    while IFS= read -r _ <&8; do :; done
    kill -KILL "-$job" 2>/dev/null || kill -KILL "$job" 2>/dev/null
) >/dev/null 2>&1 &
watch=$!
wait "$job" 2>/dev/null
code=$?
kill "$watch" 2>/dev/null
wait "$watch" 2>/dev/null
exit "$code"
fi
"#
    ))
}

pub(super) fn collect(
    cmd: &mut Command,
    script: &str,
    limit: Limit,
    local: bool,
) -> Result<Output, Lack> {
    let mut result = Output {
        code: 0,
        out: vec![],
        err: vec![],
    };
    let mut left = limit.bytes;
    result.code = run(
        cmd,
        script,
        local,
        Some(limit.time),
        &Stop::default(),
        &mut |err, bytes| {
            left = left.checked_sub(bytes.len()).ok_or(Lack::TooLarge)?;
            let target = if err {
                &mut result.err
            } else {
                &mut result.out
            };
            target.extend_from_slice(bytes);
            Ok(())
        },
    )?;
    Ok(result)
}

pub(super) fn stream(
    cmd: &mut Command,
    script: &str,
    stop: &Stop,
    line: &mut dyn FnMut(Line),
    local: bool,
) -> End {
    let mut buffers = [Vec::new(), Vec::new()];
    let mut emit = |stderr, buf: &[u8]| {
        line(Line {
            stderr,
            text: clean(&String::from_utf8_lossy(buf)),
        })
    };
    let result = run(cmd, script, local, None, stop, &mut |stderr, bytes| {
        let buf = &mut buffers[stderr as usize];
        for byte in bytes {
            if *byte == b'\n' {
                emit(stderr, buf);
                buf.clear();
            } else if buf.len() < 8192 {
                buf.push(*byte);
            }
        }
        Ok(())
    });
    for (i, buf) in buffers.iter().enumerate() {
        if !buf.is_empty() {
            emit(i == 1, buf);
        }
    }
    match result {
        Ok(code) => End::Code(code),
        Err(Lack::Stopped) => End::Stopped,
        Err(e) => End::Failed(e),
    }
}

struct Guard {
    child: Child,
    #[cfg(unix)]
    local: bool,
}
impl Drop for Guard {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_some() {
            return;
        }
        #[cfg(unix)]
        if self.local
            && let Some(pid) = rustix::process::Pid::from_raw(self.child.id() as i32)
        {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[cfg(unix)]
pub(super) fn nonblocking(file: &impl std::os::fd::AsFd) -> io::Result<()> {
    use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};
    fcntl_setfl(file, fcntl_getfl(file)? | OFlags::NONBLOCK)?;
    Ok(())
}

#[cfg(unix)]
pub(super) fn available(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    match reader.read(buf) {
        Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(0),
        read => read,
    }
}

#[cfg(windows)]
pub(super) fn available(
    reader: &mut (impl Read + std::os::windows::io::AsRawHandle),
    buf: &mut [u8],
) -> io::Result<usize> {
    use windows_sys::Win32::System::Pipes::PeekNamedPipe;
    let mut n = 0;
    // SAFETY: reader owns the live pipe. Only n is written. No data buffer is supplied.
    let ok = unsafe {
        PeekNamedPipe(
            reader.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            &mut n,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        let e = io::Error::last_os_error();
        return if e.kind() == io::ErrorKind::BrokenPipe {
            Ok(0)
        } else {
            Err(e)
        };
    }
    let used = buf.len().min(n as usize);
    if used == 0 {
        return Ok(0);
    }
    reader.read(&mut buf[..used])
}

fn run(
    cmd: &mut Command,
    script: &str,
    local: bool,
    time: Option<Duration>,
    stop: &Stop,
    take: &mut impl FnMut(bool, &[u8]) -> Result<(), Lack>,
) -> Result<i32, Lack> {
    if stop.asked() {
        return Err(Lack::Stopped);
    }
    let start = Instant::now();
    #[cfg(unix)]
    if local {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    if local {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut guard = Guard {
        #[cfg(unix)]
        local,
        child: cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?,
    };
    let child = &mut guard.child;
    let mut out = child.stdout.take().ok_or(Lack::Invalid)?;
    let mut err = child.stderr.take().ok_or(Lack::Invalid)?;
    let input = child.stdin.take().ok_or(Lack::Invalid)?;
    #[cfg(unix)]
    {
        nonblocking(&out)?;
        nonblocking(&err)?;
        nonblocking(&input)?;
    }
    let mut upload = upload::Upload::take(script);
    #[cfg(windows)]
    let _channel = {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let data = script.to_owned();
        std::thread::Builder::new().spawn(move || {
            let mut input = input;
            let mut sent = 0;
            for chunk in data.as_bytes().chunks(65536) {
                if input.write_all(chunk).is_err() {
                    return;
                }
                sent += chunk.len();
                if let Some(upload) = &mut upload {
                    upload.wrote(sent);
                }
            }
            if !local {
                let _ = tx.send(input);
            }
        })?;
        rx
    };
    #[cfg(unix)]
    let mut pending = (!local || !script.is_empty()).then_some((input, script.as_bytes()));
    let mut buf = [0; 16384];
    let mut ended = None;
    let mut last = start;
    loop {
        if stop.asked() {
            return Err(Lack::Stopped);
        }
        if time.is_some_and(|t| start.elapsed() >= t) || stop.1.is_some_and(|t| last.elapsed() >= t)
        {
            return Err(Lack::Timeout);
        }
        let mut progress = false;
        #[cfg(unix)]
        if let Some((input, data)) = &mut pending
            && !data.is_empty()
        {
            match input.write(data) {
                Ok(n) => {
                    *data = &data[n..];
                    if let Some(upload) = &mut upload {
                        upload.wrote(script.len() - data.len());
                    }
                    progress = n != 0;
                    if (data.is_empty() && local) || n == 0 {
                        pending = None;
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => (),
                Err(e) if e.kind() == io::ErrorKind::BrokenPipe => pending = None,
                Err(e) => return Err(e.into()),
            }
        }
        let n = available(&mut out, &mut buf)?;
        if n != 0 {
            take(false, &buf[..n])?;
            if buf[..n].contains(&b'\n') {
                last = Instant::now();
            }
            progress = true;
        }
        let n = available(&mut err, &mut buf)?;
        if n != 0 {
            take(true, &buf[..n])?;
            if buf[..n].contains(&b'\n') {
                last = Instant::now();
            }
            progress = true;
        }
        // A persistent SSH master can keep an inherited descriptor open.
        if let Some(code) = ended {
            if !progress {
                return Ok(code);
            }
        } else if let Some(status) = child.try_wait()? {
            ended = Some(status.code().unwrap_or(-1));
        } else if !progress {
            std::thread::sleep(Duration::from_millis(4));
        }
    }
}

/// Output between two exact, unpredictable markers. A missing end is never a success.
pub struct Section<'a> {
    pub name: &'a str,
    pub code: i32,
    pub body: &'a str,
}

pub fn sections<'a>(s: &'a str, word: &str) -> Result<Vec<Section<'a>>, Lack> {
    let mut result = Vec::new();
    let mut open = None;
    let mut start = 0;
    let mut offset = 0;
    for line in s.split_inclusive('\n') {
        let at = offset;
        offset += line.len();
        let Some(mark) = line.strip_prefix(word).and_then(|s| s.strip_prefix(' ')) else {
            continue;
        };
        let mark = mark.trim_end_matches(['\r', '\n']);
        if let Some(name) = mark.strip_prefix("BEGIN ") {
            if open.is_some() || name.is_empty() || result.iter().any(|p: &Section| p.name == name)
            {
                return Err(Lack::Invalid);
            }
            open = Some(name);
            start = offset;
        } else if let Some(end) = mark.strip_prefix("END ") {
            let (name, code) = end.rsplit_once(' ').ok_or(Lack::Invalid)?;
            if open.take() != Some(name) {
                return Err(Lack::Invalid);
            }
            let body = &s[start..at];
            result.push(Section {
                name,
                code: code.parse().map_err(|_| Lack::Invalid)?,
                body: body.strip_suffix('\n').unwrap_or(body),
            });
        }
    }
    if open.is_some() || result.is_empty() {
        return Err(Lack::Invalid);
    }
    Ok(result)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn scripts() -> impl Iterator<Item = &'static str> {
        ["sh", "dash", "bash"]
            .into_iter()
            .filter(|name| Command::new(name).arg("-c").arg(":").status().is_ok())
    }

    #[test]
    fn package_checks_are_cancellable_and_short_writes_survive_disconnect() {
        assert_eq!(Limit::PACKAGES.time, Duration::from_secs(90));
        assert_eq!(Limit::PACKAGES.bytes, Limit::READ.bytes);
        let read = Limit::PACKAGES.script("true").unwrap();
        let write = Limit::write(Duration::from_secs(1), 4096)
            .script("true")
            .unwrap();
        assert!(!read.contains("drain()"));
        assert!(write.contains("drain()"));
    }

    #[test]
    fn a_remote_command_can_finish_before_the_caller_closes_its_input() {
        let dir = tempfile::tempdir().unwrap();
        for sh in scripts() {
            let mut child = Command::new(sh)
                .current_dir(dir.path())
                .args(["-s", "--", "value with spaces"])
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let script = "test \"$1\" = 'value with spaces' || exit 3\n:\n";
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(remote_script(script, true, None).unwrap().as_bytes())
                .unwrap();
            let end = Instant::now() + Duration::from_secs(2);
            while child.try_wait().unwrap().is_none() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            let ended = child.try_wait().unwrap();
            let _ = child.kill();
            child.wait().unwrap();
            assert_eq!(ended.and_then(|s| s.code()), Some(0), "{sh}");
        }
    }

    #[test]
    fn a_quiet_remote_follower_ends_when_the_caller_dies() {
        for sh in scripts() {
            let dir = tempfile::tempdir().unwrap();
            let mut child = Command::new(sh)
                .current_dir(dir.path())
                .arg("-s")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let script = "echo x\nexec sleep 6\n";
            child
                .stdin
                .as_mut()
                .unwrap()
                .write_all(remote_script(script, true, None).unwrap().as_bytes())
                .unwrap();
            child
                .stdout
                .as_mut()
                .unwrap()
                .read_exact(&mut [0; 2])
                .unwrap();
            drop(child.stdin.take());
            let end = Instant::now() + Duration::from_secs(2);
            while child.try_wait().unwrap().is_none() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            let ended = child.try_wait().unwrap();
            let _ = child.kill();
            child.wait().unwrap();
            assert!(ended.is_some_and(|s| !s.success()), "{sh}");
        }
    }

    #[test]
    fn a_remote_read_times_out_and_preserves_the_program_exit_code() {
        for sh in scripts() {
            let dir = tempfile::tempdir().unwrap();
            let mut command = Command::new(sh);
            command.current_dir(dir.path()).arg("-s");
            let script = remote_script("exit 37", true, Some(Limit::READ.time)).unwrap();
            assert_eq!(
                collect(&mut command, &script, Limit::READ, false)
                    .unwrap()
                    .code,
                37
            );
            assert!(script.contains("timeout 9 "));
        }
    }

    #[test]
    fn a_write_finishes_after_the_connection_closes() {
        for sh in scripts() {
            let dir = tempfile::tempdir().unwrap();
            let mut child = Command::new(sh)
                .current_dir(dir.path())
                .arg("-s")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            drop(child.stdout.take());
            drop(child.stderr.take());
            let script = remote_script(
                "set -e\nprintf 'progress\\n'\nprintf 'diagnostic\\n' >&2\ntouch done; exit 18",
                false,
                None,
            )
            .unwrap();
            child
                .stdin
                .take()
                .unwrap()
                .write_all(script.as_bytes())
                .unwrap();
            assert_eq!(child.wait().unwrap().code(), Some(18));
            assert!(dir.path().join("done").exists());
        }
    }

    #[test]
    fn the_caller_receives_both_streams_and_the_status_of_a_write() {
        for sh in scripts() {
            let dir = tempfile::tempdir().unwrap();
            let mut command = Command::new(sh);
            command
                .current_dir(dir.path())
                .args(["-s", "--", "with spaces"]);
            let script =
                remote_script("printf %s \"$1\"; printf err >&2; exit 27", false, None).unwrap();
            let result = collect(&mut command, &script, Limit::READ, false).unwrap();
            assert_eq!(result.code, 27);
            assert_eq!(result.out, b"with spaces");
            assert_eq!(result.err, b"err");
        }
    }

    #[test]
    fn stopping_a_follow_closes_the_guest_channel() {
        for sh in scripts() {
            let dir = tempfile::tempdir().unwrap();
            let stop = Stop::default();
            let mut cmd = Command::new(sh);
            cmd.current_dir(dir.path())
                .args(["-c", "(\"$0\" -s; touch closed); :", sh]);
            let script = remote_script("echo ready; exec sleep 6", true, None).unwrap();
            let end = stream(&mut cmd, &script, &stop, &mut |_| stop.ask(), false);
            assert_eq!(end, End::Stopped);
            let end = Instant::now() + Duration::from_secs(2);
            while !dir.path().join("closed").exists() && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(10));
            }
            assert!(dir.path().join("closed").exists(), "{sh}");
        }
    }

    #[test]
    fn a_stalled_transfer_ends_even_without_a_complete_line() {
        let stop = Stop::default().with_idle(Duration::from_millis(100));
        let result = Local::default().follow(
            &Place {
                on: true,
                ..Place::default()
            },
            "printf x; sleep 2\n",
            &[],
            &stop,
            &mut |_| {},
        );
        assert_eq!(result, End::Failed(Lack::Timeout));
    }

    #[test]
    fn stopping_a_remote_job_does_not_kill_its_shared_relay() {
        let dir = tempfile::tempdir().unwrap();
        let stop = Stop::default();
        let mut cmd = Command::new("sh");
        cmd.current_dir(dir.path())
            .args(["-c", "(sleep 0.1; touch relay) & echo ready; exec sleep 3"]);
        let end = stream(&mut cmd, "", &stop, &mut |_| stop.ask(), false);
        assert_eq!(end, End::Stopped);
        let end = Instant::now() + Duration::from_secs(2);
        while !dir.path().join("relay").exists() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(dir.path().join("relay").exists());
    }
}
