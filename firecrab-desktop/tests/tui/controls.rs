use super::*;

#[test]
fn typing_c_in_the_provider_search_keeps_the_query_in_accounts() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    draw(&mut app, 132, 38);
    key(&mut app, Char('L'));
    for c in "/codex".chars() {
        key(&mut app, Char(c));
    }
    let page = text(&draw(&mut app, 132, 38));
    assert!(page.contains(&format!("{}  codex", Words::EN.t("ai.find_provider"))));
}

#[test]
fn the_chat_row_shows_focus_and_selection_at_both_sidebar_widths() {
    for (width, x) in [(136, 1), (95, 2)] {
        let (_, mut app) = open(Mock::sample(), Store::sample(), false);
        let style = |app: &mut Tui| draw(app, width, 32)[(x, 2)].modifier;
        let closed = style(&mut app);
        assert!(closed.contains(Modifier::REVERSED));
        keys(&mut app, &[Tab, Home, Down]);
        assert_ne!(style(&mut app), closed);
        key(&mut app, Enter);
        let open = style(&mut app);
        assert!(open.contains(Modifier::BOLD));
        assert!(!open.contains(Modifier::REVERSED));
    }
}

#[test]
fn space_and_period_show_the_menu_in_session_order() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let show = |app: &mut Tui| text(&draw(app, 130, 35));
    assert!(show(&mut app).contains("[ ●]"));
    for key in [Char(' '), Char('.')] {
        keys(&mut app, &[Tab, key]);
        let lines = show(&mut app);
        let mut last = 0;
        for label in [
            "terminal.open",
            "power.off",
            "containers.restart",
            "controls.rename",
            "icon.change",
            "controls.resources",
            "sandbox.stop_delete_menu",
        ] {
            let pos = lines[last..]
                .find(Words::EN.t(label))
                .unwrap_or_else(|| panic!("{label}: {lines}"));
            last += pos + Words::EN.t(label).len();
        }
        keys(&mut app, &[Esc, Esc]);
    }
    assert!(mock.asked().is_empty());
}

#[test]
fn the_right_button_renames_another_sandbox_without_selecting_it() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    let lines = text(&draw(&mut app, 130, 35));
    let row = lines
        .lines()
        .position(|line| line.contains("legacy"))
        .unwrap();
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: 5,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    }));
    keys(&mut app, &[Home, Down, Down, Down, Enter]);
    app.event(Event::Paste("renamed".into()));
    key(&mut app, Enter);
    assert_eq!(mock.snapshot().unwrap().vms[1].name, "renamed");
    assert!(text(&draw(&mut app, 130, 35)).contains("Ubuntu 26.04"));
}

#[test]
fn holding_space_on_a_row_only_opens_its_menu() {
    let (mock, mut app) = open(Mock::sample(), Store::sample(), false);
    keys(&mut app, &[Tab, Char(' '), Char(' '), Char(' ')]);
    let page = text(&draw(&mut app, 130, 35));
    assert!(page.contains(Words::EN.t("controls.resources")), "{page}");
    assert!(mock.asked().is_empty());
}

#[test]
fn the_menu_entry_for_the_size_keeps_an_edit_that_is_open() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    screen(&mut app);
    keys(&mut app, &[Char('e'), Down, Down, Down, Tab]);
    let edited = text(&draw(&mut app, 130, 35));
    let row = edited
        .lines()
        .position(|line| line.contains("● dev"))
        .unwrap();
    let cpu = |page: &str| {
        let line = page
            .lines()
            .find(|line| line.contains("−"))
            .unwrap_or_else(|| panic!("{page}"));
        line.split_once('−')
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .map(str::to_owned)
    };
    assert_eq!(cpu(&edited).as_deref(), Some("3"), "{edited}");
    app.event(Event::Mouse(MouseEvent {
        kind: MouseEventKind::Down(MouseButton::Right),
        column: 5,
        row: row as u16,
        modifiers: KeyModifiers::NONE,
    }));
    let menu = text(&draw(&mut app, 130, 35));
    assert!(menu.contains(Words::EN.t("controls.resources")), "{menu}");
    keys(&mut app, &[Home, Down, Down, Down, Down, Down, Down, Enter]);
    let page = text(&draw(&mut app, 130, 35));
    assert_eq!(cpu(&page).as_deref(), Some("3"), "{page}");
    key(&mut app, Down);
    assert_eq!(cpu(&text(&draw(&mut app, 130, 35))).as_deref(), Some("2"));
}

#[test]
fn the_guide_in_manage_is_optional_and_the_engine_uses_its_product_name() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    let show = |app: &mut Tui| text(&draw(app, 135, 46));
    screen(&mut app);
    keys(&mut app, &[Tab, Down, Down, Down, Down, Down, Down, Enter]);
    let page = show(&mut app);
    let header = page
        .lines()
        .find(|line| line.contains("Podbag 0.6.1"))
        .unwrap();
    assert!(header.contains("dev") && header.contains(Words::EN.t("about.what")));
    assert_eq!(page.matches("0.6.1").count(), 1);
    assert!(!page.contains("Install engine"));
    key(&mut app, F(6));
    let guide = show(&mut app);
    assert!(guide.contains(Words::EN.t("about.podbag")));
    assert!(guide.find("Podbag 0.6.1").unwrap() < guide.find(Words::EN.t("about.podbag")).unwrap());
    key(&mut app, F(6));
    let page = show(&mut app);
    let (y, heading) = page
        .lines()
        .enumerate()
        .find(|(_, line)| line.contains("web-test") && line.contains("F6"))
        .unwrap();
    let x = heading.split_once("F6").unwrap().0.width();
    click(&mut app, x as u16, y as u16);
    let other = show(&mut app);
    assert!(other.contains(Words::EN.t("about.podbag")));
    assert!(!other.contains("Podbag 0.6.1"));
    keys(&mut app, &[F(6), Char('6')]);
    let engine = show(&mut app);
    assert!(engine.contains("Podbag 0.6.1") && engine.contains("Install engine"));
}

#[test]
fn f6_opens_and_closes_the_podbag_guide_in_containers() {
    let (_, mut app) = open(Mock::sample(), Store::sample(), false);
    key(&mut app, Char('2'));
    let caption = Words::EN.t("scene.podbag.step1");
    assert!(!screen(&mut app).contains(caption));
    key(&mut app, F(6));
    assert!(screen(&mut app).contains(caption));
    let legend = text(&draw(&mut app, 135, 46));
    for name in ["about.sandbox", "about.podbag", "about.container"] {
        assert!(legend.contains(Words::EN.t(name)));
    }
    key(&mut app, F(6));
    assert!(!screen(&mut app).contains(caption));
}
