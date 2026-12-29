//! Runs a login shell, or one command, in the sandbox and gives back its exit
//! code. With a terminal, `ssh -t` carries Ctrl-C to the sandbox. Without one,
//! the local `ssh` ignores it and `guest/signal.sh` passes it on.

use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering::SeqCst};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use uuid::Uuid;

use super::Failure;
use super::text::clean;
use crate::micromanager::guest_ssh::{Link, Target, quote};

const SESSION: &str = include_str!("guest/session.sh");
const SIGNAL: &str = include_str!("guest/signal.sh");

/// How often the end of an ssh and a new signal are looked for.
const POLL: Duration = Duration::from_millis(20);
/// The pause before a signal is sent again to a job that was not there.
const RESEND: Duration = Duration::from_millis(200);
/// The time limit of one ssh that carries a signal.
const SIGNAL_LIMIT: Duration = Duration::from_secs(10);
/// How long a signal waits for the one before it to arrive.
const PATIENCE: Duration = Duration::from_secs(2);

const HUP: i32 = 1;
const INT: i32 = 2;
const TERM: i32 = 15;
const SIG_IGN: usize = 1;

const NOT_PASSED: &str =
    "Could not pass the signal to the sandbox. The command may still run there.";
const DISCONNECTED: &str =
    "Disconnected. The command may still run in the sandbox. Open `firecrab shell` to check.";

unsafe extern "C" {
    fn signal(number: i32, handler: usize) -> usize;
}

/// The last signal that arrived and is not handled yet, or 0.
static RECEIVED: AtomicI32 = AtomicI32::new(0);

extern "C" fn record(number: i32) {
    RECEIVED.store(number, SeqCst);
}

/// Runs `command` as `user`, or a login shell when it is empty, and returns the
/// exit code. Call it once, as the last thing: without a terminal it takes over
/// INT, TERM and HUP of this process.
pub(super) fn run(
    target: &Target,
    user: &str,
    sandbox: &str,
    command: &[String],
) -> Result<i32, Failure> {
    let terminal = tty(io::stdin().is_terminal(), io::stdout().is_terminal());
    // Not `eprintln!`, which panics when a closed terminal refuses the line.
    let say = |line: &str| {
        let _ = writeln!(io::stderr(), "{line}");
    };
    run_as(target, user, sandbox, command, terminal, say)
}

/// [`run`] with or without a terminal. `say` gets the lines for the user.
fn run_as(
    target: &Target,
    user: &str,
    sandbox: &str,
    command: &[String],
    terminal: bool,
    say: impl Fn(&str),
) -> Result<i32, Failure> {
    let (ssh, job) = shell(target, user, sandbox, command, terminal);
    let code = attend(ssh, job, target, user, &say)?;
    if code == 255 {
        say(&ended_with_255(sandbox, command));
    }
    Ok(code)
}

/// ssh's own code, so a command that returns it looks the same. ssh says nothing
/// about a sandbox that stopped answering.
fn ended_with_255(sandbox: &str, command: &[String]) -> String {
    let by = if command.is_empty() {
        "the last command in the shell"
    } else {
        "the command itself"
    };
    clean(&format!(
        "Exit code 255: the connection to `{sandbox}` was lost, or {by} returned it."
    ))
}

/// Starts the ssh of the session and returns its exit code.
fn attend(
    mut ssh: Command,
    job: Option<String>,
    target: &Target,
    user: &str,
    say: impl Fn(&str),
) -> Result<i32, Failure> {
    let Some(job) = job else {
        // ssh puts the terminal in raw mode: Ctrl-C is a byte for the sandbox.
        return start(&mut ssh)?.wait().map(exit_code).map_err(lost);
    };
    // A child inherits "ignored", and ssh keeps ignoring a signal that was
    // ignored when it started: Ctrl-C does not end it. So ignore first, and
    // record only after the start. A signal between the two is lost.
    let ours = ignore_signals();
    let ssh = start(&mut ssh)?;
    record_signals(&ours);
    follow(
        ssh,
        &RECEIVED,
        |name| signal_job(target, user, &job, name),
        say,
    )
}

/// Ignores INT, TERM and HUP. Returns those that were not ignored before: the
/// others stay ignored, as `nohup` wants.
fn ignore_signals() -> Vec<i32> {
    [INT, TERM, HUP]
        .into_iter()
        // SAFETY: SIG_IGN runs no code, and the numbers are valid.
        .filter(|&number| unsafe { signal(number, SIG_IGN) } != SIG_IGN)
        .collect()
}

fn record_signals(numbers: &[i32]) {
    for &number in numbers {
        // SAFETY: `record` only stores to an atomic, which a handler may do.
        unsafe { signal(number, record as *const () as usize) };
    }
}

/// A terminal is used only when input and output are both terminals.
fn tty(input: bool, output: bool) -> bool {
    input && output
}

