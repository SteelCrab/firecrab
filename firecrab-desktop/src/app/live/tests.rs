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
        holder: Holder::Agent,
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
    assert!(h.view().app.chats.screen.watched);
    h.click_id(Id::of(("work-view", "scene.ctl.file")));
    assert!(!h.view().app.chats.screen.watched);
    h.click_id(Id::of(("work-view", "scene.all.screen")));
    assert!(h.view().app.chats.screen.watched);
}

#[test]
fn losing_focus_the_page_or_the_connection_releases_every_held_input() {
    for reason in 0..4 {
        let mut h = watching();
        let id = frame_id("1");
        h.click_id(id.with("take"));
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
            2 => h.click_id(Id::of(("work-view", "scene.ctl.file"))),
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
        assert!(h.shows(Words::EN.t("ai.screen.empty")));
        assert!(h.shows(Words::EN.t("ai.screen.nobody")));
        assert!(h.shows(Words::EN.t("ai.work.start")));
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
fn an_agent_with_an_empty_screen_leaves_the_person_only_the_title_and_takeover() {
    let mut h = no_chat(1280., Words::EN, Holder::Agent, 0);
    h.click_id(Id::of("work"));
    assert!(h.shows(Words::EN.t("ai.screen.empty")));
    assert!(!h.shows(Words::EN.t("ai.screen.empty_help")));
    assert!(h.hitbox(frame_id("1").with("empty-url")).is_none());
    assert!(h.hitbox(frame_id("1").with("take")).is_some());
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
fn opening_a_second_window_keeps_the_picture_and_reserves_the_button_width() {
    let mut h = no_chat(1280., Words::EN, Holder::Nobody, 1);
    h.click_id(Id::of("work"));
    let frame = frame_id("1");
    let before = h.hitbox(frame.with("size")).unwrap();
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
    assert_eq!(h.hitbox(frame.with("size")), Some(before));
    assert!(!h.shows(Words::EN.t("ai.screen.address")));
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
    assert!(h.shows(Words::EN.t("ai.screen.empty")));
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
    assert!(h.shows(Words::EN.t("ai.screen.empty")));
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
    assert!(!h.shows(Words::EN.t("ai.screen.empty")));
    assert!(h.hitbox(frame).is_some());
}

#[test]
fn the_first_picture_fades_the_opening_host_without_showing_the_empty_title() {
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
    assert!(!h.shows(Words::EN.t("ai.screen.empty")));
    assert_eq!(
        h.shows("Opening example.com"),
        !crate::settings::reduced_motion()
    );
}

#[test]
fn a_reconnected_screen_waits_for_a_click_instead_of_taking_the_keyboard() {
    let mut h = watching();
    let frame = frame_id("1");
    h.click_id(frame.with("take"));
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
fn a_viewer_can_take_control_from_another_place_but_cannot_type_before_that() {
    for words in [Words::EN, Words::KO] {
        let mut h = no_chat(1280., words, Holder::Person, 1);
        let frame = frame_id("1");
        h.click_id(Id::of("work"));
        assert!(h.shows(words.t("ai.screen.other")));
        assert!(h.hitbox(frame.with("address")).is_none());
        assert!(h.hitbox(frame.with("give")).is_none());
        h.click_id(frame.with("take"));
        assert!(h.hitbox(frame.with("give")).is_some());
        assert_eq!(h.focused(), Some(frame));
    }
}

#[test]
fn the_first_control_q_after_backgrounding_reaches_the_guest() {
    let mut h = watching();
    let frame = frame_id("1");
    h.click_id(frame.with("take"));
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
    h.click_id(frame_id("1").with("take"));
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
    h.click_id(frame_id("1").with("take"));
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
    h.click_id(frame_id("1").with("take"));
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
    h.click_id(frame.with("take"));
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
fn holding_enter_in_either_address_field_cannot_open_another_window() {
    for count in [0, 1] {
        let mut h = no_chat(1280., Words::EN, Holder::Nobody, count);
        let frame = frame_id("1");
        h.click_id(Id::of("work"));
        if count > 0 {
            h.click_id(frame.with("address"));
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
fn the_strip_has_a_chip_per_window_and_only_a_free_screen_can_switch_or_close() {
    let strip = frame_id("1").with("windows");
    for holder in [Holder::Nobody, Holder::Agent, Holder::Person] {
        let h = listed(holder, Some(three()));
        for id in [4_u64, 5, 6] {
            assert!(h.hitbox(strip.with(id)).is_some(), "{id}");
        }
        let free = holder == Holder::Nobody;
        assert_eq!(h.hitbox(strip.with(5_u64).with("close")).is_some(), free);
        assert!(h.hitbox(strip.with(4_u64).with("close")).is_none());
        assert_eq!(h.hitbox(frame_id("1").with("apps")).is_some(), free);
        let chip = h.hitbox(strip.with(4_u64)).unwrap();
        assert!(chip.h == 28. && chip.bottom() < h.hitbox(frame_id("1")).unwrap().y);
    }
}

#[test]
fn a_chip_shows_its_window_and_its_close_button_closes_it() {
    let mut h = listed(Holder::Person, Some(three()));
    h.click_id(frame_id("1").with("take"));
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
fn an_old_helper_shows_no_strip_and_offers_no_apps() {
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
fn the_empty_sheet_opens_an_installed_app_from_its_tile_or_the_menu() {
    let mut h = listed(Holder::Nobody, Some(vec![]));
    let frame = frame_id("1");
    assert!(h.shows(Words::EN.t("ai.screen.empty_help")));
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
fn the_open_app_button_lists_the_installed_apps_with_their_names() {
    let mut h = listed(Holder::Nobody, Some(three()));
    let button = frame_id("1").with("apps");
    h.click_id(button);
    assert!(h.shows("GIMP"));
    let input = record(&mut h);
    h.click_id(button.with("gimp"));
    assert!(input().contains(&serde_json::json!({"what":"gimp"})));
    assert!(!h.shows("LibreOffice Writer"));
}
