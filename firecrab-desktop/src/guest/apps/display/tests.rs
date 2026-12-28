use super::*;

#[test]
fn a_report_keeps_eight_hundred_characters_and_ignores_driver_noise() {
    let mut log = vec![0xff; 100_000];
    log.extend_from_slice(b"\nfc: not-json\n");
    Report::Shown.write(&mut log).unwrap();
    Report::Shown.write(&mut log).unwrap();
    Report::Ended {
        code: Some(3),
        lines: vec!["말".repeat(800), "<bad>\u{202e}".into()],
    }
    .write(&mut log)
    .unwrap();
    let (send, events) = mpsc::channel();
    let ended = read_reports(
        &log[..],
        &send,
        PathBuf::new(),
        &Control::default(),
        &mut vec![],
    )
    .unwrap()
    .unwrap();
    assert!(matches!(events.try_recv(), Ok(Event::Shown)));
    assert!(events.try_recv().is_err());
    assert_eq!(ended.code, Some(3));
    assert_eq!(ended.lines[0].chars().count(), 800);
    assert_eq!(ended.lines[1], "‹bad›");
}

#[test]
fn only_the_right_sandbox_and_app_get_the_saved_size_and_icon() {
    let root = tempfile::tempdir().unwrap();
    let display = Display::new(root.path().into()).unwrap();
    let mut vm = Place {
        name: "red".into(),
        ..Place::default()
    };
    let app = App {
        id: "term".into(),
        name: "Terminal".into(),
        categories: vec!["TerminalEmulator".into()],
        ..App::default()
    };
    let icon = Icon {
        hash: "hash".into(),
        bytes: b"picture".to_vec(),
    };
    let args = display.args(&vm, &app, "ko", Some(&icon), None);
    assert!(args.terminal && args.size.is_none());
    assert_eq!(args.sandbox, "red");
    assert_eq!(args.lang, "ko");
    assert_eq!(std::fs::read(args.icon.unwrap()).unwrap(), b"picture");
    let mut log = Vec::new();
    Report::Size { w: 734, h: 552 }.write(&mut log).unwrap();
    let (send, _) = mpsc::channel();
    read_reports(
        &log[..],
        &send,
        root.path().join(&args.key),
        &Control::default(),
        &mut vec![],
    )
    .unwrap();
    assert_eq!(
        display.args(&vm, &app, "ko", None, None).size,
        Some(Size { w: 734, h: 552 })
    );
    vm.id = "same-id".into();
    let stable = display.args(&vm, &app, "ko", None, None).key;
    vm.name = "blue".into();
    assert_eq!(display.args(&vm, &app, "ko", None, None).key, stable);
    vm.id.clear();
    let other = display.args(&vm, &app, "ko", None, None);
    assert_ne!(other.key, args.key);
    assert!(other.size.is_none() && other.icon.is_none());
}

#[test]
fn a_window_failure_has_a_specific_message_even_after_it_was_shown() {
    for (why, expected) in [
        (Failure::Broken, Problem::WindowLimit),
        (Failure::Limit, Problem::WindowLimit),
        (Failure::NoScreen, Problem::Access(Lack::NoScreen)),
        (Failure::Graphics, Problem::Graphics),
        (Failure::NoAnswer, Problem::NoAnswer),
    ] {
        let (send, rx) = mpsc::channel();
        let mut log = vec![];
        Report::Shown.write(&mut log).unwrap();
        Report::Failed { why }.write(&mut log).unwrap();
        assert_eq!(
            read_reports(
                &log[..],
                &send,
                PathBuf::new(),
                &Control::default(),
                &mut vec![]
            )
            .err(),
            Some(expected)
        );
        assert!(matches!(rx.try_recv(), Ok(Event::Shown)));
    }
}

#[cfg(unix)]
mod pipes {
    use super::*;
    use fc_wire::VERSION;