/// The ssh of the session, and the job name that `signal.sh` needs when there
/// is no terminal.
fn shell(
    target: &Target,
    user: &str,
    sandbox: &str,
    command: &[String],
    terminal: bool,
) -> (Command, Option<String>) {
    let job = (!terminal).then(|| Uuid::new_v4().simple().to_string());
    let mut ssh = target.ssh(Link::Session);
    ssh.arg(if terminal { "-t" } else { "-T" })
        .args(["-o", "SendEnv=COLORTERM", "-o", "ClearAllForwardings=yes"])
        .arg(target.login(user))
        .arg(remote_line(sandbox, job.as_deref(), command));
    (ssh, job)
}

fn login_script() -> String {
    let hint = std::env::var("FIRECRAB_SHELL_HINT").ok();
    localized_session(hint.as_deref())
}

fn localized_session(hint: Option<&str>) -> String {
    const ENGLISH: &str = "Your earlier files are in /root. sudo ls /root";
    const KOREAN: &str = "이전 파일은 /root에 있습니다. sudo ls /root";
    let hint = hint.filter(|s| {
        s.len() <= 512 && !s.chars().any(char::is_control) && s.ends_with("sudo ls /root")
    });
    let korean = ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .filter_map(|key| std::env::var(key).ok())
        .find(|s| !s.is_empty())
        .is_some_and(|s| s == "ko" || s.starts_with("ko_") || s.starts_with("ko-"));
    let message = hint.unwrap_or(if korean { KOREAN } else { ENGLISH });
    SESSION.replace(&quote(ENGLISH), &quote(message))
}

fn remote_line(sandbox: &str, job: Option<&str>, command: &[String]) -> String {
    let job = job.map_or_else(String::new, |job| format!(" FIRECRAB_JOB={job}"));
    // A command needs the PATH of a login shell. Without one, the script
    // starts the login shell itself.
    let interpreter = if command.is_empty() {
        "/bin/sh -c"
    } else {
        "/bin/bash -lc"
    };
    let mut line = format!(
        "exec env FIRECRAB_SANDBOX={}{job} {interpreter} {} firecrab-shell",
        quote(sandbox),
        quote(login_script().trim_end())
    );
    for word in command {
        line.push(' ');
        line.push_str(&quote(word));
    }
    line
}

/// The ssh that sends the signal `name` to `job`.
fn signal_job(target: &Target, user: &str, job: &str, name: &str) -> Command {
    let mut ssh = target.ssh(Link::Job);
    ssh.args(["-o", "ClearAllForwardings=yes"])
        .arg(target.login(user))
        .arg(format!(
            "exec /bin/sh -c {} firecrab-signal {job} {name}",
            quote(SIGNAL.trim_end())
        ))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // Out of the terminal's reach: a second Ctrl-C must not end it.
        .process_group(0);
    ssh
}

fn start(ssh: &mut Command) -> Result<Child, Failure> {
    ssh.spawn().map_err(|error| {
        Failure(format!(
            "Could not run ssh on this Mac: {error}. Fix this and try again."
        ))
    })
}

fn lost(error: io::Error) -> Failure {
    Failure(format!(
        "Could not wait for ssh on this Mac: {error}. Try again."
    ))
}

/// A process that a signal ended has 128 + the number, as in a shell.
fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .or_else(|| status.signal().map(|number| 128 + number))
        .unwrap_or(255)
}

/// Waits for `ssh`, which has no terminal that carries signals. The first two
/// numbers in `received` are passed to the job with `sender`, one after the
/// other, and `ssh` then ends with the job's own output and exit code. A third
/// one, or one that finds the delivery before it hanging, ends the connection.
/// `say` gets the lines for the user.
fn follow(
    mut ssh: Child,
    received: &AtomicI32,
    sender: impl Fn(&str) -> Command,
    say: impl Fn(&str),
) -> Result<i32, Failure> {
    let over = Arc::new(Over::default());
    let mut delivery: Option<(JoinHandle<Delivery>, Instant)> = None;
    let mut waiting = Waiting::default();
    let mut ended = None;
    loop {
        if ended.is_none() {
            match ssh.try_wait() {
                Ok(status) => ended = status.map(exit_code),
                Err(error) => {
                    let _ = ssh.kill();
                    let _ = ssh.wait();
                    return Err(lost(error));
                }
            }
            if let Some(code) = ended {
                over.session.store(true, SeqCst);
                // 255: the connection is lost, and the job may still run.
                if code != 255 {
                    over.job.store(true, SeqCst);
                    if let Some((thread, _)) = delivery {
                        let _ = thread.join();
                    }
                    return Ok(code);
                }
            }
        }
        let number = received.swap(0, SeqCst);
        if number != 0 {
            waiting.add(number);
        }
        if let Some((thread, _)) = delivery.take_if(|(thread, _)| thread.is_finished())
            && matches!(thread.join(), Ok(Delivery::Failed) | Err(_))
        {
            say(NOT_PASSED);
        }
        match waiting.next(delivery.as_ref().map(|(_, began)| began.elapsed())) {
            Next::Disconnect(number) => {
                say(DISCONNECTED);
                let _ = ssh.kill();
                let _ = ssh.wait();
                return Ok(ended.unwrap_or(128 + number));
            }
            Next::Deliver(number) => {
                let (signal, over) = (sender(signal_name(number)), Arc::clone(&over));
                let thread = thread::spawn(move || deliver(signal, &over));
                delivery = Some((thread, Instant::now()));
            }
            Next::Nothing => {
                if let Some(code) = ended
                    && delivery.is_none()
                {
                    return Ok(code);
                }
            }
        }
        thread::sleep(POLL);
    }
}

