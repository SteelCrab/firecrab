use firecrab_desktop::ai::*;
use serde_json::{Value, json};
use std::io::{BufRead, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[test]
fn pipe_helper() {
    if std::env::var_os("FC_PIPE_HELPER").is_none() {
        return;
    }
    if std::env::var("FC_PIPE_HELPER").as_deref() == Ok("startup") {
        std::process::exit(255);
    }
    let live = std::env::var_os("FC_PIPE_LIVE");
    if let Some(path) = &live {
        std::fs::File::create_new(path).unwrap();
    }
    println!("\nprofile\n\u{1e}FC1");
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let v: Value = serde_json::from_str(&line).unwrap();
        match v["method"].as_str() {
            Some("initialize") => println!("{}", json!({"id":1,"result":{}})),
            Some("thread/start" | "thread/resume") => {
                println!("{}", json!({"id":2,"result":{"thread":{"id":"saved"}}}))
            }
            Some("turn/interrupt") => println!(
                "{}",
                json!({"method":"turn/completed","params":{"turn":{"id":"t","status":"interrupted"}}})
            ),
            Some("turn/start" | "turn/steer")
                if v["params"]["input"][0]["text"] == "added during startup" =>
            {
                println!(
                    "{}",
                    json!({"method":"turn/started","params":{"turn":{"id":"second"}}})
                );
                println!(
                    "{}",
                    json!({"method":"item/agentMessage/delta","params":{"turnId":"second","itemId":"second-text","delta":"delivered once"}})
                );
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"turn":{"id":"second","status":"completed"}}})
                );
            }
            Some("turn/start") => {
                println!(
                    "{}",
                    json!({"method":"turn/started","params":{"turn":{"id":"t"}}})
                );
                println!(
                    "{}",
                    json!({"id":21,"method":"item/commandExecution/requestApproval","params":{"turnId":"t","command":"ls"}})
                );
            }
            None if v["id"] == 21 => {
                println!(
                    "{}",
                    json!({"method":"item/agentMessage/delta","params":{"turnId":"t","itemId":"a","delta":"finished"}})
                );
                println!(
                    "{}",
                    json!({"method":"turn/completed","params":{"turn":{"id":"t","status":"completed"}}})
                );
            }
            _ => {}
        }
        std::io::stdout().flush().unwrap();
    }
    if let Some(path) = live {
        std::fs::remove_file(path).unwrap();
    }
}
#[test]
fn closing_the_wire_leaves_no_program_waiting_for_input() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("running");
    let child = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "connection::pipe_helper", "--nocapture"])
        .env("FC_PIPE_HELPER", "yes")
        .env("FC_PIPE_LIVE", &marker)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let wire = wire::Wire::child(child).unwrap();
    assert!(wire.send(&json!({"method":"initialize"})));
    let start = Instant::now();
    while !wire.marked() {
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 1);
    wire.close();
    while marker.exists() {
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
}

