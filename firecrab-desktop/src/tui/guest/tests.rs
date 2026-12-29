use super::*;
use crate::{mock::Mock, session::Jobs, settings::Store, words::Words};
use ratatui::{
    Terminal,
    backend::TestBackend,
    crossterm::event::{Event, KeyEvent, KeyModifiers},
};

fn open() -> Tui {
    Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    )
}
fn draw(app: &mut Tui) {
    Terminal::new(TestBackend::new(132, 35))
        .unwrap()
        .draw(|f| app.draw(f))
        .unwrap();
}
#[test]
fn an_installed_engine_offers_its_actions_without_an_update_button() {
    let mut app = open();
    app.event(Event::Key(Char('2').into()));
    draw(&mut app);
    app.event(Event::Key(Up.into()));
    let mut term = Terminal::new(TestBackend::new(132, 35)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let screen = term
        .backend()
        .buffer()
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect::<String>();
    assert!(screen.contains("Podbag"));
    assert!(!screen.contains(Words::EN.t("command.update.name")));
}

#[test]
fn the_engine_menu_opens_storage_and_settings_for_just_this_sandbox() {
    for (label, tab) in [
        ("containers.storage", Group::Images),
        ("containers.settings", Group::Engine),
    ] {
        let mut app = open();
        app.event(Event::Key(Char('2').into()));
        draw(&mut app);
        let vm = app.session.chosen().unwrap().id.clone();
        app.event(Event::Key(Up.into()));
        let row = &app.guest.rows[app.guest.at];
        assert_eq!(row.name, "@engine");
        let steps = row.actions.iter().position(|(k, _)| *k == label).unwrap();
        app.event(Event::Key(Enter.into()));
        let Some(Dialog::Guest(menu)) = &app.dialog else {
            panic!("expected the engine menu")
        };
        let Popup::Menu { actions, .. } = menu.as_ref() else {
            panic!("expected actions")
        };
        assert_eq!(
            actions.iter().map(|(k, _)| *k).collect::<Vec<_>>(),
            [
                "containers.storage",
                "containers.settings",
                "command.update.name"
            ]
        );
        for _ in 0..steps {
            app.event(Event::Key(Down.into()));
        }
        app.event(Event::Key(Enter.into()));
        draw(&mut app);
        assert_eq!(app.nav.page(), &Page::Containers(tab));
        assert_eq!(app.guest_filter(), Some(vm.as_str()));
        if tab == Group::Engine {
            assert!(app.guest.rows.iter().any(|r| r.name == "@start"));
            app.perform(Do::Update);
            assert!(plan(&app).is_some());
        } else {
            assert!(
                app.guest
                    .rows
                    .iter()
                    .any(|r| r.actions.iter().any(|(_, a)| *a == Do::DropImage))
            );
        }
    }
}

fn review() -> Tui {
    let mut app = open();
    app.event(Event::Key(Char('2').into()));
    draw(&mut app);
    app.event(Event::Key(Char('d').into()));
    draw(&mut app);
    app
}

fn plan(app: &Tui) -> Option<Key> {
    let Dialog::Guest(p) = app.dialog.as_ref()? else {
        return None;
    };
    let Popup::Plan(k, _) = p.as_ref() else {
        return None;
    };
    Some(k.clone())
}

#[test]
fn the_control_range_in_the_terminal_updates_its_still_when_folder_support_changes() {
    use crate::session::Msg;

    let mut app = open();
    app.apply(Msg::ReducedMotion(true));
    app.event(Event::Key(Char('R').into()));
    let mut snapshot = app.session.snapshot().unwrap().clone();
    for folder in [false, true, false] {
        snapshot.abilities.folder = folder;
        app.apply(Msg::Snapshot(Ok(snapshot.clone())));
        draw(&mut app);
        let card = app.scene.as_mut().unwrap();
        assert_eq!(card.player.scene.key, "ai/ctl");
        card.seek(4);
        draw(&mut app);
        let scene = &app.scene.as_ref().unwrap().player.scene;
        assert_eq!(scene.steps[4].1 == "scene.ctl.step5", folder);
        let image = scene.at(scene.still(4));
        assert_eq!(
            image.iter().any(|s| matches!(
                s.kind,
                crate::scene::Kind::Text {
                    value: "~/work/shop",
                    ..
                }
            )),
            folder
        );
    }
}

#[test]
fn a_stop_question_does_not_cancel_an_open_plan() {
    let mut app = review();
    let key = plan(&app).unwrap();
    app.session.foreign_write("1", None);
    app.hear(Vec::new());
    draw(&mut app);
    assert_eq!(plan(&app).as_ref(), Some(&key));
    assert!(app.session.inside.question(&key).is_some());
    app.close_dialog();
    draw(&mut app);
    assert!(matches!(app.dialog, Some(Dialog::StopJob(_))));
}

#[test]
fn typing_cannot_answer_a_new_plan_or_switch_on_data_deletion() {
    for key in [Char(' '), Char('y'), Enter] {
        let mut app = review();
        let old = plan(&app).unwrap();
        let start = app.now;
        app.event_at(Event::Key(key.into()), start + Duration::from_millis(600));
        assert!(plan(&app).as_ref() == Some(&old));
        app.event_at(
            Event::Key(Char('y').into()),
            start + Duration::from_millis(800),
        );
        assert!(plan(&app).as_ref() == Some(&old));
        app.event_at(
            Event::Key(Char(' ').into()),
            start + Duration::from_millis(1100),
        );
        assert!(plan(&app).as_ref() != Some(&old));
    }
}
#[test]
fn replacing_a_plan_or_quitting_stops_the_reviewed_work() {
    for quit in [false, true] {
        let mut app = review();
        let key = plan(&app).unwrap();
        assert!(app.session.inside.question(&key).is_some());
        if quit {
            app.event(Event::Key(KeyEvent::new(Char('c'), KeyModifiers::CONTROL)));
        } else {
            app.show(Dialog::Help);
        }
        assert!(app.session.inside.question(&key).is_none());
    }
}

#[test]
fn opening_two_addresses_before_the_next_pass_keeps_both_requests() {
    let mut app = open();
    app.event(Event::Key(Char('2').into()));
    draw(&mut app);
    app.guest_key(Enter);
    app.guest_key(Down);
    app.guest_key(Enter);
    assert_eq!(app.guest.out.len(), 2);
}
#[test]
fn closing_the_one_time_card_discards_its_value() {
    let mut app = open();
    app.event(Event::Key(Char('2').into()));
    draw(&mut app);
    app.event(Event::Key(Char('a').into()));
    app.event(Event::Paste("postgr".into()));
    app.event(Event::Key(Enter.into()));
    app.event(Event::Key(Enter.into()));
    draw(&mut app);
    assert!(app.secret_visible());
    app.event(Event::Key(Char('x').into()));
    assert!(!app.secret_visible() && app.copy_secret().is_none());
}
#[test]
fn a_shell_returns_to_a_guest_page_that_can_read_again() {
    let mut app = open();
    app.event(Event::Key(Char('2').into()));
    draw(&mut app);
    app.event(Event::FocusLost);
    app.returned_from_shell();
    draw(&mut app);
    assert!(!app.covered && app.guest.read.is_some());
}
#[test]
fn every_guest_tab_sends_the_keys_in_its_hint_line_to_that_page() {
    for page in TABS
        .map(What::Podbag)
        .into_iter()
        .chain(SHELVES.map(What::Apps))
    {
        for key in [Enter, Char('a'), Char(' '), Char('r')] {
            let mut app = open();
            match page {
                What::Podbag(group) => app.nav.containers(group),
                What::Apps(shelf) => app.nav.apps(shelf),
            }
            draw(&mut app);
            if app
                .guest
                .rows
                .get(app.guest.at)
                .is_none_or(|r| r.actions.is_empty())
                && key == Enter
            {
                continue;
            }
            let effect = app.event(Event::Key(key.into()));
            assert!(effect.is_some(), "{key:?} {page:?}");
        }
    }
    for section in ['2', '3', '4'] {
        let mut app = open();
        app.event(Event::Key(Char(section).into()));
        draw(&mut app);
        assert!(matches!(
            app.event(Event::Key(Char('t').into())),
            Some(Effect::Shell { .. })
        ));
    }
}

#[test]
fn a_clipped_label_ends_in_an_ellipsis_even_before_a_wide_letter() {
    use crate::tui::screen::{NORMAL, Screen};
    use ratatui::{buffer::Buffer, layout::Rect};
    let mut buf = Buffer::empty(Rect::new(0, 0, 40, 12));
    let mut s = Screen {
        buf: &mut buf,
        left: 0,
        w: 40,
        h: 12,
        colors: crate::tui::logos::Colors::Plain,
        sample: None,
        pictures: None,
        cursor: None,
        hits: Vec::new(),
    };
    s.fit(0, 0, 7, "시작 메뉴", NORMAL);
    s.put(33, 1, "A longer line", NORMAL);
    assert_eq!(s.buf[(5, 0)].symbol(), "…");
    assert_eq!(s.buf[(39, 1)].symbol(), "…");
}

#[test]
fn a_second_install_question_keeps_the_added_terminal_row() {
    use crate::nav::Shelf;
    let mut app = open();
    app.nav.apps(Shelf::Add);
    draw(&mut app);
    for choice in ["inkscape", "calc"] {
        let pages = &mut app.session.inside;
        let act = pages
            .shelf("1")
            .known()
            .unwrap()
            .iter()
            .find(|c| c.key == choice)
            .unwrap()
            .install("en");
        pages.plan("1", act).unwrap();
        draw(&mut app);
        assert!(plan(&app).is_some());
        draw(&mut app);
        app.event_at(
            Event::Key(if choice == "inkscape" { Char('y') } else { Esc }.into()),
            app.now + Duration::from_secs(2),
        );
        draw(&mut app);
        assert_eq!(app.session.inside.added("1"), ["inkscape"]);
    }
    app.nav.apps(Shelf::Installed);
    draw(&mut app);
    assert!(app.session.inside.added("1").is_empty());
}

#[test]
fn a_shelf_search_shows_installed_and_open_after_adding_the_program() {
    use crate::nav::Shelf;
    let mut app = open();
    app.nav.apps(Shelf::Add);
    draw(&mut app);
    let pages = &mut app.session.inside;
    let hits = pages.shelf_hits("1", "spreadsheet");
    let (card, title) = hits[0].shelf.clone().unwrap();
    let key = pages
        .plan(
            "1",
            apps::Act::Shelf {
                key: card,
                language: "en".into(),
            },
        )
        .unwrap();
    assert!(pages.go(&key));
    app.guest.search = Some(Search {
        key,
        text: "spreadsheet".into(),
        found: Some(hits),
    });
    draw(&mut app);
    let row = app
        .guest
        .rows
        .iter()
        .find(|r| r.vm == "1" && r.title == title)
        .unwrap();
    assert_eq!(row.detail, Words::EN.t("apps.installed"));
    assert!(
        row.actions
            .iter()
            .any(|a| matches!(a, ("word.open", Do::App)))
    );
}

fn text(app: &mut Tui) -> String {
    let mut term = Terminal::new(TestBackend::new(132, 35)).unwrap();
    term.draw(|f| app.draw(f)).unwrap();
    let buffer = term.backend().buffer();
    buffer
        .content
        .chunks(buffer.area.width as usize)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>() + "\n")
        .collect()
}

