use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use firecrab_desktop::commands::Table;

use super::*;

#[cfg(target_os = "linux")]
#[test]
fn starting_the_linux_service_leaves_the_terminal_free_for_a_password() {
    let (mock, mut app) = open(Mock::new(Err(Trouble::ServiceOff)), Store::sample(), false);
    let effect = key(&mut app, Enter);
    let Some(Effect::Command(line)) = effect else {
        panic!("{effect:?}");
    };
    assert_eq!(line.shown(), "firecrab service start");
    assert!(line.needs_terminal());
    assert!(mock.asked().is_empty());
    assert!(key(&mut app, Enter).is_none());
}

fn paste(app: &mut Tui, value: &str) {
    app.event(Event::Paste(value.into()));
}

fn find(app: &mut Tui, path: &str) {
    key(app, Char(':'));
    paste(app, path);
    key(app, Enter);
}

fn control(app: &mut Tui, code: KeyCode) -> Option<Effect> {
    app.event(Event::Key(KeyEvent::new(code, KeyModifiers::CONTROL)))
}

fn volumes(app: &mut Tui) {
    keys(
        app,
        &[
            Char(':'),
            End,
            Enter,
            Down,
            Down,
            Down,
            Down,
            Down,
            Down,
            Right,
        ],
    );
}

#[test]
fn the_resource_editor_saves_only_the_stepped_cpu() {
    let (host, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "service resource");
    let page = screen(&mut app);
    assert!(page.contains("7.8"), "{page}");
    keys(&mut app, &[Tab, Down]);
    let page = screen(&mut app);
    assert!(page.contains("Save only"), "{page}");
    key(&mut app, Enter);
    assert_eq!(
        &host.lines.lock().unwrap().last().unwrap().args[2..],
        ["--cpu", "7"]
    );
}

#[test]
fn a_size_clicked_in_the_guide_belongs_to_the_guide() {
    let (_, mut app) = open(sample(|s| s.vms.clear()), Store::sample(), false);
    find(&mut app, "service resource");
    screen(&mut app);
    keys(&mut app, &[Char('m'), Char('g')]);
    key(&mut app, Enter);
    let page = screen(&mut app);
    let large = Words::EN.t("guide.large");
    let (y, line) = page
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains(large))
        .unwrap_or_else(|| panic!("{page}"));
    let x = line.split_once(large).unwrap().0.width();
    click(&mut app, x as u16, y as u16);
    let page = screen(&mut app);
    assert!(
        page.lines()
            .any(|line| line.contains('›') && line.contains(large)),
        "{page}"
    );
}

#[test]
fn enter_opens_the_page_found_by_its_alias() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), true);
    key(&mut app, Char(':'));
    paste(&mut app, "docker");
    let rows = screen(&mut app);
    assert!(rows.contains("컨테이너") && rows.contains("화면"));
    key(&mut app, Enter);
    assert!(screen(&mut app).contains("nginx"));
}

#[test]
fn the_service_page_starts_the_service_with_the_same_action_as_the_main_page() {
    let (host, mut app) = open(Mock::new(Err(Trouble::ServiceOff)), Store::sample(), true);
    find(&mut app, "service");
    assert!(screen(&mut app).contains("[s] 켜기"));
    let effect = key(&mut app, Char('s'));
    if cfg!(target_os = "linux") {
        assert!(matches!(effect, Some(Effect::Command(_))));
    } else {
        assert!(host.asked().contains(&Action::StartService));
        assert_eq!(host.resource_reads.load(Ordering::Relaxed), 2);
    }
}

#[test]
fn the_service_page_shows_what_is_running_and_opens_an_existing_form() {
    let (host, mut app) = open(Mock::sample(), Store::sample(), true);
    find(&mut app, "service");
    let view = screen(&mut app);
    for expected in [
        "켜짐",
        "127.0.0.1:5523",
        "0.4.3",
        "CPU 8개",
        "메모리 7.8 GB",
        "디스크 64 GB",
        "다시 시작",
        "멈추기",
        "바꾸기",
    ] {
        assert!(view.contains(expected), "{expected} missing");
    }
    key(&mut app, Char('r'));
    key(&mut app, F(7));
    assert!(screen(&mut app).contains("service restart"));
    assert!(host.asked().is_empty());
}

#[test]
fn commands_open_without_sandboxes_or_a_service_but_need_the_program() {
    for state in [Ok(Snapshot::default()), Err(Trouble::ServiceOff)] {
        let (_, mut app) = open(Mock::new(state), Store::sample(), false);
        find(&mut app, "service start");
        key(&mut app, F(7));
        let page = screen(&mut app);
        assert!(
            !page.contains("› Commands") && page.contains("firecrab service start"),
            "{page}"
        );
        keys(&mut app, &[Esc, Esc, Esc]);
        assert!(!screen(&mut app).contains("› Commands"));
    }
    let (_, mut app) = open(Mock::new(Err(Trouble::NoCommand)), Store::sample(), true);
    key(&mut app, Char(':'));
    assert!(!screen(&mut app).lines().next().unwrap().contains("› 명령"));
}

