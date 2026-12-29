use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::time::Duration;

use super::{EN, KO, form};
use firecrab_desktop::cli::Cli;
use firecrab_desktop::commands::{At, Exit, Output, Stop};
use firecrab_desktop::host::Host;
use firecrab_desktop::session::{Jobs, Session};

struct Script(PathBuf);

impl Script {
    fn new(body: &str) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "commands-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let script = Self(dir);
        script.write(body);
        script
    }

    fn write(&self, body: &str) {
        let file = self.0.join("firecrab");
        super::program::write_program(&file, format!("#!/bin/sh\n{body}\n"));
    }

    fn cli(&self) -> Cli {
        Cli::at(self.0.join("firecrab"))
    }

    fn output(&self) -> (Output, Exit) {
        let mut output = Output::default();
        let end = self
            .cli()
            .run(&form("vm list").line(), &Stop::default(), &mut |part| {
                output = part
            });
        (output, end.exit)
    }
}

impl Drop for Script {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_remote_run_refreshes_the_page_for_its_usual_destination() {
    let script = Script::new(
        r#"case "$*" in
  "vm list") printf 'ID\tNAME\n1\tlocal\n' ;;
  "vm list --host office") printf 'ID\tNAME\n2\toffice\n' ;;
  "vm stop --host office 2") exit 0 ;;
  "vm list --json") echo '[]' ;;
  *) exit 1 ;;
esac"#,
    );
    let mut session = Session::new(Arc::new(script.cli()), Jobs::Inline, EN);
    session.commands.catalog = Some(firecrab_desktop::mock::Mock::sample().catalog());
    let mut stop = form("vm stop");
    stop.set("--host", "office");
    stop.set("<VM>", "2");
    session.run(stop.line());
    assert!(
        session.commands.runs["vm stop"]
            .end
            .as_ref()
            .unwrap()
            .exit
            .success()
    );
    assert_eq!(
        session.commands.tables["vm list"].as_ref().unwrap().items[0]
            .choice
            .name,
        "local"
    );
}

#[test]
fn losing_the_output_reader_does_not_leave_the_command_behind() {
    use rustix::process::{Pid, WaitOptions, waitpid};
    let script = Script::new("echo $$; exec sleep 2");
    let mut pid = None;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        script
            .cli()
            .run(&form("vm list").line(), &Stop::default(), &mut |out| {
                pid = Pid::from_raw(out.text.trim().parse().unwrap());
                panic!("reader closed");
            })
    }));
    assert!(result.is_err());
    let pid = pid.unwrap();
    let reaped = matches!(
        waitpid(Some(pid), WaitOptions::NOHANG),
        Err(rustix::io::Errno::CHILD)
    );
    if !reaped {
        let _ = waitpid(Some(pid), WaitOptions::empty());
    }
    assert!(reaped);
}

#[test]
fn shutdown_waits_until_a_command_that_ignores_ctrl_c_has_been_reaped() {
    use rustix::process::{Pid, WaitOptions, waitpid};
    let script = Script::new("trap '' INT; echo $$; exec sleep 12");
    let (tx, rx) = channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |m| {
            let _ = tx.send(m);
        }),
        refresh: channel().0,
    };
    let mut session = Session::new(Arc::new(script.cli()), jobs, EN);
    session.run(form("vm list").line());
    let _ = session.apply(rx.recv_timeout(Duration::from_secs(5)).unwrap());
    let pid = Pid::from_raw(
        session.commands.runs["vm list"]
            .output
            .text
            .trim()
            .parse()
            .unwrap(),
    )
    .unwrap();
    session.shutdown();
    assert_eq!(
        waitpid(Some(pid), WaitOptions::NOHANG).unwrap_err(),
        rustix::io::Errno::CHILD
    );
    let _ = session.apply(rx.try_recv().unwrap());
    let end = session.commands.runs["vm list"].end.as_ref().unwrap();
    assert_eq!(end.exit, Exit::Stopped);
    assert!(end.elapsed < Duration::from_secs(12));
}

