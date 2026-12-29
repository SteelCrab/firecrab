use super::*;
use firecrab_desktop::ai::Provider;
use firecrab_desktop::guest::shell::Lack;
use firecrab_desktop::nav::Section;
use podbag_ui::load_fonts;
use podbag_ui::winit::event::Ime;
use std::time::{Duration, Instant};

/// The sample window whose terminals run `program` on this computer.
fn window(program: &str) -> Window {
    with(firecrab_desktop::mock::terminals(program))
}

fn with(terminals: firecrab_desktop::terminals::Terminals) -> Window {
    let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::KO);
    let mut h = Harness::with_fonts(UiView::new(app), SIZE.0, SIZE.1, load_fonts());
    h.view_mut().app.set_terminals(terminals);
    h.repaint();
    h
}

fn tab() -> Id {
    Id::of(("section", Section::Terminal))
}

fn screen(vm: &str) -> Id {
    Id::of(("terminal-screen", vm))
}

fn chip(vm: &str, key: u64) -> Id {
    Id::of(("terminals", vm)).with(key)
}

/// Paints until `text` shows: the terminals answer on their own threads.
fn wait(h: &mut Window, text: &str) {
    let until = Instant::now() + Duration::from_secs(10);
    while !h.shows(text) && !h.texts().concat().contains(text) {
        assert!(
            Instant::now() < until,
            "{text} never showed: {:?}",
            h.texts()
        );
        std::thread::sleep(Duration::from_millis(20));
        h.repaint();
    }
}

/// The shortcuts the app keeps: Cmd on a Mac, Ctrl+Shift elsewhere.
fn app_key(letter: char) -> KeyPress {
    if cfg!(target_os = "macos") {
        KeyPress::shortcut(letter)
    } else {
        KeyPress::char(&letter.to_string())
            .with_mods(ModifiersState::CONTROL | ModifiersState::SHIFT)
    }
}

fn typed(h: &mut Window, text: &str) {
    for c in text.chars() {
        h.press_key(KeyPress::char(&c.to_string()));
    }
}

#[test]
fn the_tab_opens_the_first_terminal_at_once_and_gives_it_the_keys() {
    let mut h = window("printf 'ready\\r\\n'; exec cat");
    assert!(h.shows("터미널"));
    h.click_id(tab());
    assert!(h.hitbox(chip("1", 1)).is_some());
    assert_eq!(h.focused(), Some(screen("1")));
    wait(&mut h, "ready");
    // A paint reads the chips before the screen: the title can be a paint behind the output.
    wait(&mut h, "root@dev");
    typed(&mut h, "xyz");
    wait(&mut h, "xyz");
    h.click_id(Id::of(("section", Section::Overview)));
    h.click_id(tab());
    assert!(
        h.hitbox(chip("1", 2)).is_none(),
        "the tab shows the one in use"
    );
}

#[test]
fn the_shortcut_opens_another_and_closing_the_last_offers_a_new_one() {
    let mut h = window("exec cat");
    h.click_id(tab());
    h.press_key(app_key('t'));
    assert!(h.hitbox(chip("1", 2)).is_some());
    assert_eq!(h.focused(), Some(screen("1")));
    h.press_key(app_key('w'));
    assert!(h.hitbox(chip("1", 2)).is_none());
    assert!(h.hitbox(chip("1", 1)).is_some());
    h.click_id(chip("1", 1).with("close"));
    assert!(h.hitbox(chip("1", 1)).is_none());
    assert!(h.shows(Words::KO.t("terminal.open")));
    h.click_id(Id::of(("terminal-first", "1")));
    assert!(h.hitbox(chip("1", 3)).is_some());
}

#[test]
fn the_ninth_terminal_is_refused_with_the_reason() {
    let mut h = window("exec cat");
    h.click_id(tab());
    for _ in 1..8 {
        h.click_id(Id::of(("terminal-new", "1")));
    }
    assert!(h.hitbox(chip("1", 8)).is_some());
    h.press_key(app_key('t'));
    assert!(h.hitbox(chip("1", 9)).is_none());
    assert!(h.hitbox(Id::of(("terminal-new", "1"))).is_none());
    assert!(
        h.hitbox(Id::of(("terminal-new", "1")).with("reason"))
            .is_some()
    );
}