#[test]
fn escape_returns_to_search_and_keeps_the_selected_sandbox() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Tab, Char('2')]);
    find(&mut app, "vm create");
    key(&mut app, F(7));
    let page = screen(&mut app);
    assert!(page.contains("firecrab vm create"), "{page}");
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("찾은 것"));
    keys(&mut app, &[Esc, Esc]);
    assert!(screen(&mut app).contains("Debian 13"));
}

#[test]
fn a_row_menu_reads_the_right_volume_at_once_and_copies_the_whole_result() {
    let (mock, mut app) = main_screen();
    volumes(&mut app);
    keys(&mut app, &[Down, Enter]);
    let menu = screen(&mut app);
    assert!(
        menu.contains("cache") && menu.contains("› 볼륨 정보"),
        "{menu}"
    );
    key(&mut app, Enter);
    assert_eq!(mock.lines()[0].args, ["volume", "inspect", "v2"]);
    assert!(screen(&mut app).contains("다시 실행"));
    let Some(Effect::CopyOutput(text)) = key(&mut app, Char('c')) else {
        panic!()
    };
    assert!(text.contains("cache"), "{text}");
    key(&mut app, Char('r'));
    assert_eq!(mock.lines().len(), 2);
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("cache (8 GB)"));
    key(&mut app, Right);
    assert!(!screen(&mut app).contains("다시 실행"));
    key(&mut app, Left);
    assert!(screen(&mut app).contains("다시 실행"));
}

#[test]
fn enter_and_escape_cancel_a_deletion_and_only_y_runs_the_line_shown() {
    let (mock, mut app) = main_screen();
    volumes(&mut app);
    keys(&mut app, &[Down, Enter, End, Enter]);
    for cancel in [Enter, Esc] {
        key(&mut app, Enter);
        let question = screen(&mut app);
        assert!(question.contains("cache 볼륨을 삭제할까요?"), "{question}");
        assert!(!question.contains("firecrab volume delete v2"));
        key(&mut app, cancel);
        assert!(!screen(&mut app).contains("cache 볼륨을 삭제할까요?"));
        assert!(mock.lines().is_empty());
    }
    keys(&mut app, &[Enter, Char('y')]);
    assert_eq!(mock.lines()[0].args, ["volume", "delete", "v2"]);
    assert!(screen(&mut app).contains("볼륨 삭제: 끝났습니다."));
    assert!(!screen(&mut app).contains("다시 실행"));
    assert!(!screen(&mut app).contains("cache"));
}

#[test]
fn enter_marks_the_first_problem_and_the_preview_follows_each_value() {
    let (mock, mut app) = main_screen();
    find(&mut app, "vm create");
    key(&mut app, F(7));
    let defaults = screen(&mut app);
    assert!(
        defaults.contains("--name dev-2") && defaults.contains("[Ubuntu 26.04]"),
        "{defaults}"
    );
    keys(
        &mut app,
        &[
            Right, Down, Backspace, Backspace, Backspace, Backspace, Backspace, Enter,
        ],
    );
    let missing = screen(&mut app);
    assert!(
        missing.contains("값을 넣으세요.") && missing.contains("›!이름"),
        "{missing}"
    );
    paste(&mut app, "workers");
    keys(
        &mut app,
        &[Down, Enter, Down, Down, Backspace, Char('a'), Enter],
    );
    let page = screen(&mut app);
    assert!(
        page.contains("숫자를 넣으세요.") && page.contains("--disk-gb 16"),
        "{page}"
    );
    keys(&mut app, &[Backspace, Char('2'), Enter]);
    assert_eq!(
        mock.lines()[0].args,
        [
            "vm",
            "create",
            "--name",
            "workers",
            "--template",
            "debian-13",
            "--network",
            "n1",
            "--cpu",
            "2",
            "--ram",
            "4096",
            "--disk-gb",
            "16"
        ]
    );
}

#[test]
fn a_long_list_of_sandboxes_can_be_searched_by_name() {
    let mock = sample(|snapshot| {
        for i in 4..=200 {
            snapshot.vms.push(vm(
                &i.to_string(),
                &format!("box-{i}"),
                "ubuntu",
                VmState::Stopped,
            ));
        }
    });
    let (_, mut app) = open(mock, Store::sample(), false);
    find(&mut app, "vm start");
    key(&mut app, Enter);
    paste(&mut app, "box-199");
    let page = text(&draw(&mut app, 40, 12));
    assert!(page.contains("› box-199"), "{page}");
    key(&mut app, Enter);
    key(&mut app, F(7));
    let page = screen(&mut app);
    assert!(page.contains("$ firecrab vm start 199"), "{page}");
}

#[test]
fn the_folder_completes_only_a_reply_for_the_current_text() {
    let (_, mut app) = main_screen();
    find(&mut app, "folder add");
    assert_eq!(key(&mut app, Char('/')), Some(Effect::Inside("/".into())));
    key(&mut app, Char('w'));
    app.inside("/w", vec!["/work/".into()]);
    app.inside("/", vec!["/tmp/".into()]);
    key(&mut app, Tab);
    assert!(screen(&mut app).contains("/work/"));
}