#[test]
fn ctrl_c_leaves_the_terminal_open_to_read_the_exit_code() {
    use std::os::unix::process::CommandExt;
    let script = Script::new("kill -INT 0");
    let file = script.0.join("open.command");
    let text = firecrab_desktop::terminal::script_with(
        &script.0.join("firecrab"),
        &[],
        None,
        "",
        true,
        EN,
    );
    fs::write(&file, text).unwrap();
    let out = std::process::Command::new("/bin/sh")
        .process_group(0)
        .arg(&file)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(130));
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains(&EN.terminal_end(130, false))
    );
}

#[test]
fn only_the_console_prints_how_to_leave_before_the_command_runs() {
    let script = Script::new("echo started");
    for words in [EN, KO] {
        for hold in [false, true] {
            for args in [["vm", "console", "dev"], ["shell", "dev", "console"]] {
                let file = script.0.join("open.command");
                let text = firecrab_desktop::terminal::script_with(
                    &script.0.join("firecrab"),
                    &args.map(Into::into),
                    None,
                    "",
                    hold,
                    words,
                );
                fs::write(&file, text).unwrap();
                let out = std::process::Command::new("/bin/sh")
                    .arg(&file)
                    .output()
                    .unwrap();
                let text = String::from_utf8(out.stdout).unwrap();
                if args[0] == "vm" {
                    let hint = if words == super::KO {
                        "나가려면 Ctrl+] 를 누르세요. 샌드박스는 계속 켜져 있습니다."
                    } else {
                        "Press Ctrl+] to leave. The sandbox stays on."
                    };
                    let warning = words.t("account.console");
                    assert!(
                        text.starts_with(&format!("\x1b[2m{warning}\x1b[0m\n{hint}\nstarted\n"))
                    );
                } else {
                    assert!(!text.contains(words.t("account.console")));
                    assert!(!text.contains("Ctrl+]"));
                }
            }
        }
    }
}

#[test]
fn a_sandbox_table_never_requests_the_environment() {
    let script = Script::new(
        r#"case "$*" in
  "vm list --host office --api https://test") printf 'ID\tNAME\tTEMPLATE\n1\tone two\tubuntu\n'; echo 'warning: old' >&2 ;;
  "folder list --json") echo '{"folders":[{"folder":"/one two","sandbox":"dev","text":"up to date","other":"secret"}]}' ;;
  *) echo 'SECRET=not-for-display';exit 7;;
esac"#,
    );
    let cli = script.cli();
    let at = At {
        host: "office".into(),
        api: "https://test".into(),
    };
    let table = cli.table("vm list", &at).unwrap();
    assert_eq!(table.items[0].choice.name, "one two");
    assert_eq!(table.warning, "warning: old");
    assert!(!format!("{table:?}").contains("SECRET"));
    let folders = cli.table("folder list", &at).unwrap();
    assert_eq!(folders.items[0].cells, ["/one two", "dev", "up to date"]);
    assert!(!format!("{folders:?}").contains("secret"));
}

#[test]
fn an_update_replaces_the_cached_help_without_a_restart() {
    let script = Script::new(
        r#"echo "$*" >> "$0.log"
case "$*" in
  --help) printf 'Usage: firecrab <COMMAND>\nCommands:\n  vm  Machines\n' ;;
  "vm --help") printf 'Usage: firecrab vm <COMMAND>\nCommands:\n  later  A new thing\n';;
  *) echo unreadable >&2; exit 7;;
esac"#,
    );
    let cli = script.cli();
    for _ in 0..2 {
        let c = cli.catalog().unwrap();
        assert_eq!(
            c.command("vm later").unwrap().error.as_deref(),
            Some("unreadable")
        );
    }
    assert_eq!(
        fs::read_to_string(script.0.join("firecrab.log"))
            .unwrap()
            .lines()
            .filter(|line| !matches!(*line, "shell --help" | "folder --help" | "--version"))
            .count(),
        3
    );
    script.write("echo unavailable >&2; exit 1");
    let file = fs::File::open(script.0.join("firecrab")).unwrap();
    file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1000))
        .unwrap();
    assert_eq!(cli.catalog().unwrap_err(), "unavailable");
}

