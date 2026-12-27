use super::*;
use ai::screen::ScreenAct;

fn screen() -> Window {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1280., 820.);
    load(&mut h, running());
    events(
        &mut h,
        vec![Event::Step(ai::Step::new(
            "look",
            What::Screen(ScreenAct::See),
        ))],
    );
    h
}

fn frame() -> Id {
    Id::of(("screen", "1"))
}
fn take() -> Id {
    frame().with("take")
}
fn give() -> Id {
    frame().with("give")
}

#[test]
fn a_picture_press_never_takes_control_and_only_the_button_focuses_the_screen() {
    let mut h = screen();
    assert!(h.hitbox(take()).is_some());
    h.click_id(frame());
    assert!(h.hitbox(take()).is_some());
    assert!(h.hitbox(give()).is_none());
    h.click_id(take());
    assert_eq!(h.focused(), Some(frame()));
    assert!(h.shows(Words::EN.t("scene.work.mine")));
    assert!(h.shows(Words::EN.t("ai.screen.trust")));
    h.window_focus(false);
    assert!(h.hitbox(give()).is_some());
    h.window_focus(true);
    h.click_id(give());
    assert!(h.hitbox(take()).is_some());
    h.view_mut()
        .app
        .advance_chats(std::time::Instant::now() + std::time::Duration::from_millis(50));
    h.repaint();
    assert!(!h.shows(Words::EN.t("scene.work.mine")));
}

#[test]
fn a_chosen_work_view_stays_put_when_the_agent_touches_the_screen() {
    let mut h = screen();
    let file = Id::of(("work-view", "scene.ctl.file"));
    let screen = Id::of(("work-view", "scene.all.screen"));
    assert!(h.hitbox(frame()).is_some());
    h.click_id(file);
    events(
        &mut h,
        vec![Event::Step(ai::Step::new(
            "type",
            What::Screen(ScreenAct::Type),
        ))],
    );
    assert!(h.hitbox(frame()).is_none());
    h.click_id(screen);
    assert!(h.hitbox(frame()).is_some());
}

#[test]
fn blocking_the_screen_removes_its_tab_and_stops_sending_input() {
    let mut h = screen();
    h.click_id(take());
    let mut rights = ai::Rights::default();
    rights[ai::Reach::Screen] = ai::Rule::Block;
    h.message(Msg::Ai(ai::Msg::Rights("1".into(), rights)));
    assert!(h.hitbox(frame()).is_none());
    assert!(
        h.hitbox(Id::of(("work-view", "scene.all.screen")))
            .is_none()
    );
}