#[test]
fn setting_lines_can_be_added_and_removed_before_control_enter_runs() {
    let (mock, mut app) = main_screen();
    find(&mut app, "service settings");
    let page = screen(&mut app);
    assert!(page.contains("터미널에서 실행"), "{page}");
    keys(&mut app, &[Up, Enter, Down]);
    paste(&mut app, "a=one");
    keys(&mut app, &[Enter, Backspace, Enter]);
    paste(&mut app, "b=two");
    assert!(mock.lines().is_empty());
    control(&mut app, Enter);
    assert_eq!(
        mock.lines()[0].args,
        ["service", "settings", "--set", "a=one", "--set", "b=two"]
    );
}

#[test]
fn the_interactive_line_uses_the_current_terminal() {
    let (mock, mut app) = main_screen();
    find(&mut app, "service settings");
    let Some(Effect::Command(line)) = control(&mut app, Enter) else {
        panic!("{}", screen(&mut app))
    };
    assert_eq!(line.shown(), "firecrab service settings");
    assert!(mock.lines().is_empty());
}

#[test]
fn a_failed_list_offers_a_retry_and_keeps_the_commands_below_it() {
    let mock = Mock::sample();
    let table = mock.tables.lock().unwrap().remove("volume list").unwrap();
    let (mock, mut app) = open(mock, Store::sample(), false);
    volumes(&mut app);
    let failed = screen(&mut app);
    assert!(
        failed.contains("Try again") && failed.contains("Create a volume"),
        "{failed}"
    );
    mock.tables
        .lock()
        .unwrap()
        .insert("volume list".into(), table);
    key(&mut app, Enter);
    assert!(screen(&mut app).contains("backup"));
}

#[test]
fn the_saved_host_shows_above_the_list_and_form() {
    let mock = Mock::sample();
    mock.tables.lock().unwrap().insert(
        "host list".into(),
        Table::read(
            "host list",
            "NAME\tURL\tCURRENT\noffice\thttps://example.test\t*",
            "",
        )
        .unwrap(),
    );
    let (_, mut app) = open(mock, Store::sample(), false);
    volumes(&mut app);
    let warning = "! This command runs on office (https://example.test).";
    assert!(screen(&mut app).contains(warning));
    keys(&mut app, &[Enter, End, Enter]);
    assert!(screen(&mut app).contains(warning));
}

fn threaded(mock: Arc<Mock>) -> (Tui, Receiver<Msg>) {
    let (tx, messages) = channel();
    let jobs = Jobs::Threads {
        send: ordered(tx),
        refresh: channel().0,
    };
    let mut app = Tui::new(mock.clone(), jobs, Store::sample(), Words::EN);
    app.apply(Msg::Snapshot(mock.snapshot()));
    key(&mut app, Char(':'));
    receive(&mut app, &messages);
    receive(&mut app, &messages);
    (app, messages)
}

fn receive(app: &mut Tui, messages: &Receiver<Msg>) {
    app.apply(messages.recv_timeout(Duration::from_secs(10)).unwrap());
}

#[test]
fn a_running_change_locks_the_fields_and_quitting_asks_first() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (mut app, messages) = threaded(mock);
    paste(&mut app, "volume delete");
    key(&mut app, Enter);
    assert!(screen(&mut app).contains("Loading"));
    receive(&mut app, &messages);
    receive(&mut app, &messages);
    keys(&mut app, &[Right, Enter, Char('y')]);
    let running = screen(&mut app);
    assert!(
        running.contains("Running…") && running.contains("x Stop"),
        "{running}"
    );
    keys(&mut app, &[Esc, Right]);
    key(&mut app, F(7));
    let locked = screen(&mut app);
    assert!(locked.contains("firecrab volume delete v2"), "{locked}");
    assert_eq!(control(&mut app, Char('c')), Some(Effect::Redraw));
    assert!(screen(&mut app).contains("Keep running"));
    keys(&mut app, &[Enter, Char('q')]);
    assert_eq!(key(&mut app, Char('y')), Some(Effect::Quit));
    key(&mut app, Char('x'));
    receive(&mut app, &messages);
    assert!(screen(&mut app).contains("Stopped."));
}

#[test]
fn the_menu_also_opens_by_double_click_or_its_button() {
    let (_, mut app) = main_screen();
    volumes(&mut app);
    let page = screen(&mut app);
    let y = page.lines().position(|l| l.contains("cache")).unwrap() as u16;
    click(&mut app, 22, y);
    click(&mut app, 22, y);
    assert!(screen(&mut app).contains("› 볼륨 정보"));
    key(&mut app, Esc);
    screen(&mut app);
    click(&mut app, 77, y);
    assert!(screen(&mut app).contains("› 볼륨 정보"));
}

