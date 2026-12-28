use super::*;
use crate::ai::{ChatId, History, Index, NewChat, Provider, Shown, Step, What};
use crate::mock::Mock;
use podbag_ui::{KeyPress, RawButton, Synthetic, testing::Harness, ui::UiView};
use std::time::SystemTime;

fn watching() -> Harness<UiView<Desktop>> {
    let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let mut h = Harness::new(UiView::new(app), 1280., 820.);
    let chat = ChatId::try_from("SampleChatWindow".to_owned()).unwrap();
    let new = NewChat::new(Provider::Claude, "Screen");
    let mut head = Head::new("1", chat.clone(), &new, SystemTime::UNIX_EPOCH);
    head.phase = ai::Phase::Working;
    let shown = Shown {
        phase: ai::Phase::Working,
        items: vec![ai::Item::Step(Step::new(
            "see",
            What::Screen(screen::ScreenAct::See),
        ))],
        ..Shown::default()
    };
    let mut index = Index::default();
    index.add(History {
        head: head.clone(),
        shown: shown.clone(),
    });
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(History { head, shown }))));
    h.click_id(Id::of(("conversation", chat)));
    h.click_id(Id::of("work"));
    assert!(h.view().app.chats.screen.watched);
    h
}

#[test]
fn hiding_the_window_or_switching_views_stops_the_sample_until_the_picture_returns() {
    let mut h = watching();
    h.window_seen(false);
    assert!(!h.view().app.chats.screen.watched);
    let now = Instant::now();
    let screens = &mut h.view_mut().app.session.ai.as_mut().unwrap().screens;
    screens.frame(now);
    assert!(!screens.frame(now + Duration::from_secs(1)));
    h.window_seen(true);
    h.click_id(Id::of("work"));
    assert!(h.view().app.chats.screen.watched);
    h.click_id(Id::of(("section", crate::nav::Section::Overview)));
    assert!(!h.view().app.chats.screen.watched);
    h.click_id(Id::of("work"));
    assert!(h.view().app.chats.screen.watched);
}

#[test]
fn losing_focus_the_page_or_the_connection_releases_every_held_input() {
    for reason in 0..4 {
        let mut h = watching();
        let id = frame_id("1");
        h.click_id(id);
        let r = h.hitbox(id).unwrap();
        let pos = Point::new(r.x + 30., r.y + 30.);
        h.inputs(
            [RawButton::Primary, RawButton::Secondary, RawButton::Middle].map(|button| {
                Synthetic::Button {
                    button,
                    down: true,
                    pos,
                }
            }),
        );
        h.press_key(KeyPress::named(NamedKey::Shift));
        match reason {
            0 => h.window_focus(false),
            1 => h.window_seen(false),
            2 => h.click_id(Id::of(("section", crate::nav::Section::Overview))),
            _ => {
                let app = &mut h.view_mut().app;
                app.chats
                    .screen
                    .disconnect(app.session.ai.as_mut().unwrap());
            }
        }
        // The sample signals a change for each key or button released.
        let screens = &mut h.view_mut().app.session.ai.as_mut().unwrap().screens;
        let now = Instant::now();
        screens.frame(now);
        screens.release("1");
        assert!(!screens.frame(now), "still held after transition {reason}");
    }
}

fn no_chat(width: f32, words: Words, holder: Holder, count: u32) -> Harness<UiView<Desktop>> {
    let mut app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, words);
    app.chats.screen.sample = Some((
        screen::Windows {
            count,
            opening: false,
            host: None,
            list: None,
        },
        holder,
    ));
    let mut h = Harness::new(UiView::new(app), width, 760.);
    h.message(Msg::Ai(ai::Msg::Catalog(Index::default())));
    h
}