#[test]
fn korean_is_composed_at_the_cursor_and_only_the_finished_text_is_sent() {
    let mut h = window("printf 'ready\\r\\n'; exec cat");
    h.click_id(tab());
    wait(&mut h, "ready");
    h.input(Synthetic::Ime(Ime::Preedit("하".into(), None)));
    h.repaint();
    assert!(h.shows("하"));
    let cursor = h.ime_area().unwrap();
    assert!(
        h.hitbox(screen("1"))
            .unwrap()
            .contains(Point::new(cursor.x, cursor.y))
    );
    h.input(Synthetic::Ime(Ime::Preedit("한".into(), None)));
    h.input(Synthetic::Ime(Ime::Commit("한글".into())));
    wait(&mut h, "한");
    wait(&mut h, "글");
}

#[test]
fn a_program_gets_ctrl_with_letters_and_escape() {
    let mut h = window("exec cat");
    h.click_id(tab());
    let ctrl = |c: &str| KeyPress::char(c).with_mods(ModifiersState::CONTROL);
    for key in [ctrl("k"), ctrl("q"), KeyPress::named(NamedKey::Escape)] {
        h.press_key(key);
        assert!(h.hitbox(screen("1")).is_some());
        assert!(!h.quit_requested());
    }
    assert_eq!(h.focused(), Some(screen("1")));
}

#[test]
fn an_ended_program_keeps_its_picture_and_can_open_again() {
    for (program, text) in [
        (
            "printf 'last words\\r\\n'; exit 3",
            "터미널이 끝났습니다(코드 3).",
        ),
        (
            "printf 'last words\\r\\n'; exit 255",
            "샌드박스와 연결이 끊겼습니다.",
        ),
    ] {
        let mut h = window(program);
        h.click_id(tab());
        wait(&mut h, text);
        assert!(h.shows("last words"));
        h.click_id(Id::of(("terminal-again", 1_u64)));
        assert!(h.hitbox(chip("1", 2)).is_some());
    }
}

#[test]
fn a_sandbox_that_does_not_answer_yet_is_waited_for_and_another_answer_says_why() {
    let mut h = with(firecrab_desktop::mock::terminals_lacking(Lack::Starting));
    h.click_id(tab());
    wait(&mut h, Words::KO.t("guest.starting"));
    assert!(h.hitbox(Id::of(("terminal-again", 1_u64))).is_none());
    let mut h = with(firecrab_desktop::mock::terminals_lacking(Lack::Timeout));
    h.click_id(tab());
    wait(&mut h, Words::KO.t("guest.ssh_timeout"));
    assert!(!h.shows(Words::KO.t("term.lost")));
    h.click_id(Id::of(("terminal-again", 1_u64)));
    assert!(h.hitbox(chip("1", 2)).is_some());
}

#[test]
fn the_header_of_the_terminal_tab_only_turns_the_sandbox_on_or_off() {
    let mut h = window("exec cat");
    h.click_id(Id::of(("section", Section::Apps)));
    assert!(h.hitbox(Id::of("terminal")).is_some());
    h.click_id(tab());
    assert!(h.hitbox(Id::of("terminal")).is_none());
    assert!(h.hitbox(Id::of("title-power")).is_some());
    h.click_id(Id::of(("vm", "2")));
    h.click_id(tab());
    assert!(h.hitbox(Id::of("terminal")).is_none());
    assert!(h.hitbox(Id::of("title-power")).is_some());
}

