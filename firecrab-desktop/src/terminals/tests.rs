//! Terminals on the local shell, with stand-ins for the tools of the sandbox.
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::*;
use crate::guest::shell::{End, Limit, Line, Local, Output, Stop};

struct Sandbox {
    dir: tempfile::TempDir,
    local: Local,
    /// Answers of the account script, the first one first.
    accounts: Mutex<Vec<&'static str>>,
    /// What the sandbox answers to the next questions, before anything else.
    lacks: Mutex<Vec<Lack>>,
}

impl Sandbox {
    fn new(login: &str) -> Arc<Self> {
        let dir = tempfile::tempdir().unwrap();
        let local = Local::new(dir.path());
        let sandbox = Self {
            dir,
            local,
            accounts: Mutex::default(),
            lacks: Mutex::default(),
        };
        sandbox.program("tty", r#"echo "$TMPDIR/pts""#);
        for name in ["stty", "chown"] {
            sandbox.program(
                name,
                &format!(r#"printf '%s\n' "$*" >> "$TMPDIR/{name}.log""#),
            );
        }
        sandbox.program("getent", r#"echo "dev:x:1000:1000::$TMPDIR:$TMPDIR/login""#);
        sandbox.program(
            "setpriv",
            r#"printf '%s\n' "$*" >> "$TMPDIR/setpriv.log"; shift 3; exec "$@""#,
        );
        sandbox.program("login", login);
        Arc::new(sandbox)
    }

    fn program(&self, name: &str, body: &str) {
        crate::program::write_program(self.dir.path().join(name), format!("#!/bin/sh\n{body}\n"));
    }

    fn get(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    fn here(&self, text: &str) -> String {
        let run = self.dir.path().join("run");
        text.replace("/run/firecrab/terminals", run.to_str().unwrap())
    }
}

impl Shell for Sandbox {
    fn run(&self, vm: &Place, script: &str, args: &[&str], limit: Limit) -> Result<Output, Lack> {
        let mut lacks = self.lacks.lock().unwrap();
        if !lacks.is_empty() {
            return Err(lacks.remove(0));
        }
        drop(lacks);
        if script.contains("Prepares the account that `firecrab shell` logs in to.") {
            let mut answers = self.accounts.lock().unwrap();
            let answer = if answers.is_empty() {
                "ready dev\n"
            } else {
                answers.remove(0)
            };
            if args[0] == "create" {
                std::thread::sleep(Duration::from_millis(300));
            }
            return Ok(Output {
                code: 0,
                out: answer.into(),
                err: self.get("account.err").into_bytes(),
            });
        }
        self.local.run(vm, &self.here(script), args, limit)
    }

    fn follow(&self, _: &Place, _: &str, _: &[&str], _: &Stop, _: &mut dyn FnMut(Line)) -> End {
        End::Code(0)
    }

    fn command(
        &self,
        vm: &Place,
        args: &[&str],
        terminal: bool,
    ) -> Result<std::process::Command, Lack> {
        let args: Vec<String> = args.iter().map(|a| self.here(a)).collect();
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let mut command = self.local.command(vm, &args, terminal)?;
        command
            .env("SHELL", self.dir.path().join("login"))
            .env("HOME", self.dir.path());
        Ok(command)
    }
}

fn place() -> Place {
    Place {
        id: "vm-1".into(),
        name: "spike".into(),
        on: true,
        ..Place::default()
    }
}

const SIZE: Size = Size { rows: 24, cols: 80 };

fn terminals(sandbox: &Arc<Sandbox>) -> Terminals {
    let sandbox = sandbox.clone();
    Terminals::new(
        Arc::new(move || Ok(sandbox.clone() as Arc<dyn Shell>)),
        Arc::new(|| {}),
    )
}

/// The row of `key` once `done` holds for it, or None when it went away.
fn wait(terminals: &Terminals, key: Key, done: impl Fn(&Row) -> bool) -> Option<Row> {
    let end = Instant::now() + Duration::from_secs(15);
    loop {
        let row = terminals.rows("vm-1").into_iter().find(|r| r.id == key);
        match row {
            Some(row) if done(&row) => return Some(row),
            None => return None,
            Some(_) if Instant::now() > end => panic!("timed out"),
            Some(_) => std::thread::sleep(Duration::from_millis(10)),
        }
    }
}

fn text(terminals: &Terminals, key: Key) -> String {
    let frame = terminals.frame(key, 0).unwrap();
    frame
        .rows
        .iter()
        .map(|row| {
            row.spans
                .iter()
                .map(|s| s.text.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn until(what: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(10);
    while !what() {
        assert!(Instant::now() < end, "timed out");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A container whose first process collects no children keeps a line of each ended one.
fn alive(pid: i32) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    if stat.rsplit(") ").next().is_some_and(|s| s.starts_with('Z')) {
        return false;
    }
    rustix::process::test_kill_process(rustix::process::Pid::from_raw(pid).unwrap()).is_ok()
}

#[test]
fn code_zero_closes_a_code_keeps_the_picture_and_255_is_a_lost_connection() {
    let sandbox = Sandbox::new(
        r#"echo "last words"; case $(head -c 1) in 0) exit 0;; 3) exit 3;; *) exit 255;; esac"#,
    );
    let mut list = terminals(&sandbox);
    let ok = list.open(&place(), Kind::Shell, SIZE).unwrap();
    let failed = list.open(&place(), Kind::Shell, SIZE).unwrap();
    let lost = list.open(&place(), Kind::Shell, SIZE).unwrap();
    for (key, code) in [(ok, "0"), (failed, "3"), (lost, "x")] {
        wait(&list, key, |r| r.state == State::Running);
        list.text(key, code);
    }
    assert_eq!(wait(&list, ok, |_| false), None);
    assert!(!list.keys().contains(&ok));
    let row = wait(&list, failed, |r| !r.state.open()).unwrap();
    assert_eq!(row.state, State::Ended(Some(3)));
    assert!(text(&list, failed).contains("last words"));
    assert_eq!(
        wait(&list, lost, |r| !r.state.open()).unwrap().state,
        State::Lost
    );
    assert_eq!(list.open_count(), 0);
    assert_eq!(list.rows("vm-1").len(), 2);
    // The shell is the login shell of the account, on a terminal of the size asked for.
    assert!(sandbox.get("stty.log").starts_with("rows 24 cols 80\n"));
    assert!(sandbox.get("setpriv.log").contains("--reuid=1000"));
    assert_eq!(list.rows("vm-1")[0].title, "dev@spike");
}

#[test]
fn a_shell_that_ran_a_while_closes_with_any_code_but_a_sign_in_stays() {
    let sandbox = Sandbox::new(r#"echo ready; head -c 1 > /dev/null; exit 3"#);
    std::fs::create_dir_all(sandbox.dir.path().join(".local/bin")).unwrap();
    sandbox.program(
        ".local/bin/claude",
        "echo ready; head -c 1 > /dev/null; exit 4",
    );
    let mut list = terminals(&sandbox);
    let shell = list.open(&place(), Kind::Shell, SIZE).unwrap();
    let sign_in = list
        .open(&place(), Kind::SignIn(Provider::Claude), SIZE)
        .unwrap();
    for key in [shell, sign_in] {
        until(|| text(&list, key).contains("ready"));
    }
    std::thread::sleep(Duration::from_millis(3100));
    list.text(shell, "x");
    list.text(sign_in, "x");
    assert_eq!(wait(&list, shell, |_| false), None);
    let row = wait(&list, sign_in, |r| !r.state.open()).unwrap();
    assert_eq!(row.state, State::Ended(Some(4)));
    assert_eq!(list.count(&place().id), 1);
}

#[test]
fn a_sandbox_that_turned_on_is_asked_again_until_its_ssh_answers() {
    let sandbox = Sandbox::new("echo ready; sleep 5");
    let refused = "ssh: connect to host 10.0.0.2 port 22: Connection refused";
    sandbox
        .lacks
        .lock()
        .unwrap()
        .extend([Lack::Starting, Lack::NoAnswer(refused.into())]);
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    assert!(wait(&list, key, |r| r.state == State::Waiting).is_some());
    let row = wait(&list, key, |r| r.state == State::Running).unwrap();
    assert_eq!((row.title.as_str(), row.lack), ("dev@spike", None));
    list.close(key);
}

#[test]
fn a_first_start_that_says_nothing_is_waited_for_but_a_refused_key_ends_at_once() {
    // Through the relay on macOS, ssh ends with 255 and says nothing until SSH listens.
    let sandbox = Sandbox::new("echo ready; sleep 5");
    sandbox
        .lacks
        .lock()
        .unwrap()
        .extend([Lack::NoAnswer(String::new()), Lack::NoAnswer(String::new())]);
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    assert!(wait(&list, key, |r| r.state == State::Waiting).is_some());
    assert!(wait(&list, key, |r| r.state == State::Running).is_some());
    list.close(key);
    let denied = Lack::NoAnswer("root@10.0.0.2: Permission denied (publickey).".into());
    sandbox.lacks.lock().unwrap().push(denied.clone());
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    let row = wait(&list, key, |r| !r.state.open()).unwrap();
    assert_eq!((row.state, row.lack), (State::Lost, Some(denied)));
}

#[test]
fn another_answer_ends_at_once_with_its_reason_and_closing_stops_the_questions() {
    let sandbox = Sandbox::new("echo ready; sleep 5");
    sandbox.lacks.lock().unwrap().push(Lack::Invalid);
    let mut list = terminals(&sandbox);
    let container = list
        .open(&place(), Kind::Container("web".into()), SIZE)
        .unwrap();
    let row = wait(&list, container, |r| !r.state.open()).unwrap();
    assert_eq!((row.state, row.lack), (State::Lost, Some(Lack::Invalid)));
    sandbox
        .lacks
        .lock()
        .unwrap()
        .extend(std::iter::repeat_n(Lack::Starting, 100));
    let waiting = list.open(&place(), Kind::Shell, SIZE).unwrap();
    wait(&list, waiting, |r| r.state == State::Waiting);
    list.close(waiting);
    let left = sandbox.lacks.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(sandbox.lacks.lock().unwrap().len(), left);
    assert!(left > 97, "{left}");
}

#[test]
fn a_query_gets_its_answer_from_the_emulator() {
    let sandbox =
        Sandbox::new(r#"printf 'ready\033[6n'; head -c 6 > "$TMPDIR/answer"; echo done; sleep 5"#);
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("done"));
    assert_eq!(sandbox.get("answer"), "\x1b[1;6R");
    list.close(key);
}

#[test]
fn a_root_fallback_says_why_and_the_next_terminal_tries_again() {
    let sandbox = Sandbox::new(r#"printf '\033]0;root@kernel:~\007\rwelcome\r\n'; exec cat"#);
    sandbox
        .accounts
        .lock()
        .unwrap()
        .extend(["outdated\n", "ready dev\n"]);
    let mut list = terminals(&sandbox);
    let root = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, root).contains("welcome"));
    let first = text(&list, root);
    assert!(
        first.contains("root") && first.contains("restart"),
        "{first}"
    );
    assert_eq!(list.rows("vm-1")[0].title, "root@spike");
    let next = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, next).contains("welcome"));
    assert!(!text(&list, next).contains("root"));
    list.close_all();
}

#[test]
fn a_failed_install_shows_the_last_package_error_below_the_root_warning() {
    let sandbox = Sandbox::new("echo welcome; exec cat");
    sandbox.accounts.lock().unwrap().push("no-packages\n");
    std::fs::write(
        sandbox.dir.path().join("account.err"),
        "ignored\nmirror refused\n",
    )
    .unwrap();
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("welcome"));
    let screen = text(&list, key);
    let mut lines = screen.lines();
    assert!(lines.next().unwrap().contains("root"));
    assert_eq!(lines.next().unwrap().trim(), "mirror refused");
    assert!(!screen.contains("ignored"));
    list.close_all();
}

#[test]
fn stopping_does_not_start_a_root_shell() {
    let sandbox = Sandbox::new("echo welcome; exec cat");
    sandbox.accounts.lock().unwrap().push("stopping\n");
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    let row = wait(&list, key, |r| {
        matches!(r.state, State::Lost | State::Running)
    })
    .unwrap();
    assert_eq!(row.state, State::Lost);
    assert!(
        row.lack
            .unwrap()
            .message(crate::words::Words::EN)
            .contains("turning off")
    );
    assert!(sandbox.get("stty.log").is_empty());
}

#[test]
fn the_first_login_alone_mentions_work_in_the_root_home() {
    let sandbox = Sandbox::new("echo welcome; exec cat");
    std::fs::create_dir(sandbox.dir.path().join(".firecrab-earlier-files")).unwrap();
    let mut list = terminals(&sandbox);
    for expected in [true, false] {
        let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
        until(|| text(&list, key).contains("welcome"));
        assert_eq!(text(&list, key).contains("sudo ls /root"), expected);
        list.close(key);
    }
}

#[test]
fn the_account_of_firecrab_shell_logs_in_and_owns_its_terminal() {
    let sandbox = Sandbox::new("echo \"$FIRECRAB_SANDBOX $TERM $COLORTERM\"; sleep 5");
    sandbox
        .accounts
        .lock()
        .unwrap()
        .extend(["missing\n", "ready dev\n"]);
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    assert!(wait(&list, key, |r| r.state == State::Account).is_some());
    let row = wait(&list, key, |r| r.state == State::Running).unwrap();
    assert_eq!(row.title, "dev@spike");
    until(|| text(&list, key).contains("spike xterm-256color truecolor"));
    let pts = format!("{}/pts", sandbox.dir.path().display());
    assert_eq!(sandbox.get("chown.log"), format!("-- dev {pts}\n"));
    let dir = sandbox.dir.path().display();
    assert_eq!(
        sandbox.get("setpriv.log"),
        format!(
            "--reuid=1000 --regid=1000 --init-groups env HOME={dir} USER=dev LOGNAME=dev \
             SHELL={dir}/login {dir}/login -l\n"
        )
    );
    list.close(key);
}

/// The files of the terminals, by name.
fn files(sandbox: &Sandbox) -> Vec<(String, String)> {
    let mut all: Vec<_> = std::fs::read_dir(sandbox.dir.path().join("run"))
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read_to_string(path).unwrap())
        })
        .collect();
    all.sort();
    all
}

#[test]
fn a_start_clears_the_files_of_gone_programs_and_a_resize_leaves_a_gone_one_alone() {
    let sandbox = Sandbox::new("echo ready; sleep 10");
    let run = sandbox.dir.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(run.join("dead"), "/dev/pts/9 999999\n").unwrap();
    std::fs::write(run.join("old"), "/dev/pts/8\n").unwrap();
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    wait(&list, key, |r| r.state == State::Running);
    let all = files(&sandbox);
    assert_eq!(all.len(), 1, "{all:?}");
    let (name, text) = &all[0];
    let pts = format!("{}/pts", sandbox.dir.path().display());
    assert!(text.starts_with(&format!("{pts} ")), "{text}");
    std::fs::write(run.join(name), format!("{pts} 999999\n")).unwrap();
    list.resize(key, Size { rows: 30, cols: 90 });
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(sandbox.get("stty.log"), "rows 24 cols 80\n");
    list.close(key);
}

#[test]
fn closing_the_remote_terminal_hangs_up_the_shell_and_its_jobs() {
    let sandbox = Sandbox::new("exec /bin/bash --norc --noprofile -i");
    let dir = sandbox.dir.path();
    let start = dir.join("start.sh");
    std::fs::write(&start, sandbox.here(include_str!("start.sh"))).unwrap();
    let line = format!("sh '{}' ab12 24 80 ''", start.display());
    let mut script = std::process::Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", "/bin/sh", "-c", &line]);
    } else {
        script.args(["-q", "-c", &line, "/dev/null"]);
    }
    let path = format!("{}:{}", dir.display(), std::env::var("PATH").unwrap());
    let mut child = script
        .env("PATH", path)
        .env("TMPDIR", dir)
        .env("SHELL", dir.join("login"))
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    std::io::Write::write_all(
        &mut input,
        b"sleep 40 & echo $! > \"$TMPDIR/job\"; sh -c 'echo $$ > \"$TMPDIR/front\"; exec sleep 41'\n",
    )
    .unwrap();
    until(|| !sandbox.get("job").is_empty() && !sandbox.get("front").is_empty());
    let pids: Vec<i32> = ["job", "front"]
        .iter()
        .map(|name| sandbox.get(name).trim().parse().unwrap())
        .collect();
    child.kill().unwrap();
    child.wait().unwrap();
    until(|| !pids.iter().any(|&pid| alive(pid)));
    drop(input);
}

#[test]
fn what_is_typed_while_the_terminal_opens_waits_for_the_program() {
    let sandbox = Sandbox::new(r#"head -c 3 > "$TMPDIR/early"; echo got; sleep 5"#);
    sandbox
        .accounts
        .lock()
        .unwrap()
        .extend(["missing\n", "ready dev\n"]);
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    list.text(key, "abc");
    until(|| text(&list, key).contains("got"));
    assert_eq!(sandbox.get("early"), "abc");
    list.close(key);
}

#[test]
fn a_resize_sends_only_the_newest_size_after_it_settles() {
    let sandbox = Sandbox::new("echo ready; sleep 10");
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    wait(&list, key, |r| r.state == State::Running);
    for cols in 81..=120 {
        list.resize(key, Size { rows: 30, cols });
    }
    assert_eq!(
        list.frame(key, 0).unwrap().size,
        Size {
            rows: 30,
            cols: 120
        }
    );
    let pts = format!("{}/pts", sandbox.dir.path().display());
    until(|| sandbox.get("stty.log").lines().count() == 2);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        sandbox.get("stty.log"),
        format!("rows 24 cols 80\n-F {pts} rows 30 cols 120\n")
    );
    list.close(key);
}

#[test]
fn closing_leaves_no_process_behind() {
    let sandbox = Sandbox::new(
        r#"sleep 30 & echo $! > "$TMPDIR/pid"; echo $$ >> "$TMPDIR/pid"; echo started; wait"#,
    );
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("started"));
    let pids: Vec<i32> = sandbox
        .get("pid")
        .lines()
        .map(|l| l.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    list.close(key);
    until(|| !pids.iter().any(|&pid| alive(pid)));
    assert!(list.rows("vm-1").is_empty());
}

#[test]
fn a_flood_of_output_keeps_the_history_and_the_frames_short() {
    let sandbox = Sandbox::new("exec yes");
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    wait(&list, key, |r| r.state == State::Running);
    let shared = list.find(key).unwrap();
    let end = Instant::now() + Duration::from_secs(1);
    // Work, not time: how many reads pass a face that waits for the lock. A slow computer
    // takes longer for each read, but the reader still lets the face in after one.
    let mut most = 0;
    let mut since = 0;
    while Instant::now() < end {
        let before = shared.reads.load(Ordering::Relaxed);
        let inner = shared.lock();
        most = most.max(shared.reads.load(Ordering::Relaxed) - before);
        drop(inner);
        if let Some(frame) = list.frame(key, since) {
            since = frame.generation;
            assert!(frame.history <= HISTORY);
            assert_eq!(frame.rows.len(), SIZE.rows as usize);
        }
        std::thread::sleep(Duration::from_millis(16));
    }
    // Each read that passes is a window of 5 ms the face missed: 32 is a stall.
    assert!(most <= 32, "{most} reads passed a waiting face");
    let frame = list.frame(key, 0).unwrap();
    assert_eq!(frame.history, HISTORY);
    assert!(frame.rows[3].spans.iter().any(|s| s.text.contains('y')));
    list.close(key);
}

#[test]
fn titles_and_pastes_are_cleaned_and_typing_returns_to_the_end() {
    let long = "x".repeat(60);
    let sandbox = Sandbox::new(&format!(
        r#"printf '\033]2;a\001b\342\200\256c{long}\007'; i=0; while [ $i -lt 40 ]; do printf '%s\r\n' $i; i=$((i+1)); done; printf '\033[?2004h'; head -c 19 > "$TMPDIR/pasted"; echo done; sleep 5"#
    ));
    let mut list = terminals(&sandbox);
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("39"));
    let title = list.rows("vm-1")[0].title.clone();
    assert!(title.starts_with("abcxxx"), "{title}");
    assert_eq!(title.chars().count(), 40);
    let mut up = Press::new(Name::PageUp);
    up.shift = true;
    list.press(key, &up);
    assert!(list.frame(key, 0).unwrap().scrolled > 0);
    until(|| list.frame(key, 0).unwrap().modes.bracketed_paste);
    list.paste(key, "a\r\nb\nc\x1b[201~\x07\td");
    until(|| text(&list, key).contains("done"));
    assert_eq!(list.frame(key, 0).unwrap().scrolled, 0);
    assert_eq!(sandbox.get("pasted"), "\x1b[200~a\rb\rc\td\x1b[201~");
    list.close(key);
}

#[test]
fn a_ninth_terminal_and_a_stopped_sandbox_are_refused_and_the_sandbox_ends_its_own() {
    let sandbox = Sandbox::new("echo ready; sleep 10");
    let mut list = terminals(&sandbox);
    for _ in 0..LIMIT {
        list.open(&place(), Kind::Shell, SIZE).unwrap();
    }
    assert_eq!(list.open(&place(), Kind::Shell, SIZE), Err("term.limit"));
    let off = Place {
        on: false,
        ..place()
    };
    assert_eq!(list.open(&off, Kind::Shell, SIZE), Err("guest.off"));
    assert_eq!(
        list.open(&place(), Kind::Container("-x".into()), SIZE),
        Err("guest.invalid")
    );
    assert_eq!(list.open_count(), LIMIT);
    list.sandbox_off("vm-1");
    assert_eq!(list.open_count(), 0);
}

#[test]
fn a_container_and_a_sign_in_run_their_commands_on_the_terminal() {
    let sandbox = Sandbox::new("exit 9");
    sandbox.program("podbag", r#"echo "podbag $*"; sleep 5"#);
    std::fs::create_dir_all(sandbox.dir.path().join(".local/bin")).unwrap();
    sandbox.program(
        ".local/bin/claude",
        r#"echo "Open https://claude.ai/oauth/authorize?code=true&x=1 to sign in"; head -c 5 > "$TMPDIR/code"; sleep 5"#,
    );
    let mut list = terminals(&sandbox);
    let container = list
        .open(&place(), Kind::Container("web".into()), SIZE)
        .unwrap();
    until(|| text(&list, container).contains("podbag exec -it web /bin/sh"));
    let sign_in = list
        .open(&place(), Kind::SignIn(Provider::Claude), SIZE)
        .unwrap();
    let row = wait(&list, sign_in, |r| r.link.is_some()).unwrap();
    assert_eq!(
        row.link.as_deref(),
        Some("https://claude.ai/oauth/authorize?code=true&x=1")
    );
    assert_eq!(row.title, "Claude");
    list.paste(sign_in, "abcde");
    until(|| sandbox.get("code") == "abcde");
    let titles: Vec<_> = list.rows("vm-1").into_iter().map(|r| r.title).collect();
    assert_eq!(titles, ["web", "Claude"]);
    list.close(container);
    list.close(sign_in);
}

#[test]
fn only_anthropic_addresses_count_as_a_sign_in() {
    for url in [
        "https://claude.ai/oauth",
        "https://console.anthropic.com/x",
        "https://platform.claude.com/a?b",
    ] {
        assert!(sign_in_address(url), "{url}");
    }
    for url in [
        "http://claude.ai/oauth",
        "https://claude.ai.evil.com/",
        "https://evilclaude.ai/",
        "https://claude.ai@evil.com/",
        "https://claude.ai:8080/",
        "https://claude.ai/\u{202e}",
    ] {
        assert!(!sign_in_address(url), "{url}");
    }
}

#[test]
fn a_scroll_a_selection_or_a_size_from_one_face_shows_in_the_other() {
    use std::sync::OnceLock;

    let mut window = crate::mock::terminals("seq 100; exec cat");
    // The page reads the terminal in its wake-up: a lock still held would never let it.
    let page: Arc<OnceLock<(Terminals, Key)>> = Arc::default();
    let seen: Arc<Mutex<Vec<Frame>>> = Arc::default();
    let wake: Wake = {
        let (page, seen) = (page.clone(), seen.clone());
        Arc::new(move || {
            // Held first: a late wake-up of the reader never lands after a newer picture.
            let mut seen = seen.lock().unwrap();
            if let Some((terminals, key)) = page.get()
                && let Some(frame) = terminals.frame(*key, 0)
            {
                seen.push(frame);
            }
        })
    };
    let key = window.open(&place(), Kind::Shell, SIZE).unwrap();
    let _ = page.set((window.share(wake), key));
    until(|| text(&window, key).contains("100"));
    let last = || seen.lock().unwrap().last().cloned().unwrap();

    let mouse = Mouse {
        button: Button::Left,
        down: false,
        motion: false,
        shift: false,
        alt: false,
        ctrl: false,
    };
    window.wheel(key, -3, At::default(), mouse);
    assert_eq!(last().scrolled, 3);
    let before = last().generation;
    window.select(key, At::default(), Some(Select::Lines));
    assert!(last().generation > before);
    window.resize(key, Size { rows: 10, cols: 40 });
    assert_eq!(last().size, Size { rows: 10, cols: 40 });
}

/// Runs `step` on its own thread: a lock held while a face hears fails the test, never hangs it.
fn soon(terminals: Terminals, step: impl FnOnce(&mut Terminals) + Send + 'static) -> Terminals {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut terminals = terminals;
        step(&mut terminals);
        let _ = tx.send(terminals);
    });
    rx.recv_timeout(Duration::from_secs(15))
        .expect("a face that read the terminals when it heard waited for a lock")
}