#[test]
fn output_keeps_the_order_tabs_and_split_letters_but_not_colors_or_old_progress() {
    let script = Script::new(
        r#"test "$NO_COLOR" = 1 || exit 2
if read -r a; then exit 3; fi
printf 'first\n'
printf 'second\n' >&2
printf '\033[31m\355'
sleep 0.1
printf '\225\234\033[0m\tline\r\n'
printf '\033]0;title\00710%%\r2%%\r100%%\n'
exit 23"#,
    );
    let (out, exit) = script.output();
    assert_eq!(exit, Exit::Code(23));
    assert_eq!(out.text, "first\nsecond\n한\tline\n100%\n");
    assert!(!out.removed);
    assert_eq!(Script::new("kill -TERM $$").output().1, Exit::Signal(15));
}

#[test]
fn the_newest_lines_and_the_end_of_a_long_line_fit_the_limit() {
    let (out, exit) = Script::new("awk 'BEGIN {for(i=1;i<=6000;i++) print i}'").output();
    assert_eq!(exit, Exit::Code(0));
    assert!(out.removed);
    assert_eq!(out.text.lines().count(), 5000);
    assert!(out.text.starts_with("1001\n"));
    assert!(out.text.ends_with("6000\n"));
    let (out, _) = Script::new("head -c 1100000 /dev/zero | tr '\\0' x; printf '끝'").output();
    assert!(out.removed);
    assert!(out.text.ends_with("끝"));
    assert!(out.text.len() <= 1024 * 1024);
}

#[test]
fn a_command_keeps_its_process_id_while_its_child_can_still_be_stopped() {
    use rustix::process::{Pid, WaitId, WaitIdOptions, waitid};

    let script = Script::new(
        r#"echo "$$"
(
    while test -f "$0" && test ! -f "$0.go"; do sleep 0.05; done
    echo writing
    while test -f "$0" && test ! -f "$0.done"; do sleep 0.05; done
) &
exit 0"#,
    );
    let stop = Stop::default();
    let mut owns_id = false;
    let end = script
        .cli()
        .run(&form("vm list").line(), &stop, &mut |out| {
            if out.text.contains("writing") {
                let id = out.text.lines().next().unwrap().parse().unwrap();
                let pid = Pid::from_raw(id).unwrap();
                let options = WaitIdOptions::EXITED | WaitIdOptions::NOWAIT | WaitIdOptions::NOHANG;
                owns_id = waitid(WaitId::Pid(pid), options).is_ok();
                stop.ask();
                fs::write(script.0.join("firecrab.done"), "").unwrap();
            } else {
                fs::write(script.0.join("firecrab.go"), "").unwrap();
            }
        });
    assert!(owns_id);
    assert_eq!(end.exit, Exit::Stopped);
}

#[test]
fn stopping_reaches_a_child_that_has_closed_both_output_streams() {
    let script = Script::new(
        r#"trap 'exit 0' INT
(
    trap '' INT
    exec >/dev/null 2>&1
    echo ready > "$0.ready"
    while test -f "$0" && test ! -f "$0.check"; do sleep 0.01; done
    test -f "$0" && echo running > "$0.running"
) &
while test ! -f "$0.ready"; do sleep 0.01; done
echo ready
wait"#,
    );
    let stop = Stop::default();
    let end = script
        .cli()
        .run(&form("vm list").line(), &stop, &mut |_| stop.ask());
    assert_eq!(end.exit, Exit::Stopped);
    fs::write(script.0.join("firecrab.check"), "").unwrap();
    std::thread::sleep(Duration::from_millis(100));
    assert!(!script.0.join("firecrab.running").exists());
}

#[test]
fn stopping_reaches_a_child_that_ignores_the_interrupt() {
    let script = Script::new(
        r#"trap 'exit 0' INT
( trap '' INT; echo ready; exec sleep 12 ) &
wait"#,
    );
    let stop = Stop::default();
    let end = script
        .cli()
        .run(&form("vm list").line(), &stop, &mut |out| {
            if out.text.contains("ready") {
                stop.ask();
            }
        });
    assert_eq!(end.exit, Exit::Stopped);
    assert!(end.elapsed >= Duration::from_secs(5));
    assert!(end.elapsed < Duration::from_secs(12));
}