#[test]
fn an_empty_screen_has_a_single_address_field_and_narrow_windows_stack_the_action() {
    for width in [400., 1280.] {
        let mut h = no_chat(width, Words::EN, Holder::Nobody, 0);
        h.click_id(Id::of("work"));
        let frame = frame_id("1");
        assert!(h.hitbox(frame_id("1").with("empty-url")).is_some());
        assert!(h.hitbox(frame.with("address")).is_none());
        assert_eq!(h.focused(), Some(frame.with("empty-url")));
        let input = h.hitbox(frame.with("empty-url")).unwrap();
        let button = h.hitbox(frame.with("open")).unwrap();
        assert!(input.w <= 320.);
        assert_eq!(input.bottom() < button.y, width < 500.);
        h.press_key(KeyPress::char("localhost:3000"));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(!h.shows(Words::EN.t("screen.input_invalid")));
    }
}

#[test]
fn an_idle_picture_has_no_status_and_control_does_not_resize_it() {
    let mut h = no_chat(1000., Words::EN, Holder::Nobody, 1);
    h.click_id(Id::of("work"));
    let id = frame_id("1");
    let before = h.hitbox(id).unwrap();
    assert!(!h.shows(Words::EN.t("ai.screen.click")));
    h.click_id(id);
    assert!(h.shows(Words::EN.t("ai.screen.keys")));
    assert_eq!(h.hitbox(id).unwrap(), before);
}

#[test]
fn a_person_can_open_an_address_while_an_agent_uses_an_empty_screen() {
    let mut h = no_chat(1280., Words::EN, Holder::Agent, 0);
    h.click_id(Id::of("work"));
    assert!(h.shows(Words::EN.t("ai.screen.new_tab")));
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_some());
}

#[test]
fn opening_shows_only_the_host_and_a_timeout_restores_the_typed_address() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 0);
    h.click_id(Id::of("work"));
    h.press_key(KeyPress::char("example.com/page?mode=short"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    let screen = &mut h.view_mut().app.chats.screen;
    let (state, _) = screen.sample.as_mut().unwrap();
    state.opening = true;
    state.host = screen::opening_host("https://reader@example.com/page?mode=short");
    h.repaint();
    assert!(h.shows("Opening example.com"));
    assert!(!h.shows("mode=short"));
    assert!(!h.shows("reader"));
    let screen = &mut h.view_mut().app.chats.screen;
    screen.sample.as_mut().unwrap().0.opening = false;
    screen.problem = Some((
        "screen.input_failed",
        Instant::now() + Duration::from_secs(6),
    ));
    h.repaint();
    assert!(h.shows(Words::EN.t("screen.input_failed")));
    assert!(h.shows("example.com/page?mode=short"));
    assert_ne!(h.focused(), Some(frame_id("1").with("empty-url")));
}

#[test]
fn opening_a_second_window_keeps_the_picture_and_disables_the_size_button() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 1);
    h.click_id(Id::of("work"));
    let frame = frame_id("1");
    assert!(h.hitbox(frame.with("size")).is_some());
    h.view_mut()
        .app
        .chats
        .screen
        .sample
        .as_mut()
        .unwrap()
        .0
        .opening = true;
    h.repaint();
    assert!(h.hitbox(frame.with("size")).is_none());
    assert!(h.hitbox(frame.with("add")).is_none());
    assert!(h.hitbox(frame).is_some());
}

#[test]
fn opening_work_with_the_keyboard_does_not_move_focus_to_the_url() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 0);
    for _ in 0..70 {
        h.tab();
        if h.focused() == Some(Id::of("work")) {
            break;
        }
    }
    assert_eq!(h.focused(), Some(Id::of("work")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_some());
    assert_ne!(h.focused(), Some(frame_id("1").with("empty-url")));
}

#[test]
fn adding_work_keeps_the_last_section_readable_in_a_narrow_window() {
    let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let mut h = Harness::with_fonts(UiView::new(app), 1280., 760., podbag_ui::load_fonts());
    let id = Id::of(("section", crate::nav::Section::Apps));
    let full = h.hitbox(id).unwrap().w;
    h.resize(400., 760.);
    assert_eq!(h.hitbox(id).unwrap().w, full);
}