#[test]
fn a_long_failure_is_one_sentence_in_the_row_and_its_lines_open_in_the_pager() {
    let mut app = open();
    app.event(Event::Key(Char('4').into()));
    draw(&mut app);
    let lines = (1..=20).map(|n| format!("Gtk-WARNING {n}")).collect();
    let id = "org.gnome.Calculator";
    let pages = &mut app.session.inside;
    pages.fail_launch("1", id, apps::Problem::Program(lines));
    app.guest_news();
    let screen = text(&mut app);
    assert_eq!(screen.matches("The task did not finish.").count(), 1);
    assert!(!screen.contains("Gtk-WARNING") && app.message.is_none());
    app.guest.at = app.guest.rows.iter().position(|r| r.name == id).unwrap();
    assert!(app.event(Event::Key(Char('o').into())).is_some());
    let screen = text(&mut app);
    assert!(screen.contains("What the program reported") && screen.contains("Gtk-WARNING 1\u{20}"));
    assert_eq!(
        app.event(Event::Key(Char('c').into())),
        Some(Effect::CopyOutput(
            (1..=20)
                .map(|n| format!("Gtk-WARNING {n}"))
                .collect::<Vec<_>>()
                .join("\n")
        ))
    );
    app.event(Event::Key(Esc.into()));
    assert!(!text(&mut app).contains("What the program reported"));
}