/// The signals that arrived and were not passed on yet.
#[derive(Default)]
struct Waiting {
    arrived: usize,
    /// Of the first two, those that the job still has to get.
    unsent: VecDeque<i32>,
    /// The last one after them. It ends the connection.
    insists: Option<i32>,
}

/// What to do now with the signals that wait.
#[derive(Debug, PartialEq)]
enum Next {
    Nothing,
    Deliver(i32),
    Disconnect(i32),
}

impl Waiting {
    fn add(&mut self, number: i32) {
        self.arrived += 1;
        if self.arrived <= 2 {
            self.unsent.push_back(number);
        } else {
            self.insists = Some(number);
        }
    }

    /// `delivery` is the time that the signal on its way has taken so far.
    fn next(&mut self, delivery: Option<Duration>) -> Next {
        let Some(last) = self.insists.or(self.unsent.back().copied()) else {
            return Next::Nothing;
        };
        match delivery {
            Some(age) if age >= PATIENCE => Next::Disconnect(last),
            Some(_) => Next::Nothing,
            None => self
                .unsent
                .pop_front()
                .map_or(Next::Disconnect(last), Next::Deliver),
        }
    }
}

fn signal_name(number: i32) -> &'static str {
    match number {
        HUP => "HUP",
        TERM => "TERM",
        _ => "INT",
    }
}

/// What is over, for a delivery that runs beside the session.
#[derive(Default)]
struct Over {
    /// The ssh of the session: a job that is not there will not appear any more.
    session: AtomicBool,
    /// The job: there is nothing left to signal.
    job: AtomicBool,
}

/// What became of one signal.
enum Delivery {
    Arrived,
    /// There is no job to signal: nothing to tell.
    NoJob,
    /// ssh did not start, failed, or did not end in time.
    Failed,
}

/// Runs `signal` until the job has it. Exit code 3 of `signal.sh` says that
/// there is no job: it may not have started yet, so this is tried again while
/// the session's ssh runs.
fn deliver(mut signal: Command, over: &Over) -> Delivery {
    loop {
        match answer(&mut signal, &over.job) {
            Some(0) => return Delivery::Arrived,
            Some(3) => {}
            _ if over.job.load(SeqCst) => return Delivery::NoJob,
            _ => return Delivery::Failed,
        }
        thread::sleep(RESEND);
        if over.session.load(SeqCst) {
            return Delivery::NoJob;
        }
    }
}