#[test]
fn the_chosen_chip_stays_whole_when_its_title_grows() {
    let mut h = window(
        r#"printf 'ready\r\n'; x=$(head -c 3); printf '\033]2;%s: ~/projects/firecrab\007' "$x"; exec cat"#,
    );
    h.resize(LEAST.0, LEAST.1);
    h.click_id(tab());
    for _ in 0..3 {
        h.click_id(Id::of(("terminal-new", "1")));
    }
    let close = chip("1", 4).with("close");
    assert_eq!(h.hitbox(close).map(|r| r.w), Some(20.));
    wait(&mut h, "ready");
    typed(&mut h, "abc");
    wait(&mut h, "abc: ~/proj");
    h.repaint();
    assert_eq!(h.hitbox(close).map(|r| r.w), Some(20.));
    let plus = h.hitbox(Id::of(("terminal-new", "1"))).unwrap();
    assert!(h.hitbox(close).unwrap().right() < plus.x);
    // The person's own scrolling stays.
    let r = h.hitbox(chip("1", 4)).unwrap();
    let at = Point::new(r.x + r.w / 2., r.y + r.h / 2.);
    h.input(Synthetic::Scroll(at, ScrollDelta::Pixels(0., 400.)));
    h.repaint();
    h.repaint();
    assert!(h.hitbox(close).is_none_or(|r| r.w < 20.));
}

#[test]
fn a_sandbox_that_is_off_turns_on_for_its_terminal() {
    let (mock, mut h) = open(Mock::sample());
    h.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    h.click_id(Id::of(("vm", "2")));
    h.click_id(tab());
    assert!(h.shows("legacy 샌드박스가 꺼져 있습니다."));
    for nothing in ["terminal-new", "terminal-window"] {
        assert!(h.hitbox(Id::of((nothing, "2"))).is_none(), "{nothing}");
    }
    h.click_id(Id::of(("terminal-first", "2")));
    assert_eq!(mock.asked(), [Action::Start("2".into())]);
    h.message(Msg::Snapshot(mock.snapshot()));
    h.repaint();
    assert!(h.hitbox(Id::of(("terminals", "2")).with(1_u64)).is_some());
}

#[test]
fn the_sign_in_offers_its_address_and_goes_back_when_it_is_done() {
    let mut h =
        window("printf 'Open https://claude.ai/oauth/authorize?code=1 to sign in\\r\\n'; exec cat");
    h.click_id(Id::of(("ai", "ai.accounts")));
    assert!(h.view_mut().app.sign_in("1", Provider::Claude));
    h.repaint();
    assert!(h.shows("Claude"));
    assert!(h.shows(Words::KO.t("term.sign_in_help")));
    let login = Id::of(("terminal-login", 1_u64));
    let until = Instant::now() + Duration::from_secs(10);
    while !h.shows("oauth") {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
        h.repaint();
    }
    h.repaint();
    assert!(h.hitbox(login).is_some());
    h.view_mut().app.signed_in("1", Provider::Claude);
    h.repaint();
    assert!(h.hitbox(chip("1", 1)).is_none());
    assert!(h.shows(Words::KO.t("ai.accounts")));
}

#[test]
fn a_narrow_window_keeps_the_strip_and_the_terminal_inside() {
    let mut h = window("printf 'ready\\r\\n'; exec cat");
    h.resize(LEAST.0, LEAST.1);
    h.click_id(tab());
    wait(&mut h, "ready");
    for _ in 0..3 {
        h.click_id(Id::of(("terminal-new", "1")));
    }
    let area = h.hitbox(screen("1")).unwrap();
    assert!(area.right() <= LEAST.0 && area.bottom() <= LEAST.1);
    let plus = h.hitbox(Id::of(("terminal-new", "1"))).unwrap();
    let window = h.hitbox(Id::of(("terminal-window", "1"))).unwrap();
    assert!(plus.right() <= window.x && window.right() <= LEAST.0);
    assert!(plus.bottom() <= area.y);
}