#[test]
fn all_rows_fit_in_both_languages_at_the_smallest_size() {
    for korean in [true, false] {
        let (_, mut app) = open(sample(|_| {}), Store::sample(), korean);
        volumes(&mut app);
        for keycode in [
            Down,
            Enter,
            Down,
            Enter,
            Down,
            Right,
            Down,
            Char('/'),
            Enter,
            Char('?'),
        ] {
            key(&mut app, keycode);
            for (width, height) in [(40, 12), (50, 20), (64, 12), (80, 24), (120, 40)] {
                let page = text(&draw(&mut app, width, height));
                assert!(
                    page.lines().all(|line| line.width() <= width as usize),
                    "{page}"
                );
            }
        }
    }
}

#[test]
fn a_change_that_finishes_in_another_tab_gives_one_message() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (mut app, messages) = threaded(mock.clone());
    paste(&mut app, "volume delete");
    key(&mut app, Enter);
    receive(&mut app, &messages);
    receive(&mut app, &messages);
    keys(&mut app, &[Right, Enter, Char('y'), Tab, Char('1')]);
    assert!(screen(&mut app).contains("Ubuntu"));
    mock.hold.store(false, Ordering::Release);
    receive(&mut app, &messages);
    receive(&mut app, &messages);
    let page = screen(&mut app);
    assert_eq!(page.matches("Delete a volume: done.").count(), 1, "{page}");
    find(&mut app, "volume delete");
    assert!(!screen(&mut app).contains("Running…"));
}

#[test]
fn long_output_follows_the_end_and_scrolls_without_losing_the_command() {
    let (mock, mut app) = main_screen();
    let mut text = (1..5000).map(|n| format!("line {n}\n")).collect::<String>();
    text.push_str(&"아".repeat(12000));
    text.push_str("last");
    *mock.failure.lock().unwrap() = Some(text.clone());
    find(&mut app, "service status");
    key(&mut app, F(7));
    let page = screen(&mut app);
    assert!(
        page.contains("last") && page.contains("오류 코드 1"),
        "{page}"
    );
    assert_eq!(key(&mut app, Char('c')), Some(Effect::CopyOutput(text)));
    key(&mut app, Home);
    let start = screen(&mut app);
    assert!(start.contains("line 1\n") && start.contains("firecrab service status"));
    wheel(&mut app, MouseEventKind::ScrollDown);
    assert!(!screen(&mut app).contains("line 1\n"));
    key(&mut app, Up);
    assert_eq!(screen(&mut app), start);
    key(&mut app, PageDown);
    assert!(!screen(&mut app).contains("line 1\n"));
    key(&mut app, PageUp);
    assert_eq!(screen(&mut app), start);
    key(&mut app, End);
    assert_eq!(screen(&mut app), page);
}

#[test]
fn image_inspection_has_no_json_option_and_search_can_be_reopened_from_output() {
    let (mock, mut app) = main_screen();
    find(&mut app, "image inspect");
    paste(&mut app, "debian:13");
    key(&mut app, F(7));
    keys(&mut app, &[Down, Enter]);
    let page = screen(&mut app);
    assert!(
        !page.contains("JSON") && page.contains("firecrab image inspect debian:13"),
        "{page}"
    );
    control(&mut app, Enter);
    assert_eq!(mock.lines()[0].args, ["image", "inspect", "debian:13"]);
    key(&mut app, Char('/'));
    paste(&mut app, "volume delete");
    assert!(screen(&mut app).contains("찾은 것"));
}

#[test]
fn the_sidebar_replaces_the_command_tab_and_returns_to_a_sandbox() {
    let (_, mut app) = main_screen();
    volumes(&mut app);
    assert!(!screen(&mut app).lines().next().unwrap().contains("› 명령"));
    keys(&mut app, &[Left, Char('2')]);
    assert!(screen(&mut app).contains("Debian 13"));
}

#[test]
fn a_search_field_accepts_quit_letters_and_displays_its_own_keys() {
    let (_, mut app) = main_screen();
    keys(&mut app, &[Char(':'), Char('q'), Char('ㅂ'), Char('x')]);
    assert!(screen(&mut app).contains("qㅂx"));
    key(&mut app, Char('?'));
    let help = screen(&mut app);
    assert!(
        help.contains("모든 명령") && help.contains("Ctrl+Enter") && help.contains("결과 복사")
    );
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("qㅂx"));
}

#[test]
fn a_command_with_only_optional_fields_can_run_without_expanding_them() {
    let (mock, mut app) = main_screen();
    find(&mut app, "service status");
    key(&mut app, Enter);
    assert_eq!(mock.lines()[0].shown(), "firecrab service status");
}

#[test]
fn a_short_screen_keeps_the_first_two_columns_and_drops_the_extra_keys() {
    let (_, mut app) = main_screen();
    volumes(&mut app);
    let page = text(&draw(&mut app, 50, 20));
    assert!(
        page.starts_with(" ● dev") && !page.lines().next().unwrap().contains("› 명령"),
        "{page}"
    );
    let heading = page
        .lines()
        .find(|s| s.contains("이름") && s.contains("크기"))
        .unwrap();
    assert_eq!(heading.trim_end(), "    이름            크기");
    assert!(page.ends_with("Enter 열기    / 찾기   Esc 뒤로"), "{page}");
}