/// The exit code of one run of `signal`. None when it cannot start, does not
/// end in time, or `over` says that nobody needs it any more.
fn answer(signal: &mut Command, over: &AtomicBool) -> Option<i32> {
    let mut child = signal.spawn().ok()?;
    let began = Instant::now();
    while began.elapsed() < SIGNAL_LIMIT && !over.load(SeqCst) {
        match child.try_wait() {
            Ok(Some(status)) => return status.code(),
            Ok(None) => thread::sleep(POLL),
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    None
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::fs::{self, File};
    use std::io::Write;
    use std::path::{Path, PathBuf};

    use uuid::Uuid;

    use super::*;
    use crate::test_program::write_program;

    /// Starts a program the way sshd starts a session: as the leader of a new
    /// one, with default signals.
    const AS_SSHD: &str =
        r#"$SIG{$_} = "DEFAULT" for qw(HUP INT QUIT TERM); POSIX::setsid(); exec @ARGV"#;

    /// A sandbox that is this computer: its ssh runs the remote command line in
    /// a new session with default signals, as sshd does, with `home` as HOME.
    struct Sandbox {
        root: tempfile::TempDir,
        target: Target,
    }

    /// What one command did.
    struct Ran {
        code: i32,
        stdout: String,
        stderr: String,
        /// The lines for the user.
        said: Vec<String>,
    }

    impl Sandbox {
        fn new() -> Self {
            Self::with("")
        }

        /// `first` runs before the remote command line, which is in `$last`.
        fn with(first: &str) -> Self {
            let root = tempfile::tempdir().unwrap();
            let program = root.path().join("ssh");
            let home = quote(&root.path().to_string_lossy());
            write_program(
                &program,
                format!(
                    "#!/bin/sh\nfor last; do :; done\nHOME={home} SHELL=/bin/sh\nexport HOME SHELL\ncd \"$HOME\" || exit 99\n{first}\nexec perl -MPOSIX -e '{AS_SSHD}' sh -c \"$last\"\n"
                ),
            );
            let address = "192.0.2.10".parse().unwrap();
            let target =
                Target::fixture(root.path().to_path_buf(), Uuid::new_v4(), address, program);
            Self { root, target }
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.path().join(name)
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.path(name)).unwrap_or_default()
        }

        /// Runs `command` without a terminal, as `run` does, but the signal
        /// numbers come from `signals`. Output goes to files: a program that
        /// outlives its connection would keep a pipe open.
        fn run_with(
            &self,
            command: &[&str],
            input: &str,
            signals: &AtomicI32,
            sender: impl Fn(&Target, &str, &str) -> Command,
        ) -> Ran {
            let command: Vec<_> = command.iter().map(|word| (*word).to_owned()).collect();
            let (mut ssh, job) = shell(&self.target, "pista", "ubuntu", &command, false);
            let job = job.unwrap();
            File::create(self.path("stdin"))
                .unwrap()
                .write_all(input.as_bytes())
                .unwrap();
            ssh.stdin(File::open(self.path("stdin")).unwrap())
                .stdout(File::create(self.path("stdout")).unwrap())
                .stderr(File::create(self.path("stderr")).unwrap());
            let child = start(&mut ssh).unwrap();
            let said = RefCell::new(Vec::new());
            let code = follow(
                child,
                signals,
                |name| sender(&self.target, &job, name),
                |line| said.borrow_mut().push(line.to_owned()),
            )
            .unwrap();
            Ran {
                code,
                stdout: self.read("stdout"),
                stderr: self.read("stderr"),
                said: said.into_inner(),
            }
        }

        fn run(&self, command: &[&str], input: &str) -> Ran {
            self.run_with(command, input, &AtomicI32::new(0), send)
        }

        /// Runs `command` while `during` sends signals and says when it sent
        /// the first. Also returns the time from that signal to the end.
        fn interrupt(
            &self,
            command: &[&str],
            sender: impl Fn(&Target, &str, &str) -> Command,
            during: impl FnOnce(&AtomicI32) -> Instant + Send,
        ) -> (Ran, Duration) {
            let signals = AtomicI32::new(0);
            thread::scope(|scope| {
                let first = scope.spawn(|| during(&signals));
                let ran = self.run_with(command, "", &signals, sender);
                let end = Instant::now();
                (ran, end.duration_since(first.join().unwrap()))
            })
        }

        fn job_files(&self) -> Vec<String> {
            fs::read_dir(self.root.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with(".firecrab-job-"))
                .collect()
        }
    }

    fn send(target: &Target, job: &str, name: &str) -> Command {
        signal_job(target, "pista", job, name)
    }

    fn wait_until(what: &str, condition: impl Fn() -> bool) {
        let began = Instant::now();
        while !condition() {
            assert!(began.elapsed() < Duration::from_secs(30), "no {what}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn alive(pid: &str) -> bool {
        Command::new("/bin/sh")
            .args(["-c", "kill -0 \"$1\" 2>/dev/null", "sh", pid.trim()])
            .status()
            .unwrap()
            .success()
    }

    /// A program that says it has started, with its process id, then sleeps.
    const SLEEPER: [&str; 3] = [
        "sh",
        "-c",
        "echo $$ > started.tmp && mv started.tmp started; exec sleep 20",
    ];

    fn kill(pid: &str) {
        Command::new("/bin/sh")
            .args(["-c", "kill -KILL \"$1\"", "sh", pid.trim()])
            .status()
            .unwrap();
    }

    /// Sends INT once the program runs, then each signal of `more` after its
    /// pause in milliseconds.
    fn press(started: &Path, more: &[(u64, i32)]) -> impl FnOnce(&AtomicI32) -> Instant + Send {
        move |signals| {
            wait_until("program", || started.exists());
            let first = Instant::now();
            signals.store(INT, SeqCst);
            for &(pause, number) in more {
                thread::sleep(Duration::from_millis(pause));
                then_send(signals, number);
            }
            first
        }
    }

    /// Sends one more signal. There is room for one, so the one before it must
    /// be taken first.
    fn then_send(signals: &AtomicI32, number: i32) {
        wait_until("end of the signal before", || signals.load(SeqCst) == 0);
        signals.store(number, SeqCst);
    }

    /// A program that ignores INT and ends with 7 on TERM.
    const STUBBORN: [&str; 3] = [
        "sh",
        "-c",
        "trap '' INT; trap 'exit 7' TERM; echo $$ > started.tmp && mv started.tmp started; n=0; while [ $n -lt 200 ]; do sleep 0.1; n=$((n+1)); done",
    ];

    /// Runs session.sh under `interpreter` as sshd would. Its `mv` sends `signal`
    /// through signal.sh as soon as the job file is there. Returns the exit code
    /// and the home folder.
    fn session_script(
        interpreter: &str,
        signal: &str,
        command: &[&str],
    ) -> (Option<i32>, tempfile::TempDir) {
        let home = tempfile::tempdir().unwrap();
        fs::create_dir(home.path().join("bin")).unwrap();
        let mv = home.path().join("bin/mv");
        write_program(
            &mv,
            "#!/bin/sh\n/bin/mv \"$@\" || exit\n[ -n \"$SEND\" ] || exit 0\ntrap '' HUP INT QUIT TERM\n/bin/sh \"$HOME/signal.sh\" test \"$SEND\"\n",
        );
        fs::write(home.path().join("signal.sh"), SIGNAL).unwrap();
        let path = std::env::var("PATH").unwrap();
        let status = Command::new("perl")
            .args(["-MPOSIX", "-e", AS_SSHD, interpreter, "-c", SESSION])
            .arg("firecrab-shell")
            .args(command)
            .env("HOME", home.path())
            .env("PATH", format!("{}/bin:{path}", home.path().display()))
            .env("FIRECRAB_JOB", "test")
            .env("SEND", signal)
            // The script must not take this for a signal that it got.
            .env("early", "99")
            .current_dir(home.path())
            .stdin(Stdio::null())
            .status()
            .unwrap();
        (status.code(), home)
    }

    /// The POSIX shells of this computer. A sandbox has bash, dash or BusyBox.
    fn interpreters() -> impl Iterator<Item = &'static str> {
        ["/bin/sh", "/bin/bash", "/bin/dash"]
            .into_iter()
            .filter(|path| Path::new(path).exists())
    }

    #[test]
    fn a_signal_right_after_the_job_file_is_not_lost() {
        for interpreter in interpreters() {
            for (signal, code) in [("INT", 130), ("QUIT", 131), ("TERM", 143), ("HUP", 129)] {
                for round in 0..10 {
                    let (status, home) =
                        session_script(interpreter, signal, &["sh", "-c", ": > ran"]);
                    let case = format!("{interpreter} {signal} {round}");
                    assert_eq!(status, Some(code), "{case}");
                    assert!(!home.path().join("ran").exists(), "{case}");
                    assert!(!home.path().join(".firecrab-job-test").exists(), "{case}");
                }
            }
        }
    }

    #[test]
    fn the_job_file_goes_away_however_the_command_ends() {
        for interpreter in interpreters() {
            // `exit` is a builtin: it ends the script's shell itself.
            for (command, code) in [(&["exit", "3"][..], 3), (&["sh", "-c", ": > ran"][..], 0)] {
                let (status, home) = session_script(interpreter, "", command);
                assert_eq!(status, Some(code), "{interpreter} {command:?}");
                assert_eq!(home.path().join("ran").exists(), code == 0);
                assert!(
                    !home.path().join(".firecrab-job-test").exists(),
                    "{interpreter}"
                );
            }
        }
        let sandbox = Sandbox::new();
        assert_eq!(sandbox.run(&["exit", "3"], "").code, 3);
        assert!(sandbox.job_files().is_empty(), "{:?}", sandbox.job_files());
    }

    const SOON: Duration = Duration::from_secs(10);

    #[test]
    fn arguments_and_output_pass_through_unchanged() {
        let sandbox = Sandbox::new();
        let ran = sandbox.run(
            &[
                "printf",
                "[%s]",
                "it's",
                "a  b",
                "$HOME",
                "*",
                "",
                "한글\n줄",
                "-n",
            ],
            "",
        );
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert_eq!(ran.stdout, "[it's][a  b][$HOME][*][][한글\n줄][-n]");
        let ran = sandbox.run(&["wc", "-c"], "12345");
        assert_eq!(ran.stdout.trim(), "5");
    }

    #[test]
    fn exit_codes_pass_through() {
        let sandbox = Sandbox::new();
        let code = |command: &[&str]| sandbox.run(command, "").code;
        assert_eq!(code(&["sh", "-c", "exit 7"]), 7);
        assert_eq!(code(&["no-such-command"]), 127);
        assert_eq!(code(&["sh", "-c", "kill -SEGV $$"]), 139);
        assert_eq!(Sandbox::with("exit 255").run(&["true"], "").code, 255);
        assert_eq!(Sandbox::with("kill -9 $$").run(&["true"], "").code, 137);
    }

    #[test]
    fn without_a_command_a_login_shell_reads_standard_input() {
        let ran = Sandbox::new().run(&[], "exit 3\n");
        assert_eq!(ran.code, 3, "{}", ran.stderr);
    }

    #[test]
    fn a_terminal_is_asked_for_only_when_both_ends_are_terminals() {
        let sandbox = Sandbox::new();
        for (input, output, terminal) in [
            (false, false, false),
            (false, true, false),
            (true, false, false),
            (true, true, true),
        ] {
            assert_eq!(tty(input, output), terminal, "{input} {output}");
            let (ssh, job) = shell(&sandbox.target, "pista", "ubuntu", &[], terminal);
            let has = |flag| ssh.get_args().any(|arg| arg == flag);
            assert_eq!((has("-t"), has("-T")), (terminal, !terminal));
            // Only without a terminal does the script record a job to signal.
            assert_eq!(job.is_none(), terminal);
        }
    }

    #[test]
    fn the_remote_command_line_has_only_quoted_values() {
        let sandbox = Sandbox::new();
        let words = |command: &Command| -> Vec<String> {
            command
                .get_args()
                .map(|arg| arg.to_string_lossy().into_owned())
                .collect()
        };
        let command = ["ls".to_owned(), "a b".to_owned()];
        let (ssh, job) = shell(&sandbox.target, "pista", "it's", &command, false);
        let job = job.unwrap();
        assert!(job.len() == 32 && job.bytes().all(|c| c.is_ascii_hexdigit()));
        let args = words(&ssh);
        let (line, options) = args.split_last().unwrap();
        assert!(
            options.ends_with(
                &[
                    "-T",
                    "-o",
                    "SendEnv=COLORTERM",
                    "-o",
                    "ClearAllForwardings=yes",
                    "pista@192.0.2.10"
                ]
                .map(str::to_owned)
            )
        );
        assert_eq!(
            *line,
            format!(
                "exec env FIRECRAB_SANDBOX='it'\\''s' FIRECRAB_JOB={job} /bin/bash -lc {} firecrab-shell 'ls' 'a b'",
                quote(login_script().trim_end())
            )
        );
        let (ssh, _) = shell(&sandbox.target, "pista", "ubuntu", &[], true);
        assert_eq!(
            *words(&ssh).last().unwrap(),
            format!(
                "exec env FIRECRAB_SANDBOX='ubuntu' /bin/sh -c {} firecrab-shell",
                quote(login_script().trim_end())
            )
        );
        let signal = words(&signal_job(&sandbox.target, "pista", &job, "TERM"));
        assert_eq!(
            *signal.last().unwrap(),
            format!(
                "exec /bin/sh -c {} firecrab-signal {job} TERM",
                quote(SIGNAL.trim_end())
            )
        );
        assert_eq!(signal[signal.len() - 2], "pista@192.0.2.10");
    }

    #[test]
    fn the_terminal_interface_can_give_the_hint_in_its_own_language() {
        let line = localized_session(Some(
            "Les fichiers de l'utilisateur sont dans /root. sudo ls /root",
        ));
        assert!(line.contains("Les fichiers"));
        assert!(!line.contains("Your earlier files"));
        assert!(line.contains(&quote(
            "Les fichiers de l'utilisateur sont dans /root. sudo ls /root"
        )));
    }

    #[test]
    fn the_earlier_files_hint_is_consumed_only_by_an_interactive_login() {
        let home = tempfile::tempdir().unwrap();
        let flag = home.path().join(".firecrab-earlier-files");
        std::fs::create_dir(&flag).unwrap();
        let run = |args: &[&str]| {
            Command::new("/bin/sh")
                .args(["-c", &SESSION.replace("[ -t 1 ]", "true"), "sh"])
                .args(args)
                .env("HOME", home.path())
                .env("SHELL", "/usr/bin/true")
                .output()
                .unwrap()
                .stdout
        };
        assert!(run(&["true"]).is_empty());
        assert!(flag.exists());
        assert!(String::from_utf8_lossy(&run(&[])).contains("sudo ls /root"));
        assert!(run(&[]).is_empty());
    }

    #[test]
    fn an_ssh_that_cannot_start_is_a_failure() {
        let Failure(message) = start(&mut Command::new("/no-such-ssh")).unwrap_err();
        assert!(message.contains("Could not run ssh"), "{message}");
    }

    #[test]
    fn the_first_signal_reaches_the_job_and_its_exit_code_comes_back() {
        // The forwarding ssh records its process id and group.
        let sandbox = Sandbox::with(
            "case $last in *firecrab-signal*) echo $$ $(ps -o pgid= -p $$) > group ;; esac",
        );
        let (ran, took) = sandbox.interrupt(&SLEEPER, send, press(&sandbox.path("started"), &[]));
        assert_eq!(ran.code, 130, "{}", ran.stderr);
        assert!(took < SOON, "{took:?}");
        assert!(sandbox.job_files().is_empty(), "{:?}", sandbox.job_files());
        // A group of its own: a second Ctrl-C must not reach it.
        let group = sandbox.read("group");
        let group: Vec<_> = group.split_whitespace().collect();
        assert!(group.len() == 2 && group[0] == group[1], "{group:?}");

        let sandbox = Sandbox::new();
        let handles = [
            "sh",
            "-c",
            "trap 'exit 5' INT; : > started; n=0; while [ $n -lt 200 ]; do sleep 0.1; n=$((n+1)); done",
        ];
        let (ran, _) = sandbox.interrupt(&handles, send, press(&sandbox.path("started"), &[]));
        assert_eq!(ran.code, 5, "{}", ran.stderr);
    }

    #[test]
    fn a_signal_before_the_command_started_is_sent_again() {
        // The command starts late. Until it runs, the forwarding ssh looks at a
        // home without the job: this test is about sending again. A signal
        // between the job file and the start of the program is for session.sh
        // to remember, and has a test of its own.
        let sandbox = Sandbox::with(
            "case $last in\n*firecrab-signal*) echo >> sent; [ -e started ] || HOME=/no-such-home ;;\n*) sleep 1 ;;\nesac",
        );
        let (ran, took) = sandbox.interrupt(&SLEEPER, send, |signals| {
            signals.store(INT, SeqCst);
            Instant::now()
        });
        assert_eq!(ran.code, 130, "{}", ran.stderr);
        assert!(took < SOON, "{took:?}");
        assert!(sandbox.read("sent").lines().count() > 1);
    }

    #[test]
    fn two_quick_signals_still_stop_the_job() {
        // The slow forwarding ssh is still on its way at the second signal.
        let sandbox = Sandbox::with("case $last in *firecrab-signal*) sleep 0.5 ;; esac");
        let started = sandbox.path("started");
        let (ran, took) = sandbox.interrupt(&SLEEPER, send, press(&started, &[(100, INT)]));
        assert_eq!(ran.code, 130, "{}", ran.stderr);
        assert!(took < SOON, "{took:?}");
        let pid = sandbox.read("started");
        wait_until("end of the program", || !alive(&pid));
    }

    #[test]
    fn the_program_gets_the_second_signal_too() {
        // Once after the first one arrived, once while it is on its way.
        for (delay, pause) in [("0", 500), ("0.5", 100)] {
            let sandbox = Sandbox::with(&format!(
                "case $last in *firecrab-signal*) sleep {delay} ;; esac"
            ));
            let sent = RefCell::new(Vec::new());
            let (ran, took) = sandbox.interrupt(
                &STUBBORN,
                |target, job, name| {
                    sent.borrow_mut().push(name.to_owned());
                    send(target, job, name)
                },
                press(&sandbox.path("started"), &[(pause, TERM)]),
            );
            assert_eq!(ran.code, 7, "{}", ran.stderr);
            assert!(took < SOON, "{took:?}");
            assert_eq!(*sent.borrow(), ["INT", "TERM"]);
            assert!(ran.said.is_empty(), "{:?}", ran.said);
        }
    }

    #[test]
    fn a_third_signal_disconnects() {
        // The forwarding ssh says when the job has the signal.
        let sandbox = Sandbox::with(
            "case $last in *firecrab-signal*) sh -c \"$last\"; code=$?; echo >> delivered; exit $code ;; esac",
        );
        let sent = RefCell::new(Vec::new());
        let (ran, took) = sandbox.interrupt(
            &STUBBORN,
            |target, job, name| {
                sent.borrow_mut().push(name.to_owned());
                send(target, job, name)
            },
            |signals| {
                let first = press(&sandbox.path("started"), &[])(signals);
                for count in [1, 2] {
                    wait_until("delivery", || {
                        sandbox.read("delivered").lines().count() == count
                    });
                    then_send(signals, INT);
                }
                first
            },
        );
        kill(&sandbox.read("started"));
        assert_eq!(ran.code, 130, "{}", ran.stderr);
        assert!(took < SOON, "{took:?}");
        assert_eq!(*sent.borrow(), ["INT", "INT"]);
        assert_eq!(ran.said, [DISCONNECTED]);
    }

    #[test]
    fn the_first_two_signals_are_passed_on_in_order_before_a_third_disconnects() {
        let on_its_way = Some(Duration::from_millis(1));
        let mut waiting = Waiting::default();
        assert_eq!(waiting.next(None), Next::Nothing);
        waiting.add(INT);
        assert_eq!(waiting.next(None), Next::Deliver(INT));
        // Two more arrive during the first delivery.
        waiting.add(TERM);
        waiting.add(HUP);
        assert_eq!(waiting.next(on_its_way), Next::Nothing);
        assert_eq!(waiting.next(None), Next::Deliver(TERM));
        assert_eq!(waiting.next(on_its_way), Next::Nothing);
        assert_eq!(waiting.next(None), Next::Disconnect(HUP));

        // A delivery that hangs: any signal that waits ends the connection.
        for more in [&[TERM][..], &[TERM, HUP]] {
            let mut waiting = Waiting::default();
            waiting.add(INT);
            assert_eq!(waiting.next(None), Next::Deliver(INT));
            assert_eq!(waiting.next(Some(PATIENCE)), Next::Nothing);
            for &number in more {
                waiting.add(number);
            }
            let last = *more.last().unwrap();
            assert_eq!(waiting.next(Some(PATIENCE)), Next::Disconnect(last));
        }
    }

    #[test]
    fn a_signal_that_insists_after_a_lost_connection_keeps_the_code_of_ssh() {
        let sandbox = Sandbox::with(
            "case $last in\n*firecrab-signal*) : > forwards; exec sleep 8 ;;\n*) echo $$ > ssh.tmp; mv ssh.tmp session; while [ ! -e forwards ]; do sleep 0.05; done; exit 255 ;;\nesac",
        );
        let (ran, took) = sandbox.interrupt(&SLEEPER, send, |signals| {
            signals.store(INT, SeqCst);
            let first = Instant::now();
            wait_until("session", || sandbox.path("session").exists());
            // It is gone only after `follow` has read its exit code.
            let pid = sandbox.read("session");
            wait_until("end of the session", || !alive(&pid));
            then_send(signals, INT);
            first
        });
        assert_eq!(ran.code, 255, "{}", ran.stderr);
        assert!(took >= PATIENCE, "{took:?}");
        assert_eq!(ran.said, [DISCONNECTED]);
    }

    #[test]
    fn a_second_signal_ends_a_connection_that_does_not_answer() {
        // Once before the two seconds that the first signal gets, once after.
        for pause in [100, 2100] {
            let sandbox = Sandbox::with("case $last in *firecrab-signal*) exec sleep 8 ;; esac");
            let started = sandbox.path("started");
            let (ran, took) = sandbox.interrupt(&SLEEPER, send, press(&started, &[(pause, INT)]));
            // The program outlives its connection here, as in a real sandbox.
            kill(&sandbox.read("started"));
            assert_eq!(ran.code, 130, "{}", ran.stderr);
            let least = PATIENCE.max(Duration::from_millis(pause));
            assert!(
                took >= least && took < least + Duration::from_secs(5),
                "{took:?}"
            );
            assert_eq!(ran.said, [DISCONNECTED]);
        }
    }

    #[test]
    fn a_signal_that_does_not_arrive_is_told() {
        // The program ends by itself.
        let program = ["sh", "-c", ": > started; sleep 1"];
        for failing in ["exit 1", "exit 255", "kill -9 $$"] {
            let sandbox = Sandbox::with(&format!(
                "case $last in *firecrab-signal*) {failing} ;; esac"
            ));
            let started = sandbox.path("started");
            let (ran, _) = sandbox.interrupt(&program, send, press(&started, &[]));
            assert_eq!(ran.code, 0, "{failing}: {}", ran.stderr);
            assert_eq!(ran.said, [NOT_PASSED], "{failing}");
        }
        // No ssh at all. The second signal is tried too, the third disconnects.
        let sandbox = Sandbox::new();
        let (ran, took) = sandbox.interrupt(
            &SLEEPER,
            |_, _, _| Command::new("/no-such-ssh"),
            press(&sandbox.path("started"), &[(200, INT), (200, INT)]),
        );
        kill(&sandbox.read("started"));
        assert_eq!(ran.code, 130, "{}", ran.stderr);
        assert!(took < SOON, "{took:?}");
        assert_eq!(ran.said, [NOT_PASSED, NOT_PASSED, DISCONNECTED]);
    }

    #[test]
    fn a_delivery_ends_with_the_job() {
        // The forwarding ssh hangs, and the program ends by itself.
        let sandbox = Sandbox::with(
            "case $last in *firecrab-signal*) echo $$ > forwarder; exec sleep 8 ;; esac",
        );
        let program = ["sh", "-c", ": > started; sleep 1"];
        let started = sandbox.path("started");
        let (ran, took) = sandbox.interrupt(&program, send, press(&started, &[]));
        assert_eq!(ran.code, 0, "{}", ran.stderr);
        assert!(took < Duration::from_secs(6), "{took:?}");
        let forwarder = sandbox.read("forwarder");
        assert!(!forwarder.is_empty() && !alive(&forwarder), "{forwarder}");
        assert!(ran.said.is_empty(), "{:?}", ran.said);
    }

    #[test]
    fn a_lost_connection_waits_for_the_signal() {
        let sandbox = Sandbox::with(
            "case $last in\n*firecrab-signal*) sleep 1; : > delivered; exit 0 ;;\n*) sleep 0.3; exit 255 ;;\nesac",
        );
        let (ran, _) = sandbox.interrupt(&SLEEPER, send, |signals| {
            signals.store(INT, SeqCst);
            Instant::now()
        });
        assert_eq!(ran.code, 255, "{}", ran.stderr);
        assert!(sandbox.path("delivered").exists());
        assert!(ran.said.is_empty(), "{:?}", ran.said);
    }

    #[test]
    fn a_session_that_ends_with_255_is_told() {
        for (command, by) in [
            (&[][..], "the last command in the shell"),
            (&["true".to_owned()][..], "the command itself"),
        ] {
            // With a terminal. Without one, a flow test looks at stderr.
            let code_and_lines = |end: &str| {
                let sandbox = Sandbox::with(end);
                let said = RefCell::new(Vec::new());
                let name = "\u{1b}[31mubuntu\u{7}";
                let code = run_as(&sandbox.target, "pista", name, command, true, |line| {
                    said.borrow_mut().push(line.to_owned());
                });
                (code.unwrap(), said.into_inner())
            };
            let line =
                format!("Exit code 255: the connection to `ubuntu` was lost, or {by} returned it.");
            assert_eq!(code_and_lines("exit 255"), (255, vec![line]));
            assert_eq!(code_and_lines("exit 254"), (254, vec![]));
        }
    }

    #[test]
    fn the_job_name_is_not_passed_to_the_program() {
        let ran = Sandbox::new().run(&["env"], "");
        assert!(
            ran.stdout
                .lines()
                .any(|line| line == "FIRECRAB_SANDBOX=ubuntu")
        );
        assert!(!ran.stdout.contains("FIRECRAB_JOB"), "{}", ran.stdout);
    }
}