struct Mock(AtomicUsize);
impl Host for Mock {
    fn on(&self, _: &str) -> bool {
        true
    }
    fn rights(&self, _: &str) -> Rights {
        Rights::default()
    }
    fn save_rights(&self, _: &str, _: Rights) {}
    fn open(&self, _: &str, line: &str) -> std::io::Result<std::process::Child> {
        assert!(line.contains("codex app-server"));
        self.0.fetch_add(1, Ordering::Relaxed);
        Command::new(std::env::current_exe()?)
            .args(["--exact", "connection::pipe_helper", "--nocapture"])
            .env("FC_PIPE_HELPER", "yes")
            .env_remove("FC_PIPE_LIVE")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}
fn until(d: &mut Desk, check: impl Fn(&mut Desk) -> bool) {
    let start = Instant::now();
    let mut now = start;
    while !check(d) {
        now += Duration::from_millis(20);
        d.frame(now);
        assert!(
            start.elapsed() < Duration::from_secs(12),
            "desk did not reach the expected state"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}
#[test]
fn two_faces_share_one_program_and_the_second_follows_the_first() {
    let root = std::env::temp_dir().join(format!("fc-desk-{}", ChatId::new().unwrap()));
    let host = Arc::new(Mock(AtomicUsize::new(0)));
    let mut first = Desk::connect(host.clone(), root.clone(), "window");
    first.start("dev", NewChat::new(Provider::Codex, "check"));
    let id = first.chats("dev")[0].chat.clone();
    until(&mut first, |d| d.waiting() == 1);
    let mut other = Desk::connect(host.clone(), root.clone(), "terminal");
    until(&mut other, |d| !d.chats("dev").is_empty());
    other.open("dev", &id);
    until(&mut other, |d| d.shown(&id).is_some());
    assert_eq!(
        other.shown(&id).unwrap().following.as_deref(),
        Some("window")
    );
    other.say(&id, "ignored");
    other.answer(&id, "21", Choice::Once);
    assert_eq!(host.0.load(Ordering::Relaxed), 1);
    first.answer(&id, "21", Choice::No);
    until(&mut first, |d| {
        d.chats("dev")[0].phase == Phase::Ended(EndOf::Done)
    });
    until(&mut other, |d| d.chats("dev")[0].last == "finished");
    drop(first);
    until(&mut other, |d| d.shown(&id).unwrap().following.is_none());
    assert_eq!(other.shown(&id).unwrap().session.as_deref(), Some("saved"));
    drop(other);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_device_link_must_be_a_provider_https_origin() {
    for good in [
        "https://auth.openai.com/device",
        "https://chatgpt.com/activate",
    ] {
        assert!(setup::login_url(good));
    }
    for bad in [
        "http://chatgpt.com",
        "https://openai.com.evil.test",
        "https://evil.test@openai.com",
        "https://notopenai.com",
        "https://.openai.com",
        "https://openai.com\\evil.test",
        "https://openai.com:1234/",
    ] {
        assert!(!setup::login_url(bad));
    }
    assert!(versions::supported(Provider::Claude, "2.1.359"));
    assert!(!versions::supported(Provider::Claude, "2.1.35"));
    assert!(
        setup::prepare(Provider::Codex)
            .unwrap()
            .contains(versions::CODEX)
    );
    assert!(
        setup::prepare(Provider::Claude)
            .unwrap()
            .contains(versions::CLAUDE)
    );
}

#[test]
fn the_next_turn_reopens_codex_if_its_startup_rules_have_changed() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Mock(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host.clone(), root.path().to_owned(), "window");
    desk.set_rights("dev", Preset::All.rights());
    desk.start("dev", NewChat::new(Provider::Codex, "first"));
    let id = desk.chats("dev")[0].chat.clone();
    until(&mut desk, |d| {
        d.chats("dev")[0].phase == Phase::Ended(EndOf::Done)
    });
    desk.set_rights("dev", Preset::Ask.rights());
    desk.say(&id, "second");
    until(&mut desk, |d| d.waiting() == 1);
    assert_eq!(host.0.load(Ordering::Relaxed), 2);
    assert_eq!(desk.shown(&id).unwrap().session.as_deref(), Some("saved"));
    desk.answer(&id, "21", Choice::No);
    until(&mut desk, |d| {
        d.chats("dev")[0].phase == Phase::Ended(EndOf::Done)
    });
}

#[test]
fn preparation_helper() {
    let Some(gate) = std::env::var_os("FC_PREPARATION_HELPER") else {
        return;
    };
    println!("\n\u{1e}FC1");
    println!(r#""check""#);
    if !gate.is_empty() && std::path::Path::new(&gate).join("waiting").exists() {
        println!(r#""waiting""#);
        let _ = std::io::stdin().lock().lines().next();
        return;
    }
    println!(r#""packages""#);
    let mut lines = std::io::stdin().lock().lines();
    assert_eq!(lines.next().unwrap().unwrap(), r#""start""#);
    if !gate.is_empty() {
        let gate = std::path::PathBuf::from(gate);
        std::fs::write(gate.join("started"), "").unwrap();
        let start = Instant::now();
        while !gate.join("finish").exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    println!(r#""packages-done""#);
    if lines.next().transpose().unwrap().as_deref() != Some(r#""continue""#) {
        return;
    }
    println!(r#""download""#);
    std::process::exit(1);
}

struct Setup(std::path::PathBuf);
impl Host for Setup {
    fn on(&self, _: &str) -> bool {
        true
    }
    fn rights(&self, _: &str) -> Rights {
        Rights::default()
    }
    fn save_rights(&self, _: &str, _: Rights) {}
    fn open(&self, _: &str, line: &str) -> std::io::Result<std::process::Child> {
        assert!(line.contains("codex.sh"));
        Command::new(std::env::current_exe()?)
            .args(["--exact", "connection::preparation_helper", "--nocapture"])
            .env("FC_PREPARATION_HELPER", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}

#[test]
fn a_failed_install_marks_the_download_and_leaves_the_check_complete() {
    let root = tempfile::tempdir().unwrap();
    let mut desk = Desk::connect(
        Arc::new(Setup(Default::default())),
        root.path().to_owned(),
        "window",
    );
    desk.prepare("dev", Provider::Codex);
    let mut steps = vec![];
    let start = Instant::now();
    let mut now = start;
    loop {
        desk.frame(now);
        let notices = desk.news();
        let ended = notices
            .iter()
            .any(|n| matches!(n, News::Problem(_) | News::Program(_)));
        for n in notices {
            if let News::Prepared { step, .. } = n {
                steps.push((step.id, step.state));
            }
        }
        if ended {
            break;
        }
        now += Duration::from_millis(20);
        assert!(start.elapsed() < Duration::from_secs(12));
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        steps,
        [
            ("check".into(), StepState::Running),
            ("check".into(), StepState::Done),
            ("download".into(), StepState::Running),
            ("download".into(), StepState::Failed),
        ]
    );
}

#[test]
fn cancelling_the_install_waits_for_packages_and_skips_the_download() {
    let root = tempfile::tempdir().unwrap();
    let gate = root.path().to_owned();
    let mut desk = Desk::connect(Arc::new(Setup(gate.clone())), gate.clone(), "window");
    desk.prepare("dev", Provider::Codex);
    until(&mut desk, |_| gate.join("started").exists());
    desk.stop_setup("dev");
    std::fs::write(gate.join("finish"), "").unwrap();
    let start = Instant::now();
    let mut now = start;
    loop {
        desk.frame(now);
        for n in desk.news() {
            if let News::Prepared { step, .. } = n {
                assert_eq!(step.id, "check");
                if step.state == StepState::Unknown {
                    return;
                }
                assert_eq!(step.state, StepState::Running);
            }
        }
        assert!(start.elapsed() < Duration::from_secs(12));
        now += Duration::from_millis(20);
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_storage_error_in_one_sandbox_does_not_break_another_chat() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Mock(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host.clone(), root.path().to_owned(), "window");
    desk.start("..", NewChat::new(Provider::Codex, "bad"));
    until(&mut desk, |d| !d.chats("..")[0].phase.running());
    assert_ne!(desk.chats("..")[0].phase, Phase::Ended(EndOf::Lost));
    assert_eq!(host.0.load(Ordering::Relaxed), 0);
    desk.start("dev", NewChat::new(Provider::Codex, "good"));
    until(&mut desk, |d| {
        d.waiting() == 1 || !d.chats("dev")[0].phase.running()
    });
    assert_eq!(desk.waiting(), 1);
    assert_eq!(host.0.load(Ordering::Relaxed), 1);
}

#[test]
fn tightening_any_row_restarts_a_running_codex_turn_and_loosening_does_not() {
    for row in Reach::ALL {
        let root = tempfile::tempdir().unwrap();
        let host = Arc::new(Mock(AtomicUsize::new(0)));
        let mut desk = Desk::connect(host.clone(), root.path().to_owned(), "window");
        desk.start("dev", NewChat::new(Provider::Codex, "first"));
        let id = desk.chats("dev")[0].chat.clone();
        until(&mut desk, |d| d.waiting() == 1);
        let mut rights = Rights::default();
        rights[Reach::Screen] = Rule::Allow;
        desk.set_rights("dev", rights);
        assert_eq!(desk.waiting(), 1);
        rights[row] = Rule::Block;
        desk.set_rights("dev", rights);
        assert!(
            desk.shown(&id)
                .unwrap()
                .items
                .iter()
                .any(|i| matches!(i, Item::Note(_))),
            "{row:?}"
        );
        until(&mut desk, |d| {
            host.0.load(Ordering::Relaxed) == 2
                && (d.waiting() == 1 || d.chats("dev")[0].phase == Phase::Ended(EndOf::Done))
        });
        assert_eq!(desk.shown(&id).unwrap().session.as_deref(), Some("saved"));
        assert_eq!(desk.waiting(), usize::from(row != Reach::Command));
    }
}

#[test]
fn the_catalog_follows_new_renamed_and_removed_chats_without_opening_them() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path()).unwrap();
    let mut desk = Desk::connect(
        Arc::new(Mock(AtomicUsize::new(0))),
        root.path().to_owned(),
        "window",
    );
    let h = Head::new(
        "dev",
        ChatId::new().unwrap(),
        &NewChat::new(Provider::Codex, "first"),
        std::time::SystemTime::UNIX_EPOCH,
    );
    let mut held = store.lock("dev", &h.chat, "terminal").unwrap().unwrap();
    held.save(&h, &Shown::default()).unwrap();
    until(&mut desk, |d| d.chats("dev").len() == 1);
    held.rename("new title").unwrap();
    until(&mut desk, |d| !d.find("new title", 1).is_empty());
    held.forget().unwrap();
    until(&mut desk, |d| {
        d.chats("dev").is_empty() && d.find("new title", 1).is_empty()
    });
}

#[test]
fn a_temporarily_unwritable_transcript_does_not_stop_the_turn() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Mock(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host, root.path().to_owned(), "window");
    desk.start("dev", NewChat::new(Provider::Codex, "first"));
    until(&mut desk, |d| d.waiting() == 1);
    let id = desk.chats("dev")[0].chat.clone();
    let file = root.path().join(format!("ai/dev/{id}.jsonl"));
    let before = file.with_extension("saved");
    std::fs::rename(&file, &before).unwrap();
    std::fs::create_dir(&file).unwrap();
    desk.rename(&id, "one");
    let start = Instant::now();
    while !desk
        .news()
        .iter()
        .any(|n| matches!(n, News::Problem("ai.storage")))
    {
        desk.frame(Instant::now());
        assert!(start.elapsed() < Duration::from_secs(4));
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(desk.shown(&id).unwrap().phase, Phase::Asking);
    assert!(desk.shown(&id).unwrap().unsaved);
    std::fs::remove_dir(&file).unwrap();
    std::fs::rename(&before, &file).unwrap();
    desk.answer(&id, "21", Choice::Once);
    until(&mut desk, |d| {
        d.chats("dev")[0].phase == Phase::Ended(EndOf::Done) && !d.shown(&id).unwrap().unsaved
    });
}

struct Starting(AtomicUsize);

#[test]
fn a_message_added_before_the_marker_reaches_the_program_once() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Starting(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host, root.path().to_owned(), "window");
    desk.start("dev", NewChat::new(Provider::Codex, "first"));
    let id = desk.chats("dev")[0].chat.clone();
    desk.say(&id, "added during startup");
    desk.add(&id, 0);
    until(&mut desk, |d| {
        d.waiting() == 1 || !d.chats("dev")[0].phase.running()
    });
    desk.answer(&id, "21", Choice::Once);
    until(&mut desk, |d| !d.chats("dev")[0].phase.running());
    assert_eq!(
        desk.shown(&id)
            .unwrap()
            .items
            .iter()
            .filter(|item| matches!(item,Item::Agent(s) if s.text=="delivered once"))
            .count(),
        1
    );
}
impl Host for Starting {
    fn on(&self, _: &str) -> bool {
        true
    }
    fn rights(&self, _: &str) -> Rights {
        Rights::default()
    }
    fn save_rights(&self, _: &str, _: Rights) {}
    fn open(&self, vm: &str, line: &str) -> std::io::Result<std::process::Child> {
        match self.0.fetch_add(1, Ordering::Relaxed) {
            0 => Err(std::io::ErrorKind::WouldBlock.into()),
            1 => Command::new(std::env::current_exe()?)
                .args(["--exact", "connection::pipe_helper", "--nocapture"])
                .env("FC_PIPE_HELPER", "startup")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn(),
            _ => Mock(AtomicUsize::new(0)).open(vm, line),
        }
    }
}

#[test]
fn the_first_message_waits_for_ssh_to_be_ready() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Starting(AtomicUsize::new(0)));
    let mut d = Desk::connect(host.clone(), root.path().to_owned(), "window");
    d.start("dev", NewChat::new(Provider::Codex, "first"));
    let id = d.chats("dev")[0].chat.clone();
    until(&mut d, |d| {
        d.waiting() == 1 || !d.chats("dev")[0].phase.running()
    });
    assert_eq!(d.waiting(), 1);
    assert_eq!(host.0.load(Ordering::Relaxed), 3);
    assert!(
        d.shown(&id)
            .unwrap()
            .items
            .iter()
            .any(|i| matches!(i,Item::Person(s) if s.text=="first"))
    );
    d.power("dev", false);
    assert!(d.shown(&id).unwrap().items.contains(&Item::Note(Note::Off)));
}

#[test]
fn an_unopened_chat_can_be_renamed_and_forgotten() {
    let root = tempfile::tempdir().unwrap();
    let store = Store::new(root.path()).unwrap();
    let h = Head::new(
        "dev",
        ChatId::new().unwrap(),
        &NewChat::new(Provider::Codex, "first"),
        std::time::SystemTime::UNIX_EPOCH,
    );
    let mut held = store.lock("dev", &h.chat, "terminal").unwrap().unwrap();
    held.save(&h, &Shown::default()).unwrap();
    drop(held);
    let mut d = Desk::connect(
        Arc::new(Mock(AtomicUsize::new(0))),
        root.path().to_owned(),
        "window",
    );
    until(&mut d, |d| !d.chats("dev").is_empty());
    assert!(d.shown(&h.chat).is_none());
    d.rename(&h.chat, "a new title");
    until(&mut d, |d| d.chats("dev")[0].title == "a new title");
    assert!(d.shown(&h.chat).is_none());
    d.forget(&h.chat);
    until(&mut d, |d| d.chats("dev").is_empty());
    assert!(store.index().unwrap().heads().next().is_none());
}

struct Accounts(AtomicUsize);
impl Host for Accounts {
    fn on(&self, _: &str) -> bool {
        true
    }
    fn rights(&self, _: &str) -> Rights {
        Rights::default()
    }
    fn save_rights(&self, _: &str, _: Rights) {}
    fn open(&self, vm: &str, line: &str) -> std::io::Result<std::process::Child> {
        let mode = if line.contains("auth status") {
            self.0.fetch_add(1, Ordering::Relaxed);
            if line.contains("account/read") {
                "status-eof"
            } else {
                "status"
            }
        } else if line.contains("logout") {
            "logout"
        } else if line.contains("codex app-server") {
            match vm {
                "retry" if self.0.load(Ordering::Relaxed) == 1 => "no-answer",
                "retry" => "unsigned",
                _ => vm,
            }
        } else {
            return Err(std::io::ErrorKind::Unsupported.into());
        };
        Command::new(std::env::current_exe()?)
            .args(["--exact", "connection::account_helper", "--nocapture"])
            .env("FC_ACCOUNT_HELPER", mode)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
    }
}
#[test]
fn account_helper() {
    let Ok(mode) = std::env::var("FC_ACCOUNT_HELPER") else {
        return;
    };
    println!("\n\u{1e}FC1");
    if mode.starts_with("status") {
        println!(
            "{}",
            json!({"program":"codex","path":"/bin/codex","version":versions::CODEX})
        );
        println!(
            "{}",
            json!({"program":"claude","path":"/bin/claude","version":versions::CLAUDE})
        );
        println!("{}", json!({"loggedIn":true}));
    } else if mode != "logout" {
        loop {
            let mut line = String::new();
            if std::io::stdin().read_line(&mut line).unwrap() == 0 {
                break;
            }
            let v: Value = serde_json::from_str(&line).unwrap();
            if mode == "exit" {
                std::process::exit(7);
            }
            if mode == "lost" {
                std::process::exit(255);
            }
            if v["id"] == 1 {
                println!("{}", json!({"id":1,"result":{}}));
            }
            if v["method"] == "account/read" {
                assert_eq!(v["id"], 2);
                assert_eq!(v["params"]["refreshToken"], false);
                if mode == "no-answer" {
                    break;
                }
                // End of input cancels a reply that is still being prepared.
                let (send, end) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let mut input = String::new();
                    let _ = std::io::stdin().read_line(&mut input);
                    let _ = send.send(());
                });
                let delay = if mode == "slow" { 8250 } else { 35 };
                if end.recv_timeout(Duration::from_millis(delay)).is_ok() {
                    break;
                }
                let account = if mode == "unsigned" || mode == "slow" {
                    Value::Null
                } else {
                    json!({"type":"chatgpt","email":"me@example.com"})
                };
                println!(
                    "{}",
                    json!({"id":2,"result":{"account":account,"requiresOpenaiAuth":true}})
                );
                break;
            }
            if v["method"] == "account/login/start" && v["params"]["type"] == "chatgptDeviceCode" {
                if mode == "deny" {
                    println!("{}", json!({"id":2,"error":{"message":"refused"}}));
                } else {
                    println!(
                        "{}",
                        json!({"id":2,"result":{"loginId":"fixture","verificationUrl":"https://auth.openai.com/device","userCode":"ABCD-1234"}})
                    );
                    println!(
                        "{}",
                        json!({"method":"account/login/completed","params":{"loginId":"fixture","success":true}})
                    );
                }
                break;
            }
        }
    }
}

#[test]
fn closing_input_drops_the_account_answer_in_the_test_program() {
    let host = Accounts(AtomicUsize::new(0));
    let mut child = host.open("signed", "codex app-server").unwrap();
    let mut input = child.stdin.take().unwrap();
    writeln!(input, "{}", json!({"id":1,"method":"initialize"})).unwrap();
    writeln!(input, "{}", json!({"method":"initialized"})).unwrap();
    writeln!(
        input,
        "{}",
        json!({"id":2,"method":"account/read","params":{"refreshToken":false}})
    )
    .unwrap();
    drop(input);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let replies = output
        .stdout
        .split(|&c| c == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .filter_map(|v| v["id"].as_u64())
        .collect::<Vec<_>>();
    assert_eq!(replies, [1]);
}

#[test]
fn a_signed_in_program_can_reply_before_its_input_closes() {
    let root = tempfile::tempdir().unwrap();
    let mut desk = Desk::connect(
        Arc::new(Accounts(AtomicUsize::new(0))),
        root.path().to_owned(),
        "window",
    );
    let now = Instant::now();
    for vm in ["signed", "unsigned", "no-answer"] {
        desk.agents(vm);
    }
    for i in 0..600 {
        desk.frame(now + Duration::from_millis(20 * i));
        let results = ["signed", "unsigned", "no-answer"].map(|vm| desk.agents(vm));
        if let [
            View::Ready(signed),
            View::Ready(unsigned),
            View::Ready(unknown),
        ] = results
        {
            assert!(matches!(signed[0].state, Availability::Ready(_)));
            assert!(signed[0].email.as_deref() == Some("me@example.com"));
            assert!(matches!(unsigned[0].state, Availability::NoLogin));
            assert_eq!(
                view::agent(&unknown[0], firecrab_desktop::words::Words::EN).0,
                "Could not check"
            );
            let words = firecrab_desktop::words::Words::KO;
            assert_eq!(view::agent(&unknown[0], words).0, "확인하지 못했습니다");
            assert_eq!(view::offline(&unknown[0], words), "꺼짐");
            assert_eq!(words.t(AGENT_RETRY), "다시 시도");
            assert!(desk.refresh_agents("no-answer").is_empty());
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("The account check never finished");
}

#[test]
fn a_slow_account_reply_can_arrive_after_eight_seconds() {
    let root = tempfile::tempdir().unwrap();
    let mut desk = Desk::connect(
        Arc::new(Accounts(AtomicUsize::new(0))),
        root.path().into(),
        "window",
    );
    assert!(matches!(desk.agents("slow"), View::Loading));
    until(&mut desk, |d| match d.agents("slow") {
        View::Loading => false,
        View::Ready(rows) => {
            assert_eq!(rows[0].state, Availability::NoLogin);
            true
        }
        _ => panic!("lost the installed program"),
    });
}

#[test]
fn an_unchecked_program_replaces_a_missing_row_and_refresh_checks_again() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host.clone(), root.path().into(), "window");
    desk.apply(Msg::Agents {
        vm: "retry".into(),
        agents: vec![Agent {
            provider: Provider::Codex,
            known: std::time::UNIX_EPOCH,
            state: Availability::Missing,
            path: None,
            email: None,
        }],
    });
    desk.refresh_agents("retry");
    until(
        &mut desk,
        |d| matches!(d.agents("retry"), View::Ready(rows) if rows.len() > 1),
    );
    let View::Ready(rows) = desk.agents("retry") else {
        panic!()
    };
    assert_eq!(rows[0].state, Availability::Unchecked);
    assert_eq!(rows[0].path.as_deref(), Some("/bin/codex"));
    desk.refresh_agents("retry");
    assert!(matches!(desk.agents("retry"), View::Loading));
    until(
        &mut desk,
        |d| matches!(d.agents("retry"), View::Ready(rows) if rows[0].state == Availability::NoLogin),
    );
    assert_eq!(host.0.load(Ordering::Relaxed), 2);
}

#[test]
fn the_install_does_not_flash_missing_while_checking_the_program_again() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host, root.path().to_owned(), "window");
    desk.apply(Msg::Agents {
        vm: "dev".into(),
        agents: vec![Agent {
            provider: Provider::Codex,
            known: std::time::SystemTime::UNIX_EPOCH,
            state: Availability::Missing,
            path: None,
            email: None,
        }],
    });
    let mut step = Step::new("install", What::Setup(SetupPhase::Install));
    step.state = StepState::Done;
    desk.apply(Msg::Notice(Box::new(News::Prepared {
        vm: "dev".into(),
        provider: Provider::Codex,
        step,
    })));
    expect_installed_codex(&mut desk);
}

fn expect_installed_codex(desk: &mut Desk) {
    assert!(matches!(desk.agents("dev"), View::Loading));
    let start = Instant::now();
    for i in 1..600 {
        desk.frame(start + Duration::from_millis(i * 20));
        if let View::Ready(rows) = desk.agents("dev") {
            assert!(matches!(rows[0].state, Availability::Ready(_)));
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("Install did not refresh availability");
}

#[test]
fn a_check_started_before_installation_cannot_replace_the_new_result() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host, root.path().to_owned(), "window");
    assert!(matches!(desk.agents("dev"), View::Loading));
    let mut step = Step::new("install", What::Setup(SetupPhase::Install));
    step.state = StepState::Done;
    desk.apply(Msg::Notice(Box::new(News::Prepared {
        vm: "dev".into(),
        provider: Provider::Codex,
        step,
    })));
    desk.apply(Msg::Agents {
        vm: "dev".into(),
        agents: vec![Agent {
            provider: Provider::Codex,
            known: std::time::SystemTime::UNIX_EPOCH,
            path: None,
            email: None,
            state: Availability::Missing,
        }],
    });
    expect_installed_codex(&mut desk);
}

#[test]
fn an_unknown_off_sandbox_never_waits_for_a_connection() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut desk = Desk::connect(host.clone(), root.path().to_owned(), "window");
    desk.power("dev", false);
    assert!(matches!(desk.agents("dev"), View::Off));
    assert_eq!(firecrab_desktop::words::Words::EN.t(AGENT_OFF), "Off");
    assert_eq!(firecrab_desktop::words::Words::KO.t(AGENT_OFF), "꺼짐");
    assert_eq!(host.0.load(Ordering::Relaxed), 0);
}

#[test]
fn both_signing_in_and_signing_out_check_the_program_again() {
    for (vm, signed) in [("allow", true), ("unsigned", false)] {
        let root = tempfile::tempdir().unwrap();
        let host = Arc::new(Accounts(AtomicUsize::new(0)));
        let mut desk = Desk::connect(host.clone(), root.path().to_owned(), "window");
        desk.apply(Msg::Agents {
            vm: vm.into(),
            agents: vec![Agent {
                provider: Provider::Codex,
                path: None,
                email: None,
                known: std::time::SystemTime::UNIX_EPOCH,
                state: if signed {
                    Availability::NoLogin
                } else {
                    Availability::Ready("older".into())
                },
            }],
        });
        if signed {
            desk.login(vm, Provider::Codex);
        } else {
            desk.logout(vm, Provider::Codex);
        }
        let start = Instant::now();
        for i in 1..600 {
            desk.frame(start + Duration::from_millis(i * 20));
            if let View::Ready(rows) = desk.agents(vm)
                && rows[0].known != std::time::SystemTime::UNIX_EPOCH
            {
                assert_eq!(matches!(rows[0].state, Availability::Ready(_)), signed);
                assert_eq!(host.0.load(Ordering::Relaxed), 1);
                break;
            }
            assert!(i < 599);
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}

#[test]
fn a_terminal_login_is_polled_until_the_program_reports_success() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut d = Desk::connect(host.clone(), root.path().to_owned(), "window");
    let now = Instant::now();
    d.frame(now);
    assert!(
        matches!(d.login("dev",Provider::Claude).as_slice(),[News::Terminal{command,..}] if command=="claude auth login")
    );
    d.frame(now + Duration::from_secs(2));
    assert_eq!(host.0.load(Ordering::Relaxed), 0);
    d.frame(now + Duration::from_secs(3));
    let mut login = false;
    for n in 1..120 {
        d.frame(now + Duration::from_secs(3) + Duration::from_millis(20 * n));
        login |= d
            .news()
            .iter()
            .any(|n| matches!(n,News::LoggedIn{vm,provider:Provider::Claude} if vm=="dev"));
        if login {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(login);
    assert_eq!(host.0.load(Ordering::Relaxed), 1);
    d.power("dev", false);
    assert!(
        matches!(d.agents("dev"),View::Ready(agents) if agents.iter().any(|a|a.provider==Provider::Claude && matches!(a.state,Availability::Ready(_))))
    );
}

#[test]
fn the_package_transaction_uses_the_shared_detached_runner_and_waits_for_its_result() {
    for provider in [Provider::Claude, Provider::Codex] {
        let line = setup::prepare(provider).unwrap();
        for expected in [
            "setsid sh",
            "DPkg::Lock::Timeout=120",
            "retry()",
            "jobs/",
            "result.new",
            "alive",
            "agent-",
            "packages-done",
        ] {
            assert!(line.contains(expected), "missing {expected}");
        }
        assert!(!line.contains("@family@"));
        assert!(!line.contains("@run@"));
        assert!(line.find("packages-done").unwrap() < line.find("curl -fsSL").unwrap());
    }
}

#[test]
fn alpine_preparation_protects_init_and_includes_claudes_runtime() {
    for p in [Provider::Claude, Provider::Codex] {
        let line = setup::prepare(p).unwrap();
        for word in [
            "firecrab_family=apt",
            "firecrab_family=apk",
            "firecrab_family=dnf",
            "firecrab_init_guard $firecrab_family",
            "firecrab_init_restore",
            "firecrab_init_check",
            "firecrab_apt_session",
        ] {
            assert!(line.contains(word));
        }
    }
    assert!(
        setup::prepare(Provider::Claude)
            .unwrap()
            .contains("libgcc libstdc++ ripgrep")
    );
    assert!(claude::program("x", false, None, None).contains("USE_BUILTIN_RIPGREP=0"));
}

#[test]
fn device_login_and_failure_name_the_sandbox_and_provider() {
    let root = tempfile::tempdir().unwrap();
    let mut d = Desk::connect(
        Arc::new(Accounts(AtomicUsize::new(0))),
        root.path().to_owned(),
        "window",
    );
    d.login("allow", Provider::Codex);
    d.login("deny", Provider::Codex);
    let start = Instant::now();
    let (mut allowed, mut linked, mut refused) = (false, false, false);
    while !allowed || !linked || !refused {
        d.frame(Instant::now());
        for n in d.news() {
            match n {
                News::Login {
                    vm,
                    provider: Provider::Codex,
                    url,
                    code,
                } => {
                    linked =
                        vm == "allow" && url == "https://auth.openai.com/device" && code.is_some()
                }
                News::LoginFailed {
                    vm,
                    provider: Provider::Codex,
                    reason,
                } => refused = vm == "deny" && reason == "refused",
                News::LoggedIn {
                    vm,
                    provider: Provider::Codex,
                } => allowed = vm == "allow",
                _ => {}
            }
        }
        assert!(start.elapsed() < Duration::from_secs(6));
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_terminal_login_stops_quietly_after_an_hour() {
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Accounts(AtomicUsize::new(0)));
    let mut d = Desk::connect(host.clone(), root.path().to_owned(), "window");
    let now = Instant::now();
    d.frame(now);
    d.login("dev", Provider::Claude);
    d.frame(now + Duration::from_secs(3600));
    let notices = d.news();
    assert!(
        notices
            .iter()
            .any(|n| matches!(n,News::LoginStopped{vm,provider:Provider::Claude} if vm == "dev"))
    );
    assert!(
        !notices
            .iter()
            .any(|n| matches!(n,News::LoginFailed{vm,provider:Provider::Claude,..} if vm=="dev"))
    );
    assert_eq!(host.0.load(Ordering::Relaxed), 0);
}

#[test]
fn each_logout_refreshes_the_status_inside_the_same_sandbox() {
    for provider in [Provider::Claude, Provider::Codex] {
        let root = tempfile::tempdir().unwrap();
        let host = Arc::new(Accounts(AtomicUsize::new(0)));
        let mut d = Desk::connect(host.clone(), root.path().to_owned(), "window");
        d.logout("dev", provider);
        until(&mut d, |_| host.0.load(Ordering::Relaxed) > 0);
    }
}

#[test]
fn an_exit_code_is_distinct_from_a_lost_ssh_connection() {
    for (vm, expected) in [("exit", Note::Exited(Some(7))), ("lost", Note::Lost)] {
        let root = tempfile::tempdir().unwrap();
        let mut d = Desk::connect(
            Arc::new(Accounts(AtomicUsize::new(0))),
            root.path().to_owned(),
            "window",
        );
        d.start(vm, NewChat::new(Provider::Codex, "first"));
        let id = d.chats(vm)[0].chat.clone();
        until(&mut d, |d| !d.chats(vm)[0].phase.running());
        assert!(d.shown(&id).unwrap().items.contains(&Item::Note(expected)));
    }
}

#[test]
fn only_alpine_overrides_claudes_bundled_search_program() {
    assert!(claude::program("session", false, None, None).contains("/etc/alpine-release"));
}

#[test]
fn input_during_startup_does_not_delay_the_first_request() {
    let provider = Provider::Codex;
    let root = tempfile::tempdir().unwrap();
    let host = Arc::new(Starting(AtomicUsize::new(0)));
    let mut d = Desk::connect(host, root.path().to_owned(), "window");
    d.start("dev", NewChat::new(provider, "first"));
    let id = d.chats("dev")[0].chat.clone();
    d.screens.point("dev", 30, 20);
    until(&mut d, |d| d.waiting() == 1);
    assert!(d.shown(&id).unwrap().waiting.is_empty());
}

#[cfg(unix)]
#[test]
fn a_contended_install_waits_for_the_owner_and_retries_a_lost_race() {
    let root = tempfile::tempdir().unwrap();
    let script = include_str!("../../src/ai/setup/packages.sh")
        .replace("@alpine@", "yes")
        .replace(
            "@life@",
            r#"
root=$PWD
working() { if [ ! -f seen ]; then touch seen; echo "working private"; return 0; fi; return 1; }
sleep() { :; }
mkdir jobs
"#,
        )
        .replace("@id@", "test")
        .replace(
            "@job@",
            r#"
mkdir jobs/test || exit 1
if [ -f raced ]; then echo 0 > jobs/test/result; echo started
else touch raced; echo "working private"; fi
"#,
        );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(format!(
            r#"set -eu
apk() {{ :; }}
exec <<'REPLIES'
"start"
"start"
"continue"
REPLIES
{script}"#
        ))
        .current_dir(root.path())
        .output()
        .unwrap();
    assert!(out.stderr.is_empty());
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        [
            r#""waiting""#,
            r#""packages""#,
            r#""waiting""#,
            r#""packages""#,
            r#""packages-done""#
        ]
    );
}

#[test]
fn a_waiting_install_can_be_cancelled_before_the_other_job_ends() {
    let root = tempfile::tempdir().unwrap();
    let gate = root.path().to_path_buf();
    std::fs::write(gate.join("waiting"), "").unwrap();
    let mut desk = Desk::connect(Arc::new(Setup(gate.clone())), gate, "window");
    desk.prepare("dev", Provider::Codex);
    until(&mut desk, |d| {
        d.news().iter().any(|n|matches!(n,
        News::Prepared{step,..} if step.what == What::Setup(SetupPhase::Waiting) && step.state==StepState::Running))
    });
    desk.cancel_setup("dev", Provider::Codex);
    until(&mut desk, |d| {
        d.news().iter().any(|n|matches!(n,
        News::Prepared{step,..} if step.what == What::Setup(SetupPhase::Waiting) && step.state==StepState::Unknown))
    });
    assert!(!desk.preparing("dev", Provider::Codex));
}