#[test]
fn the_main_help_opens_the_command_page_by_its_shortcut() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('?'));
    assert!(screen(&mut app).contains(": 모든 명령"));
    key(&mut app, Char(':'));
    assert!(screen(&mut app).contains("명령 찾기"));
}

#[test]
fn a_list_setting_has_room_for_its_whole_name() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "service settings");
    keys(&mut app, &[Up, Enter, Down]);
    assert!(screen(&mut app).contains("Settings to change"));
}

#[test]
fn the_full_preview_stays_reachable_with_a_very_long_value() {
    let (_, mut app) = main_screen();
    find(&mut app, "image inspect");
    let value = format!("{}last", "한".repeat(300));
    key(&mut app, F(7));
    paste(&mut app, &value);
    keys(&mut app, &[Up, End]);
    let page = text(&draw(&mut app, 40, 12));
    assert!(
        page.lines().skip(6).any(|line| line.contains("last")),
        "{page}"
    );
}

#[test]
fn a_linux_service_command_keeps_the_password_prompt_in_place() {
    let (mock, mut app) = open(Mock::basic(), Store::sample(), false);
    key(&mut app, Char(':'));
    paste(&mut app, "service start");
    let page = screen(&mut app);
    let y = page
        .lines()
        .position(|l| l.contains("Start the service") && !l.ends_with("Service"))
        .unwrap();
    click(&mut app, 10, y as u16);
    let Some(Effect::Command(line)) = key(&mut app, Enter) else {
        panic!("{}", screen(&mut app));
    };
    assert_eq!(line.shown(), "firecrab service start");
    assert!(line.needs_terminal());
    assert!(mock.lines().is_empty());
}

#[test]
fn clicking_the_command_in_the_output_does_not_run_it_again() {
    let (mock, mut app) = main_screen();
    find(&mut app, "service status");
    key(&mut app, F(7));
    let page = screen(&mut app);
    let y = page.lines().position(|l| l.contains("$ firecrab")).unwrap() as u16;
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Left),
        column: 12,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
    assert_eq!(mock.lines().len(), 1);
}

#[test]
fn clicking_new_while_searching_never_types_into_the_search_box() {
    let (_, mut app) = main_screen();
    key(&mut app, Char(':'));
    let page = screen(&mut app);
    let x = page
        .lines()
        .next()
        .unwrap()
        .split_once("n 새")
        .unwrap()
        .0
        .width();
    click(&mut app, x as u16, 0);
    assert!(screen(&mut app).contains("dev-2"));
    key(&mut app, Esc);
    assert!(screen(&mut app).contains("명령 찾기"));
}

#[test]
fn pasting_two_settings_preserves_both_lines_and_the_cursor() {
    let (mock, mut app) = main_screen();
    find(&mut app, "service settings");
    keys(&mut app, &[Up, Enter, Down]);
    paste(&mut app, "one=1\r\ntwo=");
    key(&mut app, Char('2'));
    control(&mut app, Enter);
    assert_eq!(
        mock.lines()[0].args,
        ["service", "settings", "--set", "one=1", "--set", "two=2"]
    );
}

#[test]
fn a_pending_completion_does_not_change_a_confirmed_or_running_line() {
    let (mock, mut app) = main_screen();
    find(&mut app, "folder add");
    paste(&mut app, "/old");
    keys(&mut app, &[Tab, Enter]);
    app.inside("/old", vec!["/old/project/".into()]);
    key(&mut app, Char('y'));
    assert_eq!(mock.lines()[0].args.last().unwrap(), "/old");
    key(&mut app, Esc);
    let page = screen(&mut app);
    assert!(!page.contains("/old/project/"), "{page}");
}

#[test]
fn opening_a_running_command_again_shows_the_same_line_and_values() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (mut app, messages) = threaded(mock);
    paste(&mut app, "volume delete");
    key(&mut app, Enter);
    receive(&mut app, &messages);
    receive(&mut app, &messages);
    keys(&mut app, &[Right, Enter, Char('y'), Char('/')]);
    paste(&mut app, "volume delete");
    key(&mut app, Enter);
    key(&mut app, F(7));
    let page = screen(&mut app);
    assert!(
        page.contains("firecrab volume delete v2") && page.contains("x Stop"),
        "{page}"
    );
    key(&mut app, Esc);
    for _ in 0..4 {
        if screen(&mut app).contains("cache (8 GB)") {
            break;
        }
        receive(&mut app, &messages);
    }
    let page = screen(&mut app);
    assert!(page.contains("cache (8 GB)"), "{page}");
}

#[test]
fn slash_finds_another_command_even_from_a_name() {
    let (_, mut app) = main_screen();
    find(&mut app, "vm create");
    key(&mut app, Char('/'));
    paste(&mut app, "volume");
    assert!(screen(&mut app).contains("찾은 것"));
}

#[test]
fn a_tab_switch_never_opens_a_terminal_when_enter_was_for_a_different_page() {
    let (_, mut app) = main_screen();
    find(&mut app, "service settings");
    control(&mut app, Tab);
    assert!(control(&mut app, Enter).is_none());
    assert!(screen(&mut app).contains("Debian"));
}