#[test]
fn two_different_commands_can_run_together_but_a_second_copy_cannot() {
    let script = Script::new(
        r#"echo "$1"
while test ! -f "$0.go"; do sleep 0.05; done"#,
    );
    let (tx, rx) = channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |m| {
            let _ = tx.send(m);
        }),
        refresh: channel().0,
    };
    let mut session = Session::new(Arc::new(script.cli()), jobs, EN);
    for path in ["vm list", "network list", "vm list"] {
        session.run(form(path).line());
    }
    assert_eq!(session.commands.runs.len(), 2);
    assert!(!session.commands.can_run("vm list"));
    assert!(session.unfinished().is_none());
    assert!(session.update_work().is_none());
    for _ in 0..2 {
        let _ = session.apply(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    assert_eq!(session.commands.run("vm list").unwrap().output.text, "vm\n");
    assert_eq!(
        session.commands.run("network list").unwrap().output.text,
        "network\n"
    );
    fs::write(script.0.join("firecrab.go"), "").unwrap();
    for _ in 0..2 {
        let _ = session.apply(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    assert!(session.commands.can_run("vm list"));
    assert_eq!(session.commands.news().len(), 2);
}

#[test]
fn the_terminal_title_is_literal_and_only_a_shell_that_succeeds_closes_at_once() {
    let script = Script::new("printf '%s\\n' \"$1\"; exit \"$2\"");
    let title = "dev' $(echo bad)\x07";
    for (words, hold, code) in [(EN, true, 0), (EN, false, 0), (KO, false, 7), (KO, true, 0)] {
        let file = script.0.join("open.command");
        let text = firecrab_desktop::terminal::script_with(
            &script.0.join("firecrab"),
            &["$HOME".into(), code.to_string().into()],
            None,
            title,
            hold,
            words,
        );
        fs::write(&file, text).unwrap();
        let out = std::process::Command::new("/bin/sh")
            .arg(&file)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(code));
        let text = String::from_utf8(out.stdout).unwrap();
        assert!(text.starts_with("\x1b]0;dev' $(echo bad)\x07$HOME\n"));
        assert_eq!(
            text.contains(&words.terminal_end(code, code == 0)),
            hold || code != 0
        );
    }
}

#[test]
fn a_table_request_cannot_add_a_flag_or_run_a_change() {
    let script = Script::new("echo ran > \"$0.called\"");
    for path in ["vm list --json", "vm delete", "service stop"] {
        assert!(script.cli().table(path, &At::default()).is_err());
    }
    assert!(!script.0.join("firecrab.called").exists());
}

#[test]
fn the_last_line_is_kept_even_when_it_alone_was_too_long() {
    let (out, _) = Script::new("head -c 1100000 /dev/zero | tr '\\0' x; printf '끝\\n'").output();
    assert!(out.removed);
    assert!(out.text.ends_with("끝\n"));
    assert!(out.text.len() <= 1024 * 1024);
}

#[test]
fn quitting_before_the_worker_starts_does_not_launch_the_command() {
    let script = Script::new("echo started > \"$0.called\"");
    let stop = Stop::default();
    stop.ask();
    let end = script
        .cli()
        .run(&form("vm list").line(), &stop, &mut |_| {});
    assert_eq!(end.exit, Exit::Stopped);
    assert!(!script.0.join("firecrab.called").exists());
    let missing = Cli::at(script.0.join("missing"));
    assert_eq!(
        missing
            .run(&form("vm list").line(), &stop, &mut |_| {})
            .exit,
        Exit::Stopped
    );
}

#[test]
fn the_posix_preview_pastes_back_as_exactly_the_same_arguments() {
    let mut f = form("service shell");
    f.set(
        "[COMMAND]",
        r#"echo "it's a test" '한국어' x\ y "" '$HOME' "a\~b" --bad"#,
    );
    let line = f.line();
    let pasted = line.shown_for(false);
    let script = format!(
        "set -- {}; printf '%s\\n' \"$@\"",
        pasted.strip_prefix("firecrab ").unwrap()
    );
    let out = std::process::Command::new("/bin/sh")
        .args(["-c", &script])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout)
            .unwrap()
            .lines()
            .collect::<Vec<_>>(),
        line.args
    );
}