#[test]
fn wide_section_names_wrap_without_shortening_or_overlapping() {
    use crate::lang::Lang;
    use crate::nav::Section;
    let ids = [
        Id::of("work"),
        Id::of(("section", Section::Overview)),
        Id::of(("section", Section::Terminal)),
        Id::of(("section", Section::Containers)),
        Id::of(("section", Section::Images)),
        Id::of(("section", Section::Apps)),
    ];
    for lang in [Lang::Ru, Lang::De] {
        let app = Desktop::new(Arc::new(Mock::sample()), Jobs::Inline, Words { lang });
        let mut h = Harness::with_fonts(UiView::new(app), 1280., 760., podbag_ui::load_fonts());
        let wide = ids.map(|id| h.hitbox(id).unwrap());
        assert!(wide.iter().all(|r| r.y == wide[0].y));
        for (width, height) in [(400., 760.), LEAST] {
            h.resize(width, height);
            let tabs = ids.map(|id| h.hitbox(id).unwrap());
            for (i, tab) in tabs.iter().enumerate() {
                assert_eq!(tab.w, wide[i].w, "{lang:?} at {width}, tab {i}");
                assert!(tab.x >= 0. && tab.right() <= width && tab.bottom() <= height);
                for other in &tabs[..i] {
                    let overlap = tab.intersect(other);
                    assert!(overlap.w == 0. || overlap.h == 0.);
                }
            }
            if width == 400. && lang == Lang::Ru {
                assert!(tabs[5].y > tabs[0].y);
            }
        }
    }
}

#[test]
fn a_window_count_alone_does_not_uncover_the_previous_picture() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 0);
    h.click_id(Id::of("work"));
    let frame = frame_id("1");
    h.view_mut()
        .app
        .chats
        .screen
        .sample
        .as_mut()
        .unwrap()
        .0
        .count = 1;
    h.repaint();
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_some());
    assert!(h.hitbox(frame).is_none());
    h.view_mut()
        .app
        .session
        .ai
        .as_mut()
        .unwrap()
        .screens
        .size("1", 800, 560);
    h.repaint();
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_none());
    assert!(h.hitbox(frame).is_some());
}

#[test]
fn the_first_picture_fades_the_opening_host_without_restoring_the_input() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 0);
    let state = &mut h.view_mut().app.chats.screen.sample.as_mut().unwrap().0;
    state.opening = true;
    state.host = Some("example.com".into());
    h.click_id(Id::of("work"));
    assert!(h.shows("Opening example.com"));
    let app = &mut h.view_mut().app;
    app.chats.screen.sample.as_mut().unwrap().0 = screen::Windows::default();
    app.session.ai.as_mut().unwrap().screens.size("1", 800, 560);
    h.repaint();
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_none());
    assert!(h.hitbox(frame_id("1")).is_some());
    assert_eq!(
        h.shows("Opening example.com"),
        !crate::settings::reduced_motion()
    );
}

#[test]
fn a_reconnected_screen_waits_for_a_click_instead_of_taking_the_keyboard() {
    let mut h = watching();
    let frame = frame_id("1");
    h.click_id(frame);
    let chat = ChatId::try_from("SampleChatWindow".to_owned()).unwrap();
    let draft = Id::of(("chat-input", "1", Some(&chat)));
    h.click_id(draft);
    let app = &mut h.view_mut().app;
    app.chats
        .screen
        .disconnect(app.session.ai.as_mut().unwrap());
    h.repaint();
    assert_eq!(h.focused(), Some(draft));
    h.click_id(frame);
    assert_eq!(h.focused(), Some(frame));
}

fn record(h: &mut Harness<UiView<Desktop>>) -> impl Fn() -> Vec<serde_json::Value> + use<> {
    h.view_mut()
        .app
        .session
        .ai
        .as_mut()
        .unwrap()
        .screens
        .record_input("1")
}

