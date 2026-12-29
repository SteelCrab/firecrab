use super::*;

#[test]
fn a_chat_becomes_a_column_at_one_hundred_and_twenty_cells() {
    let (_, mut app) = open(Mock::interactive(), Store::sample(), false);
    draw(&mut app, 119, 26);
    key(&mut app, Char('c'));
    let chat = text(&draw(&mut app, 119, 26));
    assert!(chat.contains("Claude") && !chat.contains("Connected folders"));
    let columns = text(&draw(&mut app, 120, 26));
    assert!(columns.contains("Claude") && columns.contains("Connected folders"));
    key(&mut app, Esc);
    let page = text(&draw(&mut app, 80, 24));
    assert!(page.contains("Connected folders") && !page.contains("Claude"));
}

#[test]
fn a_korean_container_list_shows_a_short_local_time() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('2'));
    let page = text(&draw(&mut app, 115, 26));
    assert!(
        page.contains("nginx")
            && page.contains("3시간")
            && !page.contains("hours")
            && !page.contains("minutes")
    );
}

#[test]
fn a_short_container_row_leaves_out_the_part_that_does_not_fit() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('2'));
    let page = text(&draw(&mut app, 40, 12));
    assert!(
        !page.contains("꺼져 있습니") && !page.contains("80  실"),
        "{page}"
    );
}

#[test]
fn a_film_names_the_thing_inside_its_frame() {
    if std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some() {
        return;
    }
    let (_, mut app) = main_screen();
    app.apply(Msg::ReducedMotion(false));
    key(&mut app, Char('/'));
    app.event(Event::Paste("image import".into()));
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 120, 32));
    assert!(
        page.lines()
            .any(|s| s.contains("docker.io") && s.matches('│').count() >= 3),
        "{page}"
    );
}

fn frame(app: &mut Tui, now: std::time::Instant, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| app.draw_at(f, now)).unwrap();
    text(terminal.backend().buffer())
}
fn at(app: &mut Tui, now: std::time::Instant, key: KeyCode) {
    app.event_at(Event::Key(key.into()), now);
}
fn asking() -> (Tui, std::time::Instant) {
    use std::time::{Duration, Instant};
    let (_, mut app) = open(Mock::interactive(), Store::sample(), false);
    let mut now = Instant::now();
    let page = frame(&mut app, now, 140, 36);
    let row = page
        .lines()
        .position(|line| line.contains("Delete"))
        .unwrap_or_else(|| panic!("{page}"));
    click(&mut app, 7, row as u16);
    for _ in 0..12 {
        now += Duration::from_millis(450);
        let page = frame(&mut app, now, 100, 30);
        if page.contains("[1] Allow once") {
            return (app, now);
        }
    }
    panic!("{}", frame(&mut app, now, 100, 30));
}

#[test]
fn a_number_typed_before_the_question_is_ready_stays_in_the_editor() {
    use std::time::Duration;
    let (mut app, now) = asking();
    at(&mut app, now + Duration::from_millis(399), Char('1'));
    at(&mut app, now + Duration::from_millis(550), Char('2'));
    let page = frame(&mut app, now + Duration::from_millis(560), 80, 24);
    assert!(
        page.contains("[1] Allow once") && page.contains("› 12"),
        "{page}"
    );
}

#[test]
fn a_shown_question_accepts_one_number_after_four_hundred_milliseconds() {
    use std::time::Duration;
    let (mut app, now) = asking();
    let t = now + Duration::from_millis(401);
    at(&mut app, t, Char('1'));
    let page = frame(&mut app, t, 80, 24);
    assert!(
        !page.contains("[1] Allow once") && page.contains("Allowed"),
        "{page}"
    );
}

#[test]
fn an_empty_enter_never_approves_and_typing_does_not_change_sandbox() {
    use std::time::Duration;
    let (mut app, now) = asking();
    let t = now + Duration::from_millis(600);
    at(&mut app, t, Enter);
    app.event_at(Event::Paste("my reply".into()), t);
    at(&mut app, t, Char('1'));
    let page = frame(&mut app, t, 80, 24);
    assert!(
        page.contains("[1] Allow once") && page.contains("my reply1"),
        "{page}"
    );
}

#[test]
fn reopening_a_chat_keeps_its_unsent_lines_and_shift_enter_adds_one() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 80, 24);
    keys(&mut app, &[Char('c'), Char('q'), Char('b')]);
    app.event(Event::Key(KeyEvent::new(Enter, KeyModifiers::SHIFT)));
    app.event(Event::Paste("한글".into()));
    keys(&mut app, &[Esc, Char('c')]);
    let page = screen(&mut app);
    assert!(page.contains("qb\n") && page.contains("한글"), "{page}");
}

#[test]
fn a_small_terminal_can_reach_every_agent_page_from_the_command_list() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 40, 12);
    keys(&mut app, &[Char('/'), End, Enter, End, Enter]);
    let accounts = text(&draw(&mut app, 40, 12));
    assert!(accounts.contains("AI accounts"), "{accounts}");
    key(&mut app, Esc);
    keys(&mut app, &[Char('/'), End, Enter, End, Up, Enter]);
    let rights = text(&draw(&mut app, 40, 12));
    assert!(rights.contains("Permissions"), "{rights}");
}

