use super::*;

fn mouse(app: &mut Tui, kind: MouseEventKind, x: u16, y: u16) {
    app.event(Event::Mouse(MouseEvent {
        kind,
        column: x,
        row: y,
        modifiers: KeyModifiers::NONE,
    }));
}

#[test]
fn a_narrow_terminal_does_not_change_the_saved_width() {
    let (_, mut app) = main_screen();
    for (width, edge) in [(120, 25), (96, 25), (95, 4), (72, 4), (71, 0), (120, 25)] {
        let frame = draw(&mut app, width, 24);
        if edge == 0 {
            assert!(!text(&frame).contains('│'));
        } else {
            assert_eq!(frame[(edge, 0)].symbol(), "│", "{width}");
        }
    }
    keys(&mut app, &[Tab, Char('>')]);
    assert_eq!(draw(&mut app, 120, 24)[(27, 0)].symbol(), "│");
    key(&mut app, Char('b'));
    assert_eq!(draw(&mut app, 120, 24)[(4, 0)].symbol(), "│");
    app.event(Event::Key(KeyEvent::new(Char('b'), KeyModifiers::CONTROL)));
    assert_eq!(draw(&mut app, 120, 24)[(27, 0)].symbol(), "│");
}

#[test]
fn dragging_keeps_the_grab_offset_and_the_page_has_room() {
    let (_, mut app) = main_screen();
    draw(&mut app, 96, 24);
    mouse(&mut app, MouseEventKind::Moved, 26, 5);
    assert!(
        draw(&mut app, 96, 24)[(25, 5)]
            .modifier
            .contains(Modifier::BOLD)
    );
    click(&mut app, 26, 5);
    for (x, edge) in [(28, 27), (64, 31), (13, 4), (16, 4), (17, 21), (25, 24)] {
        mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), x, 7);
        let b = draw(&mut app, 96, 24);
        assert_eq!(b[(edge, 7)].symbol(), "│", "{x}");
        assert!(b[(edge, 7)].modifier.contains(Modifier::REVERSED));
    }
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 25, 7);
    assert!(
        !draw(&mut app, 96, 24)[(24, 7)]
            .modifier
            .contains(Modifier::REVERSED)
    );
}

#[test]
fn the_sidebar_and_the_page_have_separate_number_keys() {
    let (_, mut app) = open(Mock::interactive(), Store::sample(), true);
    let b = draw(&mut app, 120, 28);
    let home = text(&b);
    for label in [
        "Firecrab",
        "예시",
        "명령 찾기",
        "샌드박스",
        "관리",
        "컨테이너",
        "리눅스 앱",
        "메뉴",
        "개요",
        "이미지",
    ] {
        assert!(home.contains(label), "{label}\n{home}");
    }
    keys(&mut app, &[Char('2'), Tab, Char('2')]);
    assert!(text(&draw(&mut app, 120, 28)).contains("Debian 13"));
    keys(&mut app, &[Left, Char('1')]);
    assert!(!text(&draw(&mut app, 120, 28)).contains("Ubuntu 26.04"));
    key(&mut app, Char('1'));
    assert!(text(&draw(&mut app, 120, 28)).contains("Ubuntu 26.04"));
}

#[test]
fn the_menu_opens_search_and_letters_stay_in_the_input() {
    let (_, mut app) = main_screen();
    key(&mut app, Char('m'));
    assert!(screen(&mut app).contains("모든 명령"));
    keys(&mut app, &[Enter, Char('b'), Char('m')]);
    assert!(text(&draw(&mut app, 120, 28)).contains("bm"));
}