#[test]
fn the_first_click_reaches_an_active_screen_but_passing_over_it_does_not() {
    for words in [Words::EN, Words::KO] {
        let mut h = no_chat(1280., words, Holder::Agent, 1);
        let frame = frame_id("1");
        h.click_id(Id::of("work"));
        let input = record(&mut h);
        let r = h.hitbox(frame).unwrap();
        let pos = Point::new(r.x + 10., r.y + 15.);
        h.input(Synthetic::Scroll(
            pos,
            podbag_ui::ScrollDelta::Lines(0., 1.),
        ));
        assert!(input().is_empty());
        assert!(h.hitbox(frame.with("take")).is_none());
        h.click_id(frame);
        assert_eq!(h.focused(), Some(frame));
        let sent = input();
        assert_eq!(
            sent.iter()
                .filter_map(|v| v["down"].as_bool())
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert!(h.shows(words.t("ai.screen.keys")));
    }
}

#[test]
fn the_first_control_q_after_backgrounding_reaches_the_guest() {
    let mut h = watching();
    let frame = frame_id("1");
    h.click_id(frame);
    let input = record(&mut h);
    h.window_focus(false);
    h.repaint();
    h.window_focus(true);
    h.press_key(KeyPress::char("q").with_mods(podbag_ui::ModifiersState::CONTROL));
    assert!(!h.quit_requested());
    assert!(
        input()
            .iter()
            .any(|v| v["keysym"] == 113 && v["down"] == true)
    );
}

#[test]
fn option_text_reaches_the_guest_without_held_modifiers() {
    use podbag_ui::ModifiersState;
    let mut h = watching();
    h.click_id(frame_id("1"));
    let input = record(&mut h);
    h.press_key(KeyPress::named(NamedKey::Alt));
    let mut at = KeyPress::char("@").with_mods(ModifiersState::ALT);
    at.letter = Some('l');
    h.press_key(at);
    let sent = input();
    assert_eq!(sent[1]["down"], false);
    assert_eq!(sent[2]["text"], "@");
}

#[test]
fn alt_gr_releases_both_modifiers_but_a_control_shortcut_stays_a_key() {
    use podbag_ui::{
        ModifiersState,
        winit::keyboard::{KeyCode, PhysicalKey},
    };
    let mut h = watching();
    h.click_id(frame_id("1"));
    let input = record(&mut h);
    h.press_key(KeyPress::named(NamedKey::Control));
    let mut alt = KeyPress::named(NamedKey::Alt);
    alt.physical_key = Some(PhysicalKey::Code(KeyCode::AltRight));
    h.press_key(alt);
    let mut at = KeyPress::char("@").with_mods(ModifiersState::ALT | ModifiersState::CONTROL);
    at.letter = Some('q');
    h.press_key(at.clone());
    h.press_key(at);
    let sent = input();
    assert_eq!(sent[2]["down"], false);
    assert_eq!(sent[3]["down"], false);
    assert_eq!(sent[4]["text"], "@");
    assert_eq!(sent[5]["text"], "@");
    h.press_key(KeyPress::char("c").with_mods(ModifiersState::CONTROL));
    assert_eq!(input()[0]["keysym"], 99);
}

#[test]
fn paste_releases_control_before_the_first_chunk() {
    let mut h = watching();
    h.click_id(frame_id("1"));
    let input = record(&mut h);
    h.clipboard().write("hello".into());
    h.press_key(KeyPress::named(NamedKey::Control));
    h.press_key(KeyPress::shortcut('v'));
    h.view_mut()
        .app
        .session
        .ai
        .as_mut()
        .unwrap()
        .screens
        .frame(Instant::now());
    let sent = input();
    assert_eq!(sent[1]["keysym"], 0xffe3);
    assert_eq!(sent[1]["down"], false);
    assert_eq!(sent[2]["text"], "hello");
}

#[test]
fn wheel_notches_keep_fractional_motion_and_stay_within_the_guest_limit() {
    use podbag_ui::ScrollDelta::{Lines, Pixels};
    let mut h = watching();
    let frame = frame_id("1");
    h.click_id(frame);
    let rect = h.hitbox(frame).unwrap();
    let at = Point::new(rect.x + 10., rect.y + 10.);
    let input = record(&mut h);
    for delta in [
        Lines(0., -1.),
        Lines(0., -5.),
        Pixels(18., -400.),
        Pixels(18., -32.),
        Lines(0., 206.),
    ] {
        h.input(Synthetic::Scroll(at, delta));
    }
    let moves: Vec<_> = input()
        .into_iter()
        .filter_map(|v| Some((v["dx"].as_i64()?, v["dy"].as_i64()?)))
        .collect();
    assert_eq!(
        moves,
        [
            (0, 1),
            (0, 5),
            (0, 11),
            (-1, 1),
            (0, -100),
            (0, -100),
            (0, -6)
        ]
    );
}

#[test]
fn holding_enter_on_the_new_tab_cannot_open_another_window() {
    for count in [0, 1] {
        let mut h = no_chat(1280., Words::EN, Holder::Nobody, count);
        let frame = frame_id("1");
        h.click_id(Id::of("work"));
        if count > 0 {
            h.click_id(frame.with("add"));
        }
        let input = record(&mut h);
        h.press_key(KeyPress::char("한글.example"));
        let mut repeat = KeyPress::named(NamedKey::Enter);
        repeat.repeat = true;
        h.press_key(repeat);
        assert!(!input().iter().any(|v| v.get("what").is_some()));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert_eq!(
            input().iter().filter(|v| v.get("what").is_some()).count(),
            1
        );
        let screens = &h.view().app.session.ai.as_ref().unwrap().screens;
        assert_eq!(screens.windows("1").host.as_deref(), Some("한글.example"));
    }
}

#[test]
fn an_agent_opening_a_window_without_an_address_has_a_caption() {
    for words in [Words::EN, Words::KO] {
        let mut h = no_chat(1280., words, Holder::Agent, 0);
        h.view_mut()
            .app
            .chats
            .screen
            .sample
            .as_mut()
            .unwrap()
            .0
            .opening = true;
        h.click_id(Id::of("work"));
        assert!(h.shows(words.t("ai.screen.opening_any")));
        assert!(h.hitbox(frame_id("1").with("empty-url")).is_none());
    }
}

fn windows(count: u32, list: Option<Vec<screen::WindowRow>>) -> screen::Windows {
    screen::Windows {
        count,
        opening: false,
        host: None,
        list,
    }
}

fn three() -> Vec<screen::WindowRow> {
    [
        (4, "org.gnome.TextEditor", "notes.txt"),
        (5, "firefox", "localhost:3000/login"),
        (6, "", ""),
    ]
    .into_iter()
    .map(|(id, app, title)| screen::WindowRow {
        id,
        app: app.into(),
        title: title.into(),
        focused: id == 5,
    })
    .collect()
}

fn listed(holder: Holder, list: Option<Vec<screen::WindowRow>>) -> Harness<UiView<Desktop>> {
    let mut h = no_chat(
        1280.,
        Words::EN,
        holder,
        list.as_ref().map_or(1, |l| l.len() as u32),
    );
    let state = windows(list.as_ref().map_or(1, |l| l.len() as u32), list);
    h.view_mut().app.chats.screen.sample.as_mut().unwrap().0 = state.clone();
    h.click_id(Id::of("work"));
    h.view_mut()
        .app
        .session
        .ai
        .as_mut()
        .unwrap()
        .screens
        .sample_windows("1", state);
    h.repaint();
    h
}

#[test]
fn each_window_can_be_chosen_or_closed_during_an_action() {
    let strip = frame_id("1").with("windows");
    for holder in [Holder::Nobody, Holder::Agent] {
        let h = listed(holder, Some(three()));
        for id in [4_u64, 5, 6] {
            assert!(h.hitbox(strip.with(id)).is_some(), "{id}");
        }
        assert!(h.hitbox(strip.with(5_u64).with("close")).is_some());
        assert!(h.hitbox(strip.with(4_u64).with("close")).is_none());
        assert!(h.hitbox(frame_id("1").with("apps")).is_none());
        assert!(h.hitbox(frame_id("1").with("add")).is_some());
        let chip = h.hitbox(strip.with(4_u64)).unwrap();
        assert!(chip.h == 28. && chip.bottom() < h.hitbox(frame_id("1")).unwrap().y);
    }
}

#[test]
fn a_chip_shows_its_window_and_its_close_button_closes_it() {
    let mut h = listed(Holder::Agent, Some(three()));
    h.click_id(frame_id("1"));
    let input = record(&mut h);
    let strip = frame_id("1").with("windows");
    h.click_id(strip.with(4_u64));
    h.click_id(strip.with(5_u64).with("close"));
    assert_eq!(
        input(),
        [
            serde_json::json!({"id":4,"close":false}),
            serde_json::json!({"id":5,"close":true})
        ]
    );
}

#[test]
fn an_old_helper_has_no_named_window_or_app_tiles() {
    for count in [0, 1] {
        let mut h = listed(Holder::Nobody, None);
        h.view_mut()
            .app
            .chats
            .screen
            .sample
            .as_mut()
            .unwrap()
            .0
            .count = count;
        h.repaint();
        let frame = frame_id("1");
        assert!(h.hitbox(frame.with("windows").with(4_u64)).is_none());
        assert!(h.hitbox(frame.with("apps")).is_none());
        assert!(
            h.hitbox(frame.with(("tile", "org.gnome.Calculator")))
                .is_none()
        );
    }
}

#[test]
fn the_empty_sheet_opens_an_installed_app_from_its_tile() {
    let mut h = listed(Holder::Nobody, Some(vec![]));
    let frame = frame_id("1");
    assert!(h.shows(Words::EN.t("ai.screen.new_tab")));
    let tile = frame.with(("tile", "org.gnome.Calculator"));
    let field = h.hitbox(frame.with("empty-url")).unwrap();
    assert!(h.hitbox(tile).unwrap().y > field.bottom());
    assert!(h.hitbox(frame.with("more-apps")).is_none());
    let input = record(&mut h);
    h.click_id(tile);
    assert_eq!(
        input(),
        [
            serde_json::json!({"on":true}),
            serde_json::json!({"what":"org.gnome.Calculator"})
        ]
    );
    let screens = &h.view().app.session.ai.as_ref().unwrap().screens;
    assert_eq!(
        screens.windows("1").host.as_deref(),
        Some(Words::EN.t("apps_calculator_name"))
    );
}

#[test]
fn plus_replaces_the_picture_and_escape_close_and_switch_restore_it() {
    let mut h = listed(Holder::Agent, Some(three()));
    let frame = frame_id("1");
    let strip = frame.with("windows");
    let plus = frame.with("add");
    let chip = strip.with(0u64);
    for exit in 0..3 {
        let button = h.hitbox(plus).unwrap();
        assert_eq!((button.w, button.h), (28., 28.));
        assert_eq!(button.x, h.hitbox(strip.with(6u64)).unwrap().right() + 4.);
        h.click_id(plus);
        assert!(h.hitbox(plus).is_none() && h.hitbox(frame).is_none());
        assert_eq!(h.focused(), Some(frame.with("empty-url")));
        assert!(h.hitbox(chip.with("close")).is_some());
        assert!(h.shows(Words::EN.t("ai.screen.new_tab")));
        assert!(h.hitbox(frame.with("size")).is_none());
        match exit {
            0 => h.press_key(KeyPress::named(NamedKey::Escape)),
            1 => h.click_id(chip.with("close")),
            _ => h.click_id(strip.with(4u64)),
        };
        assert!(h.hitbox(frame).is_some());
    }
}

#[test]
fn the_only_new_tab_has_no_close_button_or_plus_and_filters_before_opening_an_app() {
    let mut h = listed(Holder::Nobody, Some(vec![]));
    let frame = frame_id("1");
    let chip = frame.with("windows").with(0u64);
    assert!(h.hitbox(chip).is_some());
    assert!(h.hitbox(chip.with("close")).is_none() && h.hitbox(frame.with("add")).is_none());
    h.click_id(frame.with("empty-url"));
    h.press_key(KeyPress::char("cAl"));
    assert!(
        h.hitbox(frame.with(("tile", "org.gnome.Calculator")))
            .is_some()
    );
    assert!(h.hitbox(frame.with(("tile", "gimp"))).is_none());
    let input = record(&mut h);
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(input().contains(&serde_json::json!({"what":"org.gnome.Calculator"})));
}

#[test]
fn no_match_keeps_the_field_and_the_previous_picture_and_sends_nothing() {
    let mut h = listed(Holder::Nobody, Some(three()));
    let frame = frame_id("1");
    h.click_id(frame.with("add"));
    let input = record(&mut h);
    h.press_key(KeyPress::char("no app"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows(Words::EN.t("ai.screen.no_match")));
    assert!(h.hitbox(frame.with("empty-url")).is_some());
    assert!(!input().iter().any(|v| v.get("what").is_some()));
}

#[test]
fn a_typed_address_has_a_globe_and_an_open_failure_restores_the_original_field() {
    let mut h = listed(Holder::Nobody, Some(three()));
    let frame = frame_id("1");
    h.click_id(frame.with("add"));
    h.press_key(KeyPress::char("example.com/path"));
    assert!(h.hitbox(frame.with("globe")).is_some());
    h.click_id(frame.with("globe"));
    let screen = &mut h.view_mut().app.chats.screen;
    let state = &mut screen.sample.as_mut().unwrap().0;
    state.opening = true;
    state.host = Some("example.com".into());
    h.repaint();
    assert!(h.hitbox(frame).is_some() && h.shows("example.com"));
    let screen = &mut h.view_mut().app.chats.screen;
    screen.sample.as_mut().unwrap().0.opening = false;
    screen.problem = Some((
        "screen.input_failed",
        Instant::now() + Duration::from_secs(6),
    ));
    h.repaint();
    assert!(h.shows("example.com/path") && h.shows(Words::EN.t("screen.input_failed")));
}

#[test]
fn the_plus_stays_at_the_edge_when_twelve_chips_scroll() {
    let mut rows: Vec<_> = (1..=12)
        .map(|id| screen::WindowRow {
            id,
            title: format!("Document number {id}"),
            app: "".into(),
            focused: id == 12,
        })
        .collect();
    let mut h = listed(Holder::Agent, Some(std::mem::take(&mut rows)));
    h.resize(500., 760.);
    let frame = frame_id("1");
    let plus = h.hitbox(frame.with("add")).unwrap();
    let last = h.hitbox(frame.with("windows").with(12u64)).unwrap();
    let size = h.hitbox(frame.with("size")).unwrap();
    assert!(last.right() <= plus.x && plus.right() <= size.x && size.w <= 52.);
    assert!(h.shows("Document number 12"));
}

#[test]
fn moving_on_the_sample_does_not_move_the_agents_arrow() {
    let mut screens = Screens::sample();
    screens.prepare("1");
    screens.look("1", true);
    screens.frame(Instant::now());
    screens.point("1", 27, 14);
    let View::On {
        holder, pointer, ..
    } = screens.view("1")
    else {
        panic!()
    };
    assert_eq!(holder, Holder::Agent);
    assert!(pointer.is_none_or(|p| p.who == Holder::Agent));
}

#[test]
fn tab_reaches_each_window_and_close_then_plus_and_the_new_field() {
    let mut h = listed(Holder::Agent, Some(three()));
    let frame = frame_id("1");
    let strip = frame.with("windows");
    let tab = KeyPress::named(NamedKey::Tab);
    for _ in 0..100 {
        if h.focused() == Some(strip.with(4u64)) {
            break;
        }
        h.press_key(tab.clone());
    }
    for id in [4u64, 5, 6] {
        assert_eq!(h.focused(), Some(strip.with(id)));
        h.press_key(tab.clone());
        assert_eq!(h.focused(), Some(strip.with(id).with("close")));
        h.press_key(tab.clone());
    }
    assert_eq!(h.focused(), Some(frame.with("add")));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert_eq!(h.focused(), Some(frame.with("empty-url")));
    h.press_key(tab.clone());
    assert_eq!(h.focused(), Some(frame.with("open")));
    h.press_key(tab);
    assert!(
        [
            "org.gnome.Calculator",
            "gimp",
            "libreoffice-writer",
            "org.gnome.TextEditor"
        ]
        .iter()
        .any(|id| h.focused() == Some(frame.with(("tile", id))))
    );
}

#[test]
fn selecting_a_screen_step_reveals_its_window_only_when_we_can_still_identify_it() {
    use serde_json::json;
    let mut h = watching();
    let chat = ChatId::try_from("SampleChatWindow".to_string()).unwrap();
    let input = record(&mut h);
    for (i, (name, args, title, windows, expected)) in [
        ("windows", json!({"show":4}), "", three(), Some(4)),
        ("click", json!({}), "notes.txt", three(), Some(4)),
        ("click", json!({}), "missing", three(), None),
        ("windows", json!({"show":77}), "", three(), None),
        ("windows", json!({"close":4}), "notes.txt", three(), None),
        (
            "click",
            json!({}),
            "notes.txt",
            {
                let mut list = three();
                list[2].title = "notes.txt".into();
                list
            },
            None,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let mut step = Step::new(
            i.to_string(),
            screen::tool(name, &args, &json!({"title":title})),
        );
        step.state = ai::StepState::Done;
        h.message(Msg::Ai(ai::Msg::Events {
            chat: chat.clone(),
            events: vec![ai::Event::Step(step)],
        }));
        let app = &mut h.view_mut().app;
        app.session.ai.as_mut().unwrap().screens.sample_windows(
            "1",
            screen::Windows {
                count: 3,
                list: Some(windows),
                ..Default::default()
            },
        );
        h.repaint();
        h.click_id(frame_id("1").with("add"));
        input();
        h.click_id(Id::of(("work-step", &chat, i.to_string())));
        h.repaint();
        let chosen = input()
            .into_iter()
            .filter(|v| v.get("close").is_some())
            .collect::<Vec<_>>();
        assert_eq!(
            chosen,
            expected
                .map(|id| json!({"id":id,"close":false}))
                .into_iter()
                .collect::<Vec<_>>(),
            "{i}"
        );
    }
}

#[test]
fn native_focus_loss_does_not_release_browser_input() {
    let mut screens = Screens::sample();
    screens.prepare("dev");
    let sent = screens.record_input("dev");
    screens.input("dev", Some("tab"), screen::Input::Key(42), true);
    screens.input(
        "dev",
        Some("tab"),
        screen::Input::Button("left".into()),
        true,
    );
    assert_eq!(sent().len(), 2);
    screens.key("dev", 42, true);
    screens.button("dev", "left", true);
    Device::default().release(&mut screens, "dev");
    assert!(sent().is_empty());
    screens.release_where("dev", |tab| tab == Some("tab"));
    assert_eq!(sent().len(), 2);
}

#[test]
fn preparing_a_screen_offers_one_row_of_actions_without_a_sample_picture() {
    for (w, width) in [
        (Words::EN, 735.),
        (Words::KO, 1000.),
        (
            Words {
                lang: crate::lang::Lang::Ar,
            },
            735.,
        ),
    ] {
        let mut h = no_chat(width, w, Holder::Nobody, 0);
        h.resize(width, 660.);
        h.view_mut().app.session.ai.as_mut().unwrap().screens =
            Screens::missing_screen(Need::Program, false);
        h.click_id(Id::of("work"));
        h.repaint();
        let frame = frame_id("1");
        let setup = h.hitbox(frame.with("screen.setup")).unwrap();
        let check = h.hitbox(frame.with("screen.recheck")).unwrap();
        assert_eq!(setup.y, check.y);
        assert!(setup.right() < check.x && check.right() <= width);
        assert!(h.view().app.chats.screen.device.size().is_none());
        assert!(h.shows(w.t("screen.program")));
    }
}