#[test]
fn the_sandbox_tab_has_no_install_rows_and_an_empty_one_goes_to_add() {
    let mut app = open();
    app.event(Event::Key(Char('4').into()));
    draw(&mut app);
    assert!(
        app.guest
            .rows
            .iter()
            .any(|r| r.name == "org.gnome.Calculator")
    );
    assert!(app.guest.rows.iter().all(|r| {
        r.actions
            .iter()
            .all(|(_, a)| !matches!(a, Do::Install | Do::InstallCard))
    }));
    let empty = Mock::sample();
    if let Ok(snapshot) = &mut *empty.state.lock().unwrap() {
        snapshot.vms[0].name = "empty".into();
    }
    let mut app = Tui::new(
        std::sync::Arc::new(empty),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    app.event(Event::Key(Char('4').into()));
    draw(&mut app);
    let row = &app.guest.rows[app.guest.at];
    assert_eq!(row.name, "@empty");
    assert!(row.actions == [("apps.add", Do::AddApps)]);
    app.event(Event::Key(Enter.into()));
    assert_eq!(app.nav.page(), &Page::Apps(Shelf::Add));
    assert_eq!(app.nav.filter(), Some("1"));
}

#[test]
fn a_different_host_keeps_the_previous_container_and_scroll_position() {
    let mut app = open();
    app.guest.places.insert(
        Some("1".into()),
        Place {
            vm: "1".into(),
            name: "db".into(),
            detail: Some(Do::Logs),
            offset: 4,
        },
    );
    let mut other = app.session.snapshot().unwrap().clone();
    other.vms.retain(|v| v.id != "1");
    app.apply(crate::session::Msg::Snapshot(Ok(other)));
    let saved = &app.guest.places[&Some("1".into())];
    assert_eq!(saved.name, "db");
    assert_eq!(saved.offset, 4);
}

#[test]
fn terminal_apps_offer_the_sandbox_shell_first_and_the_linux_window_second() {
    let mut app = open();
    app.nav.apps(Shelf::Installed);
    draw(&mut app);
    let at = app
        .guest
        .rows
        .iter()
        .position(|row| row.name == "xterm")
        .unwrap();
    let row = &app.guest.rows[at];
    assert!(
        row.actions
            .starts_with(&[("word.open", Do::Shell), ("apps.open_window", Do::App)])
    );
    let id = row.vm.clone();
    app.guest.at = at;
    assert!(matches!(app.guest_key(Enter), Some(Effect::Shell{vm,folder:None,..}) if vm == id));
}

#[test]
fn leaving_a_package_check_does_not_open_a_late_sheet() {
    for next in [Some("2"), None] {
        let mut app = open();
        app.nav.apps(Shelf::Add);
        draw(&mut app);
        let key = app
            .session
            .inside
            .plan("1", apps::Act::Install("foot".into()))
            .unwrap();
        if let Some(vm) = next {
            app.nav.narrow_to(Some(vm));
        } else {
            app.guest_key(Esc);
        }
        draw(&mut app);
        assert!(app.session.inside.question(&key).is_none());
        assert!(plan(&app).is_none());
    }
}

#[test]
fn container_memory_stays_editable_until_it_is_valid() {
    for value in ["-1", "512MiB", "4294967296", "0", "1.5", "+1", " ", "1e2"] {
        let mut app = open();
        app.entry("1", Add::New, "nginx");
        for key in [Tab, Tab, Tab, Tab, End] {
            app.popup_guest(key);
        }
        for _ in 0..10 {
            app.popup_guest(Backspace);
        }
        app.paste_guest(value);
        app.popup_guest(Enter);
        let Some(Dialog::Guest(panel)) = &app.dialog else {
            panic!("accepted {value}");
        };
        let Popup::Edit(entry) = panel.as_ref() else {
            panic!("lost the draft");
        };
        assert_eq!(entry.values[entry.field - 1].text, value);
        assert_eq!(entry.error.as_deref(), Some(Words::EN.t("guest.invalid")));
        for _ in value.chars() {
            app.popup_guest(Backspace);
        }
        app.paste_guest("256");
        app.popup_guest(Enter);
        assert!(!app.guest_editing());
    }
}

#[test]
fn container_ports_reject_a_sign_and_an_out_of_range_value() {
    for value in ["+1234", "-1", "65536", "0", "1e2"] {
        let mut app = open();
        app.entry("1", Add::New, "nginx");
        for key in [Tab, Tab, End] {
            app.popup_guest(key);
        }
        for _ in 0..5 {
            app.popup_guest(Backspace);
        }
        app.paste_guest(value);
        app.popup_guest(Enter);
        assert!(app.guest_editing(), "accepted {value}");
    }
}