#[test]
fn reducing_motion_never_overrides_hidden_command_guides() {
    for reduced in [false, true] {
        let (_, mut app) = open(
            Mock::sample(),
            Store::memory(Settings {
                guided: true,
                films: false,
                ..Default::default()
            }),
            false,
        );
        app.apply(Msg::ReducedMotion(reduced));
        find(&mut app, "image inspect");
        let page = screen(&mut app);
        assert!(
            page.contains('▷') && !page.contains("How to use it"),
            "{page}"
        );
    }
}

#[test]
fn demonstrations_keep_text_keys_in_the_current_field() {
    let (_, mut app) = open(
        Mock::sample(),
        Store::memory(Settings {
            guided: true,
            films: false,
            ..Default::default()
        }),
        false,
    );
    find(&mut app, "image inspect");
    let page = screen(&mut app);
    let title = "▷";
    let (y, line) = page
        .lines()
        .enumerate()
        .find(|(_, l)| l.contains(title))
        .unwrap();
    assert!(
        line.contains("Look up an image") && !page.contains("How to use it"),
        "{page}"
    );
    let x = line[..line.find(title).unwrap()].width();
    click(&mut app, x as u16, y as u16);
    let open = screen(&mut app);
    assert!(open.contains("Space") || open.contains("←"), "{open}");
    key(&mut app, Tab);
    paste(&mut app, "r b");
    assert!(screen(&mut app).contains("r b"));
}

#[test]
fn the_new_sandbox_shows_linux_choices_and_a_search_field() {
    let (_, mut app) = open(Mock::without_images(), Store::sample(), false);
    key(&mut app, Enter);
    let new = screen(&mut app);
    for name in [
        "Ubuntu",
        "Debian",
        "Fedora",
        "Alpine",
        "Rocky",
        "AlmaLinux",
        "openSUSE",
        "Create and start",
    ] {
        assert!(new.contains(name), "{new}");
    }
    keys(&mut app, &[Down, Left, Enter]);
    paste(&mut app, "deb");
    let found = screen(&mut app);
    assert!(found.contains("Debian") && found.contains("deb"), "{found}");
}

#[test]
fn suggestions_fill_the_image_reference_without_running_the_command() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "image inspect");
    key(&mut app, F(7));
    paste(&mut app, "deb");
    let page = screen(&mut app);
    assert!(
        page.contains("Debian")
            && page.contains("Download")
            && page.contains("firecrab image inspect debian:"),
        "{page}"
    );
    key(&mut app, Enter);
    let preview = screen(&mut app);
    assert!(
        mock.lines().is_empty() && preview.contains("firecrab image inspect debian:"),
        "{preview}"
    );
}

#[test]
fn the_smallest_screen_reaches_the_guest_groups_from_search() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 40, 12);
    keys(&mut app, &[Char('/'), End, Enter, End, Up, Up, Up]);
    let page = text(&draw(&mut app, 40, 12));
    assert!(
        page.contains("Linux apps") && page.contains("Containers"),
        "{page}"
    );
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 40, 12));
    assert!(page.contains("Installed"), "{page}");
}

#[test]
fn clicking_a_linux_card_selects_the_displayed_template() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "vm create");
    key(&mut app, F(7));
    let page = screen(&mut app);
    let (y, line) = page
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("[Debian 13]"))
        .unwrap();
    let x = line.split_once("[Debian 13]").unwrap().0.width();
    click(&mut app, x as u16, y as u16);
    let page = screen(&mut app);
    assert!(page.contains("--template debian-13"), "{page}");
}

#[test]
fn the_first_available_template_is_ready_and_a_missing_name_keeps_run_off() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "vm create");
    key(&mut app, F(7));
    let page = text(&draw(&mut app, 130, 32));
    assert!(page.contains("--template ubuntu-26.04"), "{page}");
    assert!(page.contains("Options "));
    keys(&mut app, &[Down, Down, Enter]);
    let page = text(&draw(&mut app, 130, 32));
    assert!(
        page.contains("Memory 4 GB") && !page.contains("(MiB) 4 GB"),
        "{page}"
    );
    keys(
        &mut app,
        &[Up, Backspace, Backspace, Backspace, Backspace, Backspace],
    );
    let missing = screen(&mut app);
    assert!(
        missing.contains("Enter a value.") && !missing.contains("Enter Create a sandbox"),
        "{missing}"
    );
    keys(&mut app, &[Down, Enter]);
    let hidden = screen(&mut app);
    assert!(
        hidden.contains("!Name") && !hidden.contains("Enter Create a sandbox"),
        "{hidden}"
    );
    key(&mut app, Up);
    assert!(screen(&mut app).contains("Enter a value."));
    control(&mut app, Enter);
    assert!(mock.lines().is_empty());
}

#[test]
fn the_sandbox_image_menu_shows_the_alias_and_keeps_a_used_image() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 120, 32);
    keys(
        &mut app,
        &[
            Tab, Down, Down, Down, Down, Down, Down, Down, Down, Enter, Down, Enter,
        ],
    );
    let page = text(&draw(&mut app, 120, 32));
    assert!(
        page.contains("Ubuntu 26.04") && page.contains("ubuntu-26.04"),
        "{page}"
    );
    assert!(page.contains("dev") && page.contains("Used by"), "{page}");
}