#[test]
fn the_holder_can_choose_a_size_and_open_an_address() {
    let mut h = screen();
    let size = frame().with("size");
    let address = frame().with("address");
    assert!(h.hitbox(size).is_none());
    assert!(h.hitbox(address).is_none());
    h.click_id(take());
    h.click_id(size);
    assert!(h.shows("390 × 844"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    h.click_id(address);
    h.press_key(KeyPress::char("https://example.org"));
    assert!(h.shows("https://example.org"));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(!h.shows("https://example.org"));
}

#[test]
fn removing_a_screen_needs_a_separate_question_in_permissions() {
    let mut h = screen();
    h.click_id(Id::of(("ai", "ai.scope")));
    h.click_id(Id::of(("screen-remove", "1")));
    assert!(h.shows(&Words::EN.fill("ai.screen.remove", &[("vm", "dev")])));
    h.click_id(Id::of("cancel"));
    assert!(h.hitbox(Id::of(("screen-remove", "1"))).is_some());
}

#[test]
fn the_next_question_cannot_reuse_the_first_ones_button_or_reply() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut shown = running();
    for state in [ai::AskState::Withdrawn, ai::AskState::Open] {
        shown.items.push(Item::Ask(ai::Ask {
            id: "check".into(),
            what: What::Command {
                line: "echo demo".into(),
                folder: "/root".into(),
            },
            reach: ai::Reach::Command,
            choices: vec![ai::Choice::Once],
            always: vec![],
            state,
        }));
    }
    load(&mut h, shown);
    assert!(h.hitbox(allow()).is_none());
    let next = Id::of(("ask", id(), "check", 1usize)).with((
        "choice",
        0usize,
        Words::EN.t("scene.ctl.once"),
    ));
    assert!(h.hitbox(next).is_some());
    h.click_id(Id::of(("ai", "ai.all")));
    assert!(h.hitbox(allow()).is_none());
    assert!(h.hitbox(next).is_some());
}

#[test]
fn korean_preedit_is_local_and_disappears_on_commit_blur_and_page_change() {
    use podbag_ui::winit::event::Ime;
    let mut h = screen();
    h.click_id(take());
    let compose = Synthetic::Ime(Ime::Preedit("안녕".into(), Some((6, 6))));
    h.input(compose.clone());
    assert!(h.shows("안녕"));
    h.input(Synthetic::Text("안녕".into()));
    assert!(!h.shows("안녕"));
    h.input(compose.clone());
    h.window_focus(false);
    h.window_focus(true);
    assert!(!h.shows("안녕"));
    h.click_id(frame());
    h.input(compose.clone());
    assert!(h.shows("안녕"));
    h.click_id(Id::of(("work-view", "scene.ctl.file")));
    h.click_id(Id::of(("work-view", "scene.all.screen")));
    assert!(!h.shows("안녕"));
    assert!(h.hitbox(give()).is_some());
    h.input(compose);
    h.window_seen(false);
    h.window_seen(true);
    assert!(!h.shows("안녕"));
    assert!(h.hitbox(give()).is_some());
}

#[test]
fn a_focused_picture_keeps_escape_and_tab_but_search_stays_with_the_app() {
    let mut h = screen();
    h.click_id(take());
    for key in [
        NamedKey::Tab,
        NamedKey::Enter,
        NamedKey::Escape,
        NamedKey::ArrowRight,
    ] {
        h.press_key(KeyPress::named(key));
        h.input(Synthetic::KeyUp(KeyPress::named(key)));
        assert_eq!(h.focused(), Some(frame()));
        assert!(h.hitbox(give()).is_some());
    }
    h.press_key(KeyPress::shortcut('k'));
    assert!(h.hitbox(frame()).is_none());
}

#[test]
fn captured_screen_colours_match_the_sample_at_both_scales_in_both_themes() {
    let mut h = screen();
    let ai::screen::View::On { picture, .. } = ai::screen::Screens::sample().view("1") else {
        panic!()
    };
    for dark in [false, true] {
        h.set_dark(dark);
        let r = h.hitbox(frame()).unwrap();
        assert!((r.w / r.h - f32::from(picture.w) / f32::from(picture.h)).abs() < 0.001);
        for scale in [1., 2.] {
            let (w, _, rgba) = h.capture(scale).unwrap();
            let mut compared = 0;
            for y in (8..usize::from(picture.h) - 8).step_by(17) {
                for x in (8..usize::from(picture.w) - 8).step_by(23) {
                    let pixel = |x: usize, y: usize| {
                        let i = (y * usize::from(picture.w) + x) * 4;
                        [
                            picture.bgrx[i + 2],
                            picture.bgrx[i + 1],
                            picture.bgrx[i],
                            255,
                        ]
                    };
                    let rgb = pixel(x, y);
                    if !(y - 3..=y + 3).all(|j| (x - 3..=x + 3).all(|i| pixel(i, j) == rgb)) {
                        continue;
                    }
                    let sx =
                        ((r.x + x as f32 * r.w / f32::from(picture.w)) * scale).round() as usize;
                    let sy =
                        ((r.y + y as f32 * r.h / f32::from(picture.h)) * scale).round() as usize;
                    let start = (sy * w as usize + sx) * 4;
                    compared += usize::from(
                        rgba[start..start + 4]
                            .iter()
                            .zip(rgb)
                            .all(|(a, b)| a.abs_diff(b) <= 1),
                    );
                }
            }
            assert!(compared > 600, "{compared} matching sample points");
        }
    }
}

#[test]
fn pasting_finishes_after_the_last_chunk_and_can_be_cancelled_early() {
    let mut h = screen();
    h.click_id(take());
    let paste = frame().with("paste");
    h.clipboard().write("abc\r\n".repeat(3000));
    h.press_key(KeyPress::shortcut('v'));
    assert!(h.hitbox(paste).is_some());
    h.click_id(paste);
    assert!(h.hitbox(paste).is_none());
    h.click_id(frame());
    h.clipboard().write("hello\r\n".repeat(500));
    h.press_key(KeyPress::shortcut('v'));
    assert!(h.hitbox(paste).is_some());
    let now = std::time::Instant::now();
    for i in 0..5 {
        h.view_mut()
            .app
            .advance_chats(now + std::time::Duration::from_millis(i * 20));
    }
    h.repaint();
    assert!(h.hitbox(paste).is_none());
    h.clipboard().write("a".repeat(100 * 1024 + 1));
    h.press_key(KeyPress::shortcut('v'));
    assert!(h.shows(Words::EN.t("screen.input_failed")));
    assert!(h.hitbox(paste).is_none());
}

fn without_chats() -> Window {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.message(Msg::Ai(ai::Msg::Catalog(Index::default())));
    h
}

#[test]
fn a_running_sandbox_without_chats_opens_on_overview_and_offers_work() {
    let mut h = without_chats();
    assert!(h.hitbox(frame()).is_none());
    assert!(h.hitbox(Id::of("work")).is_some());
    let mut rights = ai::Rights::default();
    rights[ai::Reach::Screen] = ai::Rule::Block;
    h.message(Msg::Ai(ai::Msg::Rights("1".into(), rights)));
    h.click_id(Id::of("work"));
    assert!(h.hitbox(frame()).is_some());
    assert!(
        h.hitbox(Id::of(("work-view", "scene.ctl.command")))
            .is_none()
    );
    assert!(!h.shows(Words::EN.t("ai.work.empty")));
    h.click_id(Id::of("work-new-chat"));
    assert!(h.hitbox(Id::of("chat-close")).is_some());
    h.click_id(Id::of("chat-close"));
    assert!(h.hitbox(frame()).is_some());
    h.click_id(Id::of(("vm", "2")));
    assert!(h.hitbox(Id::of("work")).is_none());
}

#[test]
fn the_first_and_last_chat_change_the_work_view_in_place() {
    let mut h = without_chats();
    assert!(h.hitbox(Id::of("work")).is_some());
    h.click_id(Id::of("work"));
    let mut index = Index::default();
    let mut shown = running();
    shown.following = Some("another window".into());
    index.add(history(shown.clone()));
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(history(shown)))));
    assert!(h.hitbox(Id::of(("work-view", "scene.ctl.file"))).is_some());
    assert!(h.hitbox(Id::of("work-new-chat")).is_none());
    h.message(Msg::Ai(ai::Msg::Removed(id())));
    assert!(h.hitbox(Id::of("work-new-chat")).is_some());
    assert!(h.hitbox(frame()).is_some());
}

#[test]
fn a_refused_removal_keeps_the_question_open_with_the_reason() {
    let mut h = screen();
    h.click_id(Id::of(("ai", "ai.scope")));
    h.click_id(Id::of(("screen-remove", "1")));
    h.click_id(Id::of("confirm"));
    assert!(h.hitbox(Id::of("cancel")).is_some());
    assert!(h.shows(Words::EN.t("screen.agent_busy")));
}

#[test]
fn a_bare_address_is_accepted_by_the_top_row() {
    let mut h = screen();
    h.click_id(take());
    for address in ["example.org", "localhost:3000"] {
        h.click_id(frame().with("address"));
        h.press_key(KeyPress::char(address));
        h.press_key(KeyPress::named(NamedKey::Enter));
        assert!(!h.shows(Words::EN.t("screen.input_invalid")));
        assert_ne!(h.focused(), Some(frame().with("url")));
    }
}