#[test]
fn a_sign_in_that_ended_on_screen_still_goes_back() {
    let mut h =
        window("printf 'Open https://claude.ai/oauth/authorize?code=1\\r\\n'; sleep 0.3; exit 0");
    h.click_id(Id::of(("ai", "ai.accounts")));
    assert!(h.view_mut().app.sign_in("1", Provider::Claude));
    h.repaint();
    let until = Instant::now() + Duration::from_secs(10);
    while h.hitbox(chip("1", 1)).is_some() {
        assert!(Instant::now() < until);
        std::thread::sleep(Duration::from_millis(20));
        h.repaint();
    }
    assert!(h.hitbox(tab()).is_some());
    h.view_mut().app.signed_in("1", Provider::Claude);
    h.repaint();
    assert!(
        h.hitbox(tab()).is_none(),
        "back on the page of the accounts"
    );
}

#[test]
fn korean_is_composed_where_a_program_hid_the_cursor() {
    let mut h = window("printf '\\033[?25lready\\r\\n'; exec cat");
    h.click_id(tab());
    wait(&mut h, "ready");
    h.input(Synthetic::Ime(Ime::Preedit("하".into(), None)));
    h.repaint();
    assert!(h.shows("하"));
    let cursor = h.ime_area().unwrap();
    assert!(
        h.hitbox(screen("1"))
            .unwrap()
            .contains(Point::new(cursor.x, cursor.y))
    );
}

#[test]
fn the_terminal_takes_the_keys_back_but_never_from_another_field() {
    let mut h = window("exec cat");
    h.click_id(tab());
    h.click_id(Id::of(("terminal-new", "1")));
    let r = h.hitbox(chip("1", 1)).unwrap();
    h.input(Synthetic::Move(Point::new(r.x + r.w / 2., r.y + r.h / 2.)));
    h.repaint();
    h.click_id(chip("1", 1).with("close"));
    h.repaint();
    assert_eq!(h.focused(), Some(screen("1")));
    // A sandbox that turns on for its terminal leaves the keys where the person types.
    let (mock, mut h) = open(Mock::sample());
    h.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    h.click_id(Id::of(("vm", "2")));
    h.click_id(tab());
    h.click_id(Id::of(("terminal-first", "2")));
    h.click_id(Id::of("chat-toggle"));
    let field = h.focused();
    assert!(field.is_some_and(|f| f != screen("2")), "{field:?}");
    h.message(Msg::Snapshot(mock.snapshot()));
    h.repaint();
    assert_eq!(h.focused(), field);
    // Once the chat closes, nothing else has the keys.
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.repaint();
    assert!(h.hitbox(Id::of(("terminals", "2")).with(1_u64)).is_some());
    assert_eq!(h.focused(), Some(screen("2")));
}

#[test]
fn a_terminal_that_opens_once_its_sandbox_is_on_gets_the_keys() {
    let mock = Arc::new(Mock::sample());
    let app = Desktop::new(mock.clone(), Jobs::Inline, Words::KO);
    let mut h = Harness::with_fonts(UiView::new(app), SIZE.0, SIZE.1, load_fonts());
    h.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals(
            "printf 'ready\\r\\n'; exec cat",
        ));
    h.click_id(Id::of(("vm", "2")));
    h.click_id(tab());
    h.click_id(Id::of(("terminal-first", "2")));
    h.message(Msg::Snapshot(mock.snapshot()));
    h.repaint();
    wait(&mut h, "ready");
    assert_eq!(h.focused(), Some(screen("2")));
    typed(&mut h, "xyz");
    wait(&mut h, "xyz");
}

#[test]
fn a_sandbox_that_turns_on_for_its_terminal_says_so_once() {
    let (_, mut h) = open(Mock::sample());
    h.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    h.click_id(Id::of(("vm", "2")));
    h.click_id(tab());
    let mut snapshot = Mock::sample().snapshot().unwrap();
    snapshot.vms[1].state = firecrab_desktop::host::VmState::Starting;
    h.message(Msg::Snapshot(Ok(snapshot)));
    h.repaint();
    let turning = Words::KO.t("power.turning_on");
    // The sidebar uses a dot. The header and terminal page report progress.
    let shown = h.texts().iter().filter(|t| t.starts_with(turning)).count();
    assert_eq!(shown, 2, "{:?}", h.texts());
}