#[test]
fn when_a_reference_is_missing_the_command_shows_what_to_enter() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "image inspect");
    let page = screen(&mut app);
    assert!(
        !page.contains("Enter a value.") && !page.contains("Enter Look up an image"),
        "{page}"
    );
    key(&mut app, Enter);
    assert!(mock.lines().is_empty());
    assert!(screen(&mut app).contains("Enter a value."));
    paste(&mut app, "debian:13");
    assert!(screen(&mut app).contains("Enter Look up an image"));
}

#[test]
fn control_seven_opens_the_same_search_as_control_slash() {
    let search = |key| {
        let (_, mut app) = main_screen();
        find(&mut app, "image inspect");
        let before = screen(&mut app);
        assert_eq!(control(&mut app, Char(key)), Some(Effect::Redraw));
        let after = screen(&mut app);
        assert_ne!(before, after);
        after
    };
    assert_eq!(search('7'), search('/'));
}

#[test]
fn the_narrowest_page_with_a_sidebar_has_room_for_the_volume_guide() {
    let (_, mut app) = main_screen();
    volumes(&mut app);
    let first = text(&draw(&mut app, 85, 34));
    if std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some() {
        assert!(first.contains("1. 볼륨은"));
    } else {
        assert!(first.contains("────"), "{first}");
        assert!(!first.contains("1. 볼륨은"), "{first}");
        key(&mut app, Char('4'));
        let next = text(&draw(&mut app, 85, 34));
        assert!(next.contains(Words::KO.t("scene.volume.step4")), "{next}");
    }
}

#[test]
fn space_pauses_the_picture_and_a_step_starts_it_again() {
    let (_, mut app) = main_screen();
    volumes(&mut app);
    app.apply(firecrab_desktop::session::Msg::ReducedMotion(false));
    let first = text(&draw(&mut app, 85, 34));
    if std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some() {
        assert!(!first.contains("Space"));
        return;
    }
    assert!(first.contains("Space 잠시 멈춤"));
    key(&mut app, Char(' '));
    assert!(text(&draw(&mut app, 85, 34)).contains("Space 재생"));
    key(&mut app, Char('2'));
    assert!(text(&draw(&mut app, 85, 34)).contains("Space 잠시 멈춤"));
    assert!(!text(&draw(&mut app, 84, 34)).contains("Space"));
}

#[test]
fn running_from_the_suggestions_uses_the_reference_in_the_preview() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "image inspect");
    paste(&mut app, "de");
    key(&mut app, F(7));
    let page = screen(&mut app);
    assert!(page.contains("firecrab image inspect debian:13"), "{page}");
    control(&mut app, Enter);
    assert_eq!(mock.lines()[0].args, ["image", "inspect", "debian:13"]);
}

#[test]
fn attaching_a_volume_preselects_an_available_volume_and_deleting_keeps_the_choice_open() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "volume attach");
    key(&mut app, F(7));
    let page = text(&draw(&mut app, 124, 32));
    assert!(page.contains("cache") && page.contains("v2"), "{page}");
    keys(&mut app, &[Esc, Esc, Esc]);
    find(&mut app, "volume delete");
    let page = screen(&mut app);
    assert!(
        !page.contains("Enter Delete a volume") && !page.contains("Enter a value."),
        "{page}"
    );
    control(&mut app, Enter);
    assert!(mock.lines().is_empty());
}

#[test]
fn a_new_default_network_is_announced_even_without_alternatives() {
    let mock = Mock::basic();
    mock.choices.lock().unwrap().networks.clear();
    let (_, mut app) = open(mock, Store::sample(), false);
    key(&mut app, Char('n'));
    assert!(text(&draw(&mut app, 106, 36)).contains("sandbox · made now"));
}

#[test]
fn c_checks_again_on_the_update_page_with_or_without_history() {
    for latest in ["0.4.4", "0.5.3"] {
        let mut mock = Mock::sample();
        mock.release.as_mut().unwrap()["latest"] = latest.into();
        let (host, mut app) = open(mock, Store::sample(), false);
        find(&mut app, "version");
        let before = host.update_reads.load(Ordering::Relaxed);
        assert!(before > 0);
        key(&mut app, Char('c'));
        assert_eq!(host.update_reads.load(Ordering::Relaxed), before + 1);
    }
}

#[test]
fn c_retries_a_service_that_did_not_answer_and_opens_chat_when_available() {
    let (host, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "service");
    app.apply(Msg::Snapshot(Err(Trouble::Other("offline".into()))));
    assert!(screen(&mut app).contains("[c] Try again"));
    let before = host.resource_reads.load(Ordering::Relaxed);
    key(&mut app, Char('c'));
    assert!(host.resource_reads.load(Ordering::Relaxed) > before);
    assert!(!screen(&mut app).contains("[c] Try again"));
    key(&mut app, Char('c'));
    assert!(screen(&mut app).contains("Claude"));
}