type Step = Box<dyn FnOnce(&mut Terminals) + Send>;

#[test]
fn a_face_that_reads_the_terminals_when_it_hears_never_waits_for_a_lock() {
    use std::sync::OnceLock;
    use std::sync::atomic::AtomicUsize;

    let window = crate::mock::terminals("printf 'ready\\r\\n'; exec cat");
    let page: Arc<OnceLock<Terminals>> = Arc::default();
    let heard = Arc::new(AtomicUsize::new(0));
    let wake: Wake = {
        let (page, heard) = (page.clone(), heard.clone());
        Arc::new(move || {
            if let Some(page) = page.get() {
                for row in page.rows("vm-1") {
                    page.frame(row.id, 0);
                }
                heard.fetch_add(1, Ordering::SeqCst);
            }
        })
    };
    let hub = Hub::default();
    *hub.0.lock().unwrap() = Arc::downgrade(&window.book);
    let source = window.book.source.clone();
    let _ = page.set(Terminals::join(&hub, source, wake));

    let key = Arc::new(OnceLock::new());
    let first = key.clone();
    let get = move || *first.get().unwrap();
    let (k1, k2, k3, k4) = (get.clone(), get.clone(), get.clone(), get.clone());
    let ways: Vec<(&str, Step)> = vec![
        (
            "an open terminal",
            Box::new(move |w| {
                let _ = key.set(w.open(&place(), Kind::Shell, SIZE).unwrap());
            }),
        ),
        // The reader tells of the output and of the state of the program.
        (
            "the output",
            Box::new(move |w| until(|| text(w, get()).contains("ready"))),
        ),
        (
            "a selection",
            Box::new(move |w| w.select(k1(), At::default(), Some(Select::Lines))),
        ),
        (
            "a size",
            Box::new(move |w| w.resize(k2(), Size { rows: 10, cols: 40 })),
        ),
        (
            "a typed key",
            Box::new(move |w| {
                w.text(k3(), "xyz");
                until(|| text(w, k3()).contains("xyz"));
            }),
        ),
        ("a closed terminal", Box::new(move |w| w.close(k4()))),
        (
            "a sandbox that stopped",
            Box::new(|w| {
                w.open(&place(), Kind::Shell, SIZE).unwrap();
                w.sandbox_off("vm-1");
            }),
        ),
        (
            "the end of the app",
            Box::new(|w| {
                w.open(&place(), Kind::Shell, SIZE).unwrap();
                w.close_all();
            }),
        ),
    ];
    let mut window = window;
    for (name, step) in ways {
        let before = heard.load(Ordering::SeqCst);
        window = soon(window, step);
        let end = Instant::now() + Duration::from_secs(10);
        while heard.load(Ordering::SeqCst) == before {
            assert!(Instant::now() < end, "{name} told no other face");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    // A new face hears nothing, and waits for nothing either.
    window = soon(window, |w| drop(w.share(Arc::new(|| {}))));
    let join = move |w: &mut Terminals| {
        drop(Terminals::join(
            &hub,
            w.book.source.clone(),
            Arc::new(|| {}),
        ))
    };
    drop(soon(window, join));
}

/// A face that reads only the rows, as the window does for the chips it does not show.
fn hidden(program: &str) -> (Terminals, Key, Arc<std::sync::atomic::AtomicUsize>) {
    let heard = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut list = crate::mock::terminals(program);
    let ring = heard.clone();
    let face = list.share(Arc::new(move || {
        ring.fetch_add(1, Ordering::SeqCst);
    }));
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    drop(list);
    (face, key, heard)
}

#[test]
fn a_hidden_terminal_rings_for_each_change_of_its_row() {
    let (face, key, heard) = hidden(
        "printf 'a'; sleep 0.3; printf '\\033]2;first\\007'; sleep 0.3; \
         printf '\\033]2;second\\007'; sleep 0.3; exit 3",
    );
    let mut titles = Vec::new();
    let mut last = 0;
    loop {
        let end = Instant::now() + Duration::from_secs(5);
        while heard.load(Ordering::SeqCst) == last {
            assert!(Instant::now() < end, "no ring after {titles:?}");
            std::thread::sleep(Duration::from_millis(5));
        }
        last = heard.load(Ordering::SeqCst);
        let row = face.rows("vm-1").into_iter().find(|r| r.id == key).unwrap();
        if titles.last() != Some(&row.title) {
            titles.push(row.title.clone());
        }
        if row.state == State::Ended(Some(3)) {
            break;
        }
    }
    assert!(titles.contains(&"first".to_owned()), "{titles:?}");
    assert!(titles.contains(&"second".to_owned()), "{titles:?}");
}

#[test]
fn a_hidden_terminal_full_of_output_rings_once() {
    let (face, key, heard) = hidden("exec yes");
    until(|| {
        face.rows("vm-1")
            .iter()
            .any(|r| r.id == key && r.state == State::Running)
    });
    let before = heard.load(Ordering::SeqCst);
    let end = Instant::now() + Duration::from_millis(500);
    while Instant::now() < end {
        face.rows("vm-1");
        std::thread::sleep(Duration::from_millis(16));
    }
    assert!(heard.load(Ordering::SeqCst) - before <= 1);
}

#[test]
fn the_folder_is_entered_as_the_login_account_and_a_missing_one_starts_at_home() {
    for user in [false, true] {
        let sandbox = Sandbox::new(
            "printf '\\033]0;title\\007'; if [ -f marker ]; then echo inside; elif [ -f login ]; then echo home; fi; exec cat",
        );
        if user {
            sandbox.accounts.lock().unwrap().extend(["ready dev\n"; 3]);
        }
        let name = "한 글 '$(exit 1)";
        let folder = sandbox.dir.path().join(name);
        std::fs::create_dir(&folder).unwrap();
        std::fs::write(folder.join("marker"), "").unwrap();
        let mut list = terminals(&sandbox);
        let key = list
            .open(&place(), Kind::Folder(folder.clone()), SIZE)
            .unwrap();
        until(|| text(&list, key).contains("inside"));
        assert_eq!(list.rows("vm-1")[0].title, name);
        assert!(!text(&list, key).contains("home"));
        list.close(key);
        for path in [folder.join("gone"), std::path::PathBuf::from("relative")] {
            let key = list.open(&place(), Kind::Folder(path), SIZE).unwrap();
            until(|| text(&list, key).lines().any(|line| line.trim() == "home"));
            assert_eq!(
                text(&list, key)
                    .matches(crate::words::Words::EN.t("term.folder_home"))
                    .count(),
                1
            );
            list.close(key);
        }
    }
}

fn local(
    list: &Terminals,
    mut command: std::process::Command,
) -> (
    Key,
    crate::commands::Stop,
    std::thread::JoinHandle<crate::commands::Exit>,
) {
    let (id, terminal) = list.command("example", SIZE).unwrap();
    command.env("LC_ALL", "C");
    let stop = crate::commands::Stop::default();
    let stopping = stop.clone();
    let worker = std::thread::spawn(move || terminal.run(Ok(command), stopping));
    (id, stop, worker)
}

fn program(body: &str) -> std::process::Command {
    let mut cmd = std::process::Command::new("/bin/sh");
    cmd.args(["-c", body, "fake-firecrab"]);
    cmd
}

#[test]
fn a_local_command_gets_a_tty_the_new_size_and_only_the_program_can_echo_the_answer() {
    let sandbox = Sandbox::new("exit 99");
    let mut list = terminals(&sandbox);
    let mut command = program(
        r#"
        test -t 0 && test -t 1 && test -t 2 && test -f here || exit 1
        stty size
        stty -echo
        printf 'Prompt: ' >/dev/tty
        IFS= read -r reply
        [ "$reply" = "private-test-input" ] || exit 2
        stty size
        printf '%s\n' "$1"
    "#,
    );
    std::fs::write(sandbox.dir.path().join("here"), "").unwrap();
    command
        .current_dir(sandbox.dir.path())
        .arg("한 글 '$(exit 1) 👍");
    let (id, _, worker) = local(&list, command);
    until(|| text(&list, id).contains("Prompt:"));
    assert!(text(&list, id).contains("24 80"));
    assert_eq!(list.open_count(), 1);
    assert!(list.sandboxes().is_empty());
    assert!(
        list.share(Arc::new(|| {}))
            .command("example", SIZE)
            .is_err()
    );
    list.sandbox_off("vm-1");
    list.resize(id, Size { rows: 30, cols: 90 });
    list.paste(id, "private-test-input\n");
    until(|| worker.is_finished());
    assert_eq!(worker.join().unwrap(), crate::commands::Exit::Code(0));
    assert!(!text(&list, id).contains("private-test-input"));
    assert!(text(&list, id).contains("30 90"));
    assert!(text(&list, id).contains("한 글 '$(exit 1) 👍"));
    assert_eq!(list.open_count(), 0);
}

#[test]
fn an_immediate_command_keeps_the_last_picture_and_255_is_a_real_exit_code() {
    let list = terminals(&Sandbox::new("exit 99"));
    for code in [0, 3, 255] {
        let (id, _, worker) = local(&list, program(&format!("printf 'last line'; exit {code}")));
        until(|| worker.is_finished());
        assert_eq!(worker.join().unwrap(), crate::commands::Exit::Code(code));
        assert_eq!(list.row(id).unwrap().state, State::Ended(Some(code)));
        assert!(text(&list, id).contains("last line"));
    }
    assert_eq!(list.list().len(), 1);
}

#[test]
fn a_missing_local_program_reports_a_start_failure_without_its_arguments() {
    let sandbox = Sandbox::new("exit 99");
    let list = terminals(&sandbox);
    let mut command = std::process::Command::new(sandbox.dir.path().join("missing"));
    command.arg("private-argument");
    let (id, _, worker) = local(&list, command);
    until(|| worker.is_finished());
    let crate::commands::Exit::NotStarted(reason) = worker.join().unwrap() else {
        panic!()
    };
    assert!(!reason.is_empty() && !reason.contains("private-argument"));
    assert!(!list.row(id).unwrap().state.open());
}

#[test]
fn stopping_a_command_that_exits_on_hangup_does_not_wait_for_the_grace_period() {
    let list = terminals(&Sandbox::new("exit 99"));
    let (id, stop, worker) = local(
        &list,
        program("trap 'exit 0' HUP; echo ready; read -r line"),
    );
    until(|| text(&list, id).contains("ready"));
    let started = Instant::now();
    stop.ask();
    until(|| worker.is_finished());
    assert_eq!(worker.join().unwrap(), crate::commands::Exit::Stopped);
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[test]
fn stopping_a_local_command_hangs_up_then_kills_the_group_even_if_it_ignores_hangup() {
    let sandbox = Sandbox::new("exit 99");
    let list = terminals(&sandbox);
    let mut command = program(
        r#"
        trap 'echo yes > hup' HUP
        (trap '' HUP; exec sleep 60) &
        echo "$! $$" > pids
        echo ready
        while :; do wait; done
    "#,
    );
    command.current_dir(sandbox.dir.path());
    let (id, stop, worker) = local(&list, command);
    until(|| text(&list, id).contains("ready"));
    let pids = sandbox
        .get("pids")
        .split_whitespace()
        .map(|s| s.parse::<i32>().unwrap())
        .collect::<Vec<_>>();
    let started = Instant::now();
    stop.ask();
    until(|| worker.is_finished());
    assert_eq!(worker.join().unwrap(), crate::commands::Exit::Stopped);
    assert!(started.elapsed() >= Duration::from_secs(3));
    assert_eq!(sandbox.get("hup").trim(), "yes");
    until(|| pids.iter().all(|&pid| !alive(pid)));
}

#[test]
fn a_hundred_megabytes_on_the_local_terminal_still_end_in_the_last_line() {
    let list = terminals(&Sandbox::new("exit 99"));
    let (id, _, worker) = local(
        &list,
        program(
            r"dd if=/dev/zero bs=1048576 count=100 2>/dev/null | tr '\000' x; printf '\r\nall done'",
        ),
    );
    let end = Instant::now() + Duration::from_secs(90);
    while !worker.is_finished() {
        assert!(Instant::now() < end);
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(worker.join().unwrap(), crate::commands::Exit::Code(0));
    assert!(text(&list, id).contains("all done"));
    assert_eq!(list.frame(id, 0).unwrap().history, HISTORY);
}

#[test]
fn stopping_reaches_a_silent_child_after_its_leader_exits() {
    let sandbox = Sandbox::new("exit 99");
    let list = terminals(&sandbox);
    let mut command = program(
        r#"
        trap 'exit 0' HUP
        (trap '' HUP; echo ready; exec sleep 60) &
        echo "$!" > pid
        wait
    "#,
    );
    command.current_dir(sandbox.dir.path());
    let (id, stop, worker) = local(&list, command);
    until(|| text(&list, id).contains("ready") && !sandbox.get("pid").is_empty());
    let pid = sandbox.get("pid").trim().parse::<i32>().unwrap();
    let started = Instant::now();
    stop.ask();
    until(|| worker.is_finished());
    assert_eq!(worker.join().unwrap(), crate::commands::Exit::Stopped);
    assert!(started.elapsed() >= Duration::from_secs(3));
    until(|| !alive(pid));
}

#[test]
fn a_rename_changes_an_open_shell_title_in_both_views_without_replacing_the_session() {
    let sandbox = Sandbox::new("echo ready; head -c 1 > /dev/null; exit 0");
    let mut list = terminals(&sandbox);
    let other = list.share(Arc::new(|| {}));
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("ready"));
    let rename = crate::mock::vm("vm-1", "work", "ubuntu", crate::host::VmState::Running);
    list.rename(&[rename]);
    for view in [&list, &other] {
        let row = &view.rows("vm-1")[0];
        assert_eq!(row.id, key);
        assert_eq!(row.title, "dev@work");
    }
    list.text(key, "q");
    assert_eq!(wait(&list, key, |_| false), None);
}

#[test]
fn a_rename_updates_the_bash_title_and_keeps_the_current_directory() {
    let sandbox = Sandbox::new(
        r#"printf '\033]2;dev@spike: ~/code\007'; echo ready; head -c 1 >/dev/null; exit 0"#,
    );
    let mut list = terminals(&sandbox);
    let other = list.share(Arc::new(|| {}));
    let key = list.open(&place(), Kind::Shell, SIZE).unwrap();
    until(|| text(&list, key).contains("ready"));
    assert_eq!(list.rows("vm-1")[0].title, "dev@spike: ~/code");
    for name in ["work", "again", "spike"] {
        list.rename(&[crate::mock::vm(
            "vm-1",
            name,
            "ubuntu",
            crate::host::VmState::Running,
        )]);
        for view in [&list, &other] {
            let row = &view.rows("vm-1")[0];
            assert_eq!(row.id, key);
            assert_eq!(row.title, format!("dev@{name}: ~/code"));
        }
    }
    list.text(key, "q");
    assert_eq!(wait(&list, key, |_| false), None);
}