    struct Local<'a>(&'a str);
    impl WindowHost for Local<'_> {
        fn open(&self, _: &Place, line: &str) -> Result<Command, Lack> {
            assert_eq!(line, "exec /usr/local/lib/firecrab/fc-window");
            Ok(shell(self.0))
        }
    }

    fn shell(script: &str) -> Command {
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script, "sh"]);
        cmd
    }

    fn open(ssh: &str, viewer: Command) -> Result<Window, Problem> {
        let root = tempfile::tempdir().unwrap();
        let vm = Place::default();
        let display = Display::new(root.path().into()).unwrap();
        let args = display.args(&vm, &App::default(), "en", None, None);
        let start = Host::Start {
            version: VERSION,
            dir: "/run/firecrab/apps/testing".into(),
            script: "echo test".into(),
            user: None,
        };
        display.bridge(&Local(ssh), &vm, viewer, &args, start)
    }

    #[test]
    fn only_a_matching_id_sends_the_new_title_to_the_window_process() {
        use crate::{
            host::VmState,
            mock::Mock,
            session::{Jobs, Session},
            words::Words,
        };
        let dir = tempfile::tempdir().unwrap();
        let display = Display::new(dir.path().into()).unwrap();
        let vm = Place {
            id: "rename-id".into(),
            name: "dev".into(),
            ..Default::default()
        };
        let args = display.args(&vm, &App::default(), "en", None, None);
        let viewer = shell(
            r#"echo 'fc: {"event":"shown"}' >&2
for n in $(seq 1 100); do
    if [ -f "$FC_WINDOW_NAME" ]; then
        [ "$(cat "$FC_WINDOW_NAME")" = work ] && exit 0
        exit 2
    fi
    sleep 0.02
done
exit 1"#,
        );
        let start = Host::Start {
            version: VERSION,
            dir: "/run/firecrab/apps/testing".into(),
            script: "echo test".into(),
            user: None,
        };
        let mut win = display
            .bridge(&Local("cat >/dev/null"), &vm, viewer, &args, start)
            .unwrap();
        assert!(win.started(Duration::from_secs(3)).unwrap().is_none());
        let mut s = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = s.refresh();
        let mut snap = s.snapshot().unwrap().clone();
        snap.vms.push(crate::mock::vm(
            "rename-id",
            "work",
            "ubuntu",
            VmState::Running,
        ));
        let _ = s.apply(crate::session::Msg::Snapshot(Ok(snap)));
        assert!(win.started(Duration::from_secs(5)).unwrap().is_some());
    }

    #[test]
    fn a_crashed_viewer_is_an_error_even_when_ssh_succeeds() {
        for shown in [false, true] {
            let begin = if shown {
                r#"echo 'fc: {"event":"shown"}' >&2"#
            } else {
                ":"
            };
            let viewer = shell(&format!(
                r#"{begin}; printf 'driver stopped\nlast line' >&2; exit 42"#
            ));
            let mut window = open("cat >/dev/null", viewer).unwrap();
            if shown {
                assert!(window.started(Duration::from_secs(5)).unwrap().is_none());
            }
            let error = window
                .started(Duration::from_secs(5))
                .err()
                .expect("viewer failure");
            assert_eq!(error.details(), ["driver stopped", "last line"]);
        }
    }

    #[test]
    fn exiting_the_window_closes_ssh_input_and_keeps_the_last_errors() {
        let ssh = r#"dd if=/dev/zero bs=8192 count=32 >&2 2>/dev/null
printf 'hello\n'
cat >/dev/null
printf '\nconnection ended\n' >&2
exit 42"#;
        let viewer = shell(
            r#"[ "$1" = --app-window ] && [ "$#" = 2 ] && read -r line && [ "$line" = hello ] || exit 1
echo 'fc: {"event":"shown"}' >&2"#,
        );
        let mut window = open(ssh, viewer).unwrap();
        assert!(window.started(Duration::from_secs(5)).unwrap().is_none());
        let end = window.started(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(end.code, Some(42));
        assert_eq!(end.lines.last().unwrap(), "connection ended");
        assert!(window._ssh.0.lock().unwrap().try_wait().unwrap().is_some());
    }

    #[test]
    fn start_precedes_input_and_the_app_code_wins_over_ssh() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("bytes");
        let viewer =
            shell(r#"printf 'typed'; echo 'fc: {"event":"ended","code":0,"lines":[]}' >&2"#);
        let mut win = open(&format!("cat > '{}'; exit 1", path.display()), viewer).unwrap();
        let end = win.started(Duration::from_secs(5)).unwrap().unwrap();
        assert_eq!(end.code, Some(0));
        let bytes = std::fs::read(path).unwrap();
        let mut rest = &bytes[..];
        assert!(matches!(Host::read(&mut rest), Ok(Host::Start{script,..}) if script=="echo test"));
        assert_eq!(rest, b"typed");
        assert_eq!(win.ended().unwrap().unwrap().code, Some(0));
    }

    #[test]
    fn giving_up_the_wait_does_not_stop_a_slow_app_but_drop_reaps_both_processes() {
        let mut win = open("exec cat >/dev/null", shell("exec cat >/dev/null")).unwrap();
        assert!(win.started(Duration::ZERO).unwrap().is_none());
        let children = [win._ssh.0.clone(), win._viewer.0.clone()];
        assert!(
            children
                .iter()
                .all(|c| c.lock().unwrap().try_wait().unwrap().is_none())
        );
        drop(win);
        assert!(
            children
                .iter()
                .all(|c| c.lock().unwrap().try_wait().unwrap().is_some())
        );
    }

    #[test]
    fn a_save_prompt_vetoes_both_quits_while_the_other_window_exits() {
        const NAME: &str = "guest::apps::display::tests::pipes::a_save_prompt_vetoes_both_quits_while_the_other_window_exits";
        if std::env::var_os("FC_TEST_SAVE_PROMPT").is_none() {
            assert!(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", NAME])
                    .env("FC_TEST_SAVE_PROMPT", "1")
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        let start = |answer: &str| {
            let viewer = shell(&format!(
                r#"
answer() {{ {answer}; }}
trap answer USR1
echo 'fc: {{"event":"listening"}}' >&2
echo 'fc: {{"event":"shown"}}' >&2
while :; do :; done"#
            ));
            let mut win = open("exec cat >/dev/null", viewer).unwrap();
            assert!(win.started(Duration::from_secs(5)).unwrap().is_none());
            win
        };
        let saved = start("exit 0");
        let prompt = start(r#"echo 'fc: {"event":"question","open":true}' >&2"#);
        for _ in 0..2 {
            assert!(!quit_windows(Duration::from_secs(5), || panic!(
                "save question still open"
            )));
            assert!(
                prompt
                    ._viewer
                    .0
                    .lock()
                    .unwrap()
                    .try_wait()
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            saved
                ._viewer
                .0
                .lock()
                .unwrap()
                .try_wait()
                .unwrap()
                .unwrap()
                .success()
        );
        drop(prompt);
        assert!(!quit_windows(Duration::from_secs(5), || false));
        assert!(quit_windows(Duration::from_secs(5), || true));
    }

    #[test]
    fn a_desktop_exit_reaps_all_connections_before_the_watchers_run() {
        let name = "guest::apps::display::tests::pipes::a_desktop_exit_reaps_all_connections_before_the_watchers_run";
        if std::env::var_os("FC_WINDOW_SHUTDOWN_TEST").is_none() {
            assert!(
                Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", name])
                    .env("FC_WINDOW_SHUTDOWN_TEST", "1")
                    .status()
                    .unwrap()
                    .success()
            );
            return;
        }
        let windows =
            [0, 1].map(|_| open("exec cat >/dev/null", shell("exec cat >/dev/null")).unwrap());
        end_all();
        for window in windows {
            for child in [&window._viewer, &window._ssh] {
                assert!(child.0.lock().unwrap().try_wait().unwrap().is_some());
            }
        }
        assert!(matches!(
            open("exit 0", shell("exit 0")),
            Err(Problem::Access(Lack::Stopped))
        ));
    }
}

#[cfg(unix)]
#[test]
fn a_link_in_place_of_the_display_folder_cannot_redirect_size_reports() {
    let dir = tempfile::tempdir().unwrap();
    let link = dir.path().join("display");
    let other = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(other.path(), &link).unwrap();
    let mut log = Vec::new();
    Report::Size { w: 512, h: 400 }.write(&mut log).unwrap();
    let (send, _) = mpsc::channel();
    read_reports(
        &log[..],
        &send,
        link.join("test"),
        &Control::default(),
        &mut vec![],
    )
    .unwrap();
    assert!(!other.path().join("test").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn launch_the_nested_app_when_packaged_and_the_sibling_in_a_checkout() {
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("Contents/MacOS/firecrab-ui");
    let helper = root
        .path()
        .join("Contents/Helpers/Firecrab App.app/Contents/MacOS/firecrab-app");
    assert_eq!(program_at(&exe), exe.with_file_name("firecrab-desktop"));
    std::fs::create_dir_all(helper.parent().unwrap()).unwrap();
    std::fs::write(&helper, []).unwrap();
    assert_eq!(program_at(&exe), helper);
}

#[test]
fn only_bounded_top_window_counts_reach_the_update_and_quit_questions() {
    let mut log = Vec::new();
    Report::Windows { count: 2 }.write(&mut log).unwrap();
    Report::Windows {
        count: fc_wire::MAX_WINDOWS + 1,
    }
    .write(&mut log)
    .unwrap();
    let (send, _) = mpsc::channel();
    let control = Control::default();
    read_reports(&log[..], &send, PathBuf::new(), &control, &mut vec![]).unwrap();
    assert_eq!(control.count.load(Ordering::Relaxed), 2);
}

#[cfg(feature = "window")]
#[test]
fn the_viewer_rejects_invalid_or_oversized_title_updates() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("name");
    for name in [
        "dev".into(),
        "x".repeat(63),
        "x".repeat(64),
        "new\nname".into(),
    ] {
        std::fs::write(&path, &name).unwrap();
        assert_eq!(read_name(&path).is_some(), crate::host::valid_name(&name));
    }
}