#[test]
fn the_update_page_keeps_release_notes_closed_until_requested() {
    let (host, mut app) = open(Mock::sample(), Store::sample(), true);
    find(&mut app, "version");
    let view = screen(&mut app);
    for expected in ["지금 버전 0.4.3", "새 버전 0.4.4", "새로운 내용"] {
        assert!(view.contains(expected), "{expected} missing");
    }
    assert!(!view.contains("Changed"));
    assert!(view.lines().any(|row| row.starts_with("  U•")));
    key(&mut app, Char('d'));
    assert!(screen(&mut app).contains("Changed"));
    key(&mut app, Char('d'));
    key(&mut app, Char('u'));
    key(&mut app, F(7));
    assert!(screen(&mut app).contains("--apply"));
    assert!(host.asked().is_empty());
}

#[test]
fn command_previews_can_be_opened_and_closed() {
    let (_, mut app) = main_screen();
    find(&mut app, "service start");
    assert!(!screen(&mut app).contains("firecrab service start"));
    key(&mut app, F(7));
    assert!(screen(&mut app).contains("firecrab service start"));
    key(&mut app, F(7));
    assert!(!screen(&mut app).contains("firecrab service start"));
}

#[test]
fn returning_from_the_boot_log_reopens_the_sandbox() {
    let (_, mut app) = open(
        sample(|s| s.vms[0].state = VmState::Error),
        Store::sample(),
        false,
    );
    keys(&mut app, &[Tab, Char('1')]);
    assert!(screen(&mut app).contains("View boot log"));
    key(&mut app, Char('o'));
    key(&mut app, F(7));
    let view = screen(&mut app);
    assert!(
        view.contains("firecrab vm logs") && view.contains('1'),
        "{view}"
    );
    keys(&mut app, &[Esc, Esc]);
    assert!(screen(&mut app).contains("View boot log"));
}

#[test]
fn a_template_change_updates_the_disk_before_the_next_step() {
    let mock = Mock::sample();
    mock.tables
        .lock()
        .unwrap()
        .get_mut("image list")
        .unwrap()
        .items
        .iter_mut()
        .find(|row| row.choice.value == "debian-13")
        .unwrap()
        .cells[3] = "20".into();
    let (_, mut app) = open(mock, Store::sample(), false);
    find(&mut app, "vm create");
    keys(&mut app, &[Tab, Tab, Right]);
    let before = text(&draw(&mut app, 80, 46));
    assert!(
        before
            .lines()
            .any(|line| line.contains("16") && line.contains("Up to 500")),
        "{before}"
    );
    keys(&mut app, &[BackTab, BackTab, Right]);
    let page = text(&draw(&mut app, 80, 46));
    let (y, row) = page
        .lines()
        .enumerate()
        .find(|(_, row)| row.contains("Up to 500"))
        .unwrap();
    assert!(row.contains("20"), "{page}");
    let x = row.split_once('+').unwrap().0.width();
    click(&mut app, x as u16, y as u16);
    let page = text(&draw(&mut app, 80, 46));
    assert!(
        page.lines()
            .any(|line| line.contains("21") && line.contains("Up to 500")),
        "{page}"
    );
}

#[test]
fn empty_optional_numbers_show_limits_in_the_terminal() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "vm update");
    keys(&mut app, &[Tab, Tab, Right]);
    let page = text(&draw(&mut app, 108, 44));
    assert!(
        page.contains("Up to 32") && page.contains("Up to 500"),
        "{page}"
    );
}

#[test]
fn the_pending_service_note_is_muted_even_with_running_sandboxes() {
    let mut mock = Mock::sample();
    mock.resources.as_mut().unwrap()["pending"] = serde_json::json!(true);
    let (_, mut app) = open(mock, Store::sample(), false);
    find(&mut app, "service resource");
    let buf = draw(&mut app, 90, 28);
    let (row, x) = text(&buf)
        .lines()
        .enumerate()
        .find_map(|(row, l)| Some((row, l.split_once(Words::EN.t("sizes.pending"))?.0.width())))
        .unwrap();
    let at = (x as u16, row as u16);
    assert!(buf[at].modifier.contains(Modifier::DIM));
    keys(&mut app, &[Tab, Down]);
    let buf = draw(&mut app, 90, 28);
    assert!(text(&buf).contains(&Words::EN.count("sizes.stops", 2)));
    assert!(!buf[at].modifier.contains(Modifier::DIM));
}

#[test]
fn the_service_preview_shows_exact_commands_for_both_shortcuts() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    find(&mut app, "service resource");
    let _ = screen(&mut app);
    keys(&mut app, &[Tab, Down, F(7)]);
    let page = screen(&mut app);
    assert!(
        page.lines().any(
            |line| line.contains("Enter") && line.ends_with("firecrab service resorce --cpu 7")
        ),
        "{page}"
    );
    assert!(
        page.lines().any(|line| line.contains("F8")
            && line.ends_with("firecrab service resorce --cpu 7 --apply")),
        "{page}"
    );
}