#[test]
fn the_sidebar_lists_the_agents_and_works_with_both_languages_at_all_widths() {
    for ko in [false, true] {
        let (_, mut app) = open(Mock::interactive(), Store::sample(), ko);
        let page = text(&draw(&mut app, 140, 40));
        assert!(page.contains(if ko {
            "컨트롤 범위"
        } else {
            "Permissions"
        }));
        for w in [40, 71, 72, 80, 96, 119, 120, 140, 165] {
            for h in [12, 13, 18, 24, 38] {
                draw(&mut app, w, h);
                key(&mut app, Char('c'));
                draw(&mut app, w, h);
                key(&mut app, F(4));
                draw(&mut app, w, h);
                keys(&mut app, &[Right, Down, PageDown]);
                draw(&mut app, w, h);
                keys(&mut app, &[Esc, Char('1')]);
                if w >= 120 {
                    key(&mut app, Char('c'));
                }
            }
        }
    }
}

#[test]
fn a_first_message_stays_visible_when_the_sandbox_is_off() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 80, 24);
    keys(&mut app, &[Tab, Char('2'), Char('c')]);
    app.event(Event::Paste("check the folder".into()));
    let page = screen(&mut app);
    assert!(
        page.contains("legacy")
            && page.contains("Turn on and send")
            && page.contains("check the folder"),
        "{page}"
    );
}

#[test]
fn a_query_in_the_normal_search_finds_a_chat_and_opens_it() {
    let (_, mut app) = open(Mock::interactive(), Store::sample(), false);
    let now = std::time::Instant::now();
    for i in 0..12 {
        frame(
            &mut app,
            now + std::time::Duration::from_millis(i * 500),
            110,
            33,
        );
    }
    key(&mut app, Char('/'));
    app.event(Event::Paste("checkout button".into()));
    let narrow = text(&draw(&mut app, 40, 16));
    assert!(
        narrow.contains("The ch") && !narrow.contains("�"),
        "{narrow}"
    );
    let page = text(&draw(&mut app, 110, 33));
    assert!(
        page.contains("Chat content") && page.contains("checkout button") && !page.contains("�"),
        "{page}"
    );
    key(&mut app, Enter);
    assert!(screen(&mut app).contains("Claude"));
}

#[test]
fn a_hidden_question_gets_a_fresh_delay_even_if_the_terminal_did_not_redraw() {
    use std::time::Duration;
    let (mut app, now) = asking();
    app.event_at(Event::FocusLost, now);
    let later = now + Duration::from_secs(1);
    app.event_at(Event::FocusGained, later);
    frame(&mut app, later, 80, 24);
    at(&mut app, later, Char('1'));
    let image = frame(&mut app, later, 80, 24);
    assert!(image.contains("› 1") && image.contains("[1] Allow once"));
}

#[test]
fn the_editor_can_regain_focus_beside_the_work_page() {
    let (_, mut app) = open(Mock::interactive(), Store::sample(), false);
    draw(&mut app, 146, 36);
    key(&mut app, Char('c'));
    draw(&mut app, 146, 36);
    key(&mut app, F(4));
    draw(&mut app, 146, 36);
    click(&mut app, 146 - 40 + 8, 33);
    app.event(Event::Paste("another question".into()));
    let image = text(&draw(&mut app, 146, 36));
    assert!(image.contains("› another question"));
}

#[test]
fn a_question_outside_the_chat_keeps_the_sandbox_sections_visible() {
    let (mut app, now) = asking();
    at(&mut app, now, Esc);
    let image = frame(&mut app, now, 80, 24);
    assert!(
        image.contains("Delete the data volume?")
            && image.contains("Open")
            && image.contains("Overview"),
        "{image}"
    );
}

#[test]
fn a_first_message_can_continue_after_installation_and_sign_in() {
    use std::time::{Duration, Instant};
    let mock = Mock::interactive();
    // The sample sandbox "3" has a previous Codex chat. Use a fresh chat history.
    mock.state
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .vms
        .iter_mut()
        .find(|vm| vm.id == "3")
        .unwrap()
        .id = "web-test".into();
    let (_, mut app) = open(mock, Store::sample(), false);
    let mut now = Instant::now();
    frame(&mut app, now, 80, 24);
    keys(&mut app, &[Tab, Char('3'), Char('c')]);
    app.event(Event::Key(KeyEvent::new(Char('n'), KeyModifiers::CONTROL)));
    app.event(Event::Paste("a test message".into()));
    let new_chat = frame(&mut app, now, 80, 24);
    assert!(new_chat.contains("Install"));
    at(&mut app, now, Enter);
    assert!(frame(&mut app, now, 80, 24).contains("Install Claude"));
    at(&mut app, now, Left);
    at(&mut app, now, Enter);
    for _ in 0..22 {
        now += Duration::from_secs(1);
        let image = frame(&mut app, now, 80, 24);
        if image.contains("a test message")
            && image.contains("Claude")
            && !image.contains("› a test message")
        {
            return;
        }
    }
    panic!("The pending first message did not resume");
}

#[test]
fn a_small_command_page_leaves_out_a_partial_command_path() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('/'));
    app.event(Event::Paste("image import".into()));
    key(&mut app, Enter);
    let page = text(&draw(&mut app, 40, 12));
    assert!(!page.contains("firecrab image im\n") && !page.contains("에 쓸\n"));
}