/// Whether the focus ring of podbag-ui, 2 px wide and 4 px out, stands around `id`.
fn ringed(h: &Window, id: Id) -> bool {
    let at = h.hitbox(id).unwrap();
    h.scene().layers.iter().flat_map(|l| &l.overlay).any(|q| {
        q.border == 2. && (q.rect.x - (at.x - 4.)).abs() < 1. && (q.rect.w - (at.w + 8.)).abs() < 1.
    })
}

/// The key that moves the keyboard out of the terminal, as in the browser page.
fn leave_key() -> KeyPress {
    if cfg!(target_os = "macos") {
        KeyPress::named(NamedKey::Escape).with_mods(ModifiersState::CONTROL | ModifiersState::SHIFT)
    } else {
        KeyPress::named(NamedKey::F6).with_mods(ModifiersState::SHIFT)
    }
}

#[test]
fn a_key_moves_the_keyboard_out_of_the_terminal_to_its_chip() {
    let mut h = window("printf 'ready\\r\\n'; exec cat");
    h.click_id(tab());
    wait(&mut h, "ready");
    assert_eq!(h.focused(), Some(screen("1")));
    h.press_key(leave_key());
    h.repaint();
    assert_eq!(h.focused(), Some(chip("1", 1)), "{:?}", h.focused());
    assert!(
        ringed(&h, chip("1", 1)),
        "the chip shows where the keyboard went"
    );
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(
        h.focused(),
        Some(screen("1")),
        "the chip gives the keys back"
    );
}

#[test]
fn the_folder_menu_opens_a_chip_inside_even_when_the_sandbox_has_to_start_first() {
    for stopped in [false, true] {
        let (mock, mut h) = open(sample(|s| {
            if stopped {
                s.vms[0].state = VmState::Stopped;
            }
        }));
        h.view_mut()
            .app
            .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
        h.repaint();
        h.click_id(Id::of(("vm", "1")));
        choose(
            &mut h,
            of_folder("folder-menu", "work/hello"),
            of_folder("folder-terminal", "work/hello"),
        );
        assert!(mock.asked().iter().all(|a| matches!(a, Action::Start(_))));
        assert!(h.hitbox(chip("1", 1)).is_some());
        assert!(h.shows("hello"));
        assert_eq!(h.focused(), Some(screen("1")));
    }
}

#[test]
fn a_command_stays_here_when_we_leave_the_page_and_stop_ends_it() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("firecrab");
    super::program::write_program(&program, "#!/bin/sh\nprintf 'ready'; exec cat\n");
    let mut mock = Mock::sample();
    mock.program = Some(program);
    let (mock, mut h) = open(mock);
    find_command(&mut h, "shell");
    value(&mut h, "[NAME]", "dev");
    run_command(&mut h);
    wait(&mut h, "ready");
    assert_eq!(mock.outside.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(h.shows(Words::KO.t("ai.stop")));
    assert_eq!(h.focused(), Some(Id::of("command-terminal")));
    assert!(
        h.hitbox(Id::of("command-terminal")).unwrap().y - h.hitbox(Id::of("run")).unwrap().bottom()
            < 44.
    );
    h.press_key(KeyPress::named(NamedKey::Escape));
    typed(&mut h, "xyz");
    wait(&mut h, "xyz");
    h.click_id(Id::of("command-back"));
    find_command(&mut h, "shell");
    wait(&mut h, "xyz");
    h.click_id(Id::of("run"));
    wait(&mut h, Words::KO.t("command.stopped"));
    assert!(!h.shows(Words::KO.t("command.run_again")));
    assert_eq!(mock.lines().len(), 1);
}

#[test]
fn only_a_failed_start_offers_to_open_a_command_in_the_terminal_app() {
    let dir = tempfile::tempdir().unwrap();
    let mut mock = Mock::sample();
    mock.program = Some(dir.path().join("missing"));
    let (mock, mut h) = open(mock);
    find_command(&mut h, "shell");
    value(&mut h, "[NAME]", "dev");
    run_command(&mut h);
    wait(&mut h, Words::KO.t("term.window"));
    assert_eq!(mock.outside.load(std::sync::atomic::Ordering::Relaxed), 0);
    h.click_id(Id::of("command-window"));
    assert_eq!(mock.outside.load(std::sync::atomic::Ordering::Relaxed), 1);
}

#[test]
fn a_read_that_uses_a_terminal_can_be_run_again_after_it_finishes() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("firecrab");
    super::program::write_program(&program, "#!/bin/sh\nprintf 'last-line'; exit 0\n");
    let mut mock = Mock::sample();
    mock.program = Some(program);
    let (mock, mut h) = open(mock);
    // A prefilled read form can need a terminal even if the option is hidden.
    use firecrab_desktop::session::Reply;
    let mut catalog = mock.catalog().unwrap();
    let command = catalog
        .groups
        .iter_mut()
        .flat_map(|g| &mut g.commands)
        .find(|c| c.path == "vm list")
        .unwrap();
    command
        .fields
        .iter_mut()
        .find(|f| f.name == "--json")
        .unwrap()
        .value = "true".into();
    h.message(Reply::Catalog(1, Ok(catalog)).into());
    find_command(&mut h, "vm list");
    h.click_id(Id::of("run"));
    wait(&mut h, Words::KO.t("term.done"));
    wait(&mut h, "last-line");
    let count = mock.lines().len();
    assert_eq!(count, 1);
    h.message(Reply::Catalog(1, mock.catalog()).into());
    find_command(&mut h, "shell");
    find_command(&mut h, "vm list");
    assert!(h.shows(Words::KO.t("term.done")));
    assert!(h.texts().concat().contains("last-line"));
    assert_eq!(mock.lines().len(), count);
    assert!(h.shows(Words::KO.t("command.run_again")));
    assert_eq!(mock.outside.load(std::sync::atomic::Ordering::Relaxed), 0);
}

#[test]
fn opening_a_linux_terminal_app_uses_the_last_terminal_unless_its_menu_requests_a_window() {
    let (mock, mut h) = open(Mock::sample());
    h.view_mut()
        .app
        .set_terminals(firecrab_desktop::mock::terminals("exec cat"));
    h.repaint();
    h.click_id(Id::of(("section", Section::Apps)));
    h.click_id(Id::of(("launch", "1", "xterm")));
    assert_eq!(h.focused(), Some(screen("1")));
    typed(&mut h, "kept");
    wait(&mut h, "kept");
    let key = Id::of(("program", "1", "xterm"));
    h.click_id(Id::of(("manage", "app")));
    h.click_id(key.with("launch"));
    wait(&mut h, "kept");
    assert!(h.hitbox(chip("1", 2)).is_none());
    assert!(mock.asked().is_empty());
    h.click_id(Id::of(("manage", "app")));
    h.click_id(key);
    assert!(h.shows("리눅스 창으로 열기"));
    h.click_id(key.with("launch-window"));
    assert!(h.hitbox(key).is_some());
    assert!(h.hitbox(screen("1")).is_none());
    h.click_id(Id::of(("program", "1", "gimp")));
    assert!(!h.shows("리눅스 창으로 열기"));
}

#[test]
fn a_right_click_reaches_the_terminal_and_the_sidebar_menu_returns_its_focus() {
    let mut h = window(
        r"printf '\033[?1000h\033[?1006hready\r\n'; dd bs=1 count=4 2>/dev/null | od -An -tx1 | tr -d '[:space:]'; printf '\r\n'; exec cat",
    );
    h.click_id(tab());
    wait(&mut h, "ready");
    let at = h.hitbox(screen("1")).unwrap();
    h.right_click(Point::new(at.x + 22., at.y + 18.));
    wait(&mut h, "1b5b3c32");
    let row = h.hitbox(Id::of(("vm", "2"))).unwrap();
    h.right_click(Point::new(row.x + 22., row.y + 12.));
    assert!(h.hitbox(Id::of("menu-start")).is_some());
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert_eq!(h.focused(), Some(screen("1")));
}
