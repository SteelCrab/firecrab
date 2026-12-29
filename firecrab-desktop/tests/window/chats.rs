use super::*;
use firecrab_desktop::ai::{
    self, ChatId, Event, Head, History, Index, Item, NewChat, Provider, Said, Shown, What,
};
use std::time::SystemTime;

fn id() -> ChatId {
    ChatId::try_from("SampleChatWindow".to_string()).unwrap()
}

fn history(shown: Shown) -> History {
    let new = NewChat::new(Provider::Claude, "a short title");
    let mut head = Head::new("1", id(), &new, SystemTime::UNIX_EPOCH);
    head.phase = shown.phase.clone();
    head.asks = shown.asks().count();
    History { head, shown }
}

fn load(h: &mut Window, shown: Shown) {
    let mut index = Index::default();
    index.add(history(shown.clone()));
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(history(shown)))));
    h.click_id(Id::of(("conversation", id())));
}

fn events(h: &mut Window, events: Vec<Event>) {
    h.message(Msg::Ai(ai::Msg::Events { chat: id(), events }));
}

fn running() -> Shown {
    Shown {
        phase: ai::Phase::Working,
        ..Shown::default()
    }
}

fn gate(command: &str) -> Event {
    Event::Interaction {
        id: "check".into(),
        reach: ai::Reach::Command,
        what: What::Command {
            line: command.into(),
            folder: "/root".into(),
        },
    }
}

fn allow() -> Id {
    Id::of(("ask", id(), "check", 0usize)).with(("choice", 0usize, Words::EN.t("scene.ctl.once")))
}

#[test]
fn agent_replies_keep_arriving_even_with_the_chat_closed() {
    let (_, mut h) = in_language(Mock::interactive(), false);
    assert!(h.wake_at().is_some());
    let now = std::time::Instant::now();
    for i in 0..5 {
        h.view_mut()
            .app
            .advance_chats(now + std::time::Duration::from_secs(i));
    }
    h.repaint();
    assert!(h.shows(Words::EN.t("ai.risk.data")) || h.shows("volume"));
}

#[test]
fn a_new_question_does_not_take_keys_from_the_composer() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let input = h.focused().unwrap();
    h.press_key(KeyPress::char("stay"));
    events(&mut h, vec![gate("printf line")]);
    assert!(h.hitbox(allow()).is_some());
    h.press_key(KeyPress::char(" here"));
    h.press_key(KeyPress::named(NamedKey::Enter).with_mods(ModifiersState::SHIFT));
    h.input(Synthetic::Text("한글".into()));
    assert_eq!(h.focused(), Some(input));
    assert!(h.shows("stay here"));
    assert!(h.shows("한글"));
    assert!(h.hitbox(allow()).is_some());
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows(Words::EN.t("ai.waiting")));
    assert!(h.hitbox(allow()).is_some());
    h.click_id(allow());
    assert!(h.hitbox(allow()).is_none());
    assert!(h.shows(Words::EN.t("ai.answer.allowed")));
    h.click_id(Id::of(("ai", "ai.all")));
    assert!(h.hitbox(allow()).is_none());
}

#[test]
fn a_question_answered_elsewhere_loses_its_button_even_between_press_and_release() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    events(&mut h, vec![gate("echo hello")]);
    let at = h.hitbox(allow()).unwrap();
    let p = Point::new(at.x + 12., at.y + 12.);
    h.input(Synthetic::Press(p));
    events(&mut h, vec![Event::Withdrawn { id: "check".into() }]);
    h.input(Synthetic::Release(p));
    assert!(h.hitbox(allow()).is_none());
    assert!(!h.shows(Words::EN.t("ai.answer.allowed")));
    assert!(h.shows(Words::EN.t("ai.answer.withdrawn")));
}

#[test]
fn the_chat_shows_the_second_command_after_two_hundred_spaces() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let command = format!("printf one{}\nprintf two", " ".repeat(200));
    events(
        &mut h,
        vec![
            Event::Title(format!("{}\u{202e}end", "a".repeat(10000))),
            Event::Text {
                id: "msg".into(),
                add: "<script>\u{1b}unsafe".into(),
            },
            gate(&command),
        ],
    );
    assert!(h.shows("printf two"));
    assert!(h.shows("<script>"));
    assert!(!h.shows("\u{202e}"));
    assert!(!h.shows("\u{1b}"));
    assert!(h.texts().iter().all(|s| s.len() < 1024));
}

#[test]
fn the_chat_explains_power_loss_exit_and_disconnection_separately() {
    for (note, expected, key) in [
        (ai::Note::Off, "dev sandbox turned off", "ai.help.turn_on"),
        (
            ai::Note::Exited(Some(7)),
            "Exit code 7",
            "containers.restart",
        ),
        (ai::Note::Lost, "connection ended", "ai.help.reconnect"),
    ] {
        let (_, mut h) = in_language(Mock::sample(), false);
        load(&mut h, running());
        events(&mut h, vec![Event::Note(note), Event::End(ai::EndOf::Lost)]);
        assert!(h.shows(expected), "{expected}");
        assert!(h.shows(Words::EN.t(key)), "{key}");
        assert!(h.hitbox(Id::of(("history", id())).with("help")).is_some());
    }
}

#[test]
fn five_thousand_items_only_draw_visible_replies_while_scrolling_and_writing() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut items = (0..4999)
        .map(|n| {
            Item::Agent(Said {
                id: n.to_string(),
                text: format!("answer-{n}"),
                cut: 0,
            })
        })
        .collect::<Vec<_>>();
    items.push(Item::Agent(Said {
        id: "last".into(),
        text: "X".repeat(200 * 1024),
        cut: 0,
    }));
    load(&mut h, Shown { items, ..running() });
    let visible = |h: &Window| {
        h.texts()
            .iter()
            .filter(|t| t.starts_with("answer-"))
            .count()
    };
    assert!(visible(&h) < 32);
    h.input(Synthetic::Scroll(
        Point::new(h.hitbox(Id::of("chat-title")).unwrap().x + 16., 76.),
        ScrollDelta::Pixels(0., 500_000.),
    ));
    assert!(h.shows("answer-0"));
    assert!((1..32).contains(&visible(&h)));
    h.press_key(KeyPress::char("new draft"));
    events(
        &mut h,
        vec![Event::Text {
            id: "last".into(),
            add: "!".into(),
        }],
    );
    assert!(h.shows("answer-0"));
    assert!(h.shows("new draft"));
    assert!(h.shows(Words::EN.t("ai.new_content")));
    assert!(visible(&h) < 32);
}

#[test]
fn a_running_chat_requires_confirmation_to_quit_or_stop_everything() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.close_window();
    assert!(!h.quit_requested());
    assert!(h.shows(&Words::EN.count("ai.all_quit", 1)));
    h.click_id(Id::of("cancel"));
    h.click_id(Id::of(("ai", "ai.all")));
    h.click_id(Id::of("ai.all.stop"));
    assert!(h.shows(&Words::EN.count("ai.all.confirm", 1)));
    h.click_id(Id::of("confirm"));
    events(&mut h, vec![Event::End(ai::EndOf::Stopped)]);
    assert!(h.shows(Words::EN.t("ai.all.empty")));
}

#[test]
fn a_new_chat_in_a_stopped_sandbox_keeps_the_request_until_it_can_send() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("vm", "2")));
    h.press_key(KeyPress::shortcut('j'));
    h.press_key(KeyPress::char("check the disk"));
    assert!(h.shows("check the disk"));
    h.click_id(Id::of(("chat-start", "2")));
    assert!(h.shows("check the disk"));
    assert!(h.hitbox(Id::of("chat-title")).is_some());
}

#[test]
fn a_missing_program_and_a_signed_out_account_offer_different_next_steps() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.click_id(Id::of(("vm", "3")));
    h.press_key(KeyPress::shortcut('j'));
    assert!(h.shows(Words::EN.t("ai.install")));
    let chip = Id::of("chat-model");
    h.click_id(chip);
    h.click_id(chip.with("add"));
    h.click_id(Id::of(("account", "3", Provider::Codex)));
    assert!(h.shows(Words::EN.t("ai.login_browser")));
}

#[test]
fn the_control_range_in_the_window_follows_folder_support_without_reopening() {
    let (mock, mut h) = in_language(Mock::sample(), false);
    h.resize(1220., 1060.);
    h.click_id(Id::of(("ai", "ai.scope")));
    let mut snapshot = mock.snapshot().unwrap();
    for folder in [true, false, true] {
        snapshot.abilities.folder = folder;
        h.message(Msg::Snapshot(Ok(snapshot.clone())));
        // With less motion, the last step ends the film. A film that was seen starts folded.
        let open = Id::of(("film-open", "ai/ctl"));
        if h.hitbox(open).is_some() {
            h.click_id(open);
        }
        h.click_id(Id::of(("film-step", "ai/ctl", 4_usize)));
        assert_eq!(h.shows("The real wall"), !folder);
        assert_eq!(h.shows("The sandbox limits access"), folder);
    }
}

fn selected_preset(h: &Window, vm: &str, i: usize) {
    let at = h.hitbox(Id::of(("preset", vm, i))).unwrap();
    assert!(
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.quads)
            .any(|q| q.rect.x == at.x
                && q.rect.y == at.y
                && (q.rect.w - at.w).abs() < 0.01
                && q.radius == 5.
                && q.border == 0.
                && q.blur == 0.
                && q.color == firecrab_desktop::look::window(false).surface)
    );
}

#[test]
fn the_permissions_table_changes_for_one_sandbox_at_a_time() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1220., 1060.);
    h.click_id(Id::of(("ai", "ai.scope")));
    h.click_id(Id::of(("preset", "1", 2usize)));
    selected_preset(&h, "1", 2);
    h.click_id(Id::of(("rule", "1", ai::Reach::Container, 2usize)));
    assert!(h.shows(ai::view::preset(None, Words::EN).0));
    h.click_id(Id::of(("vm", "2")));
    h.click_id(Id::of(("ai", "ai.scope")));
    selected_preset(&h, "2", 1);
    let at = h.hitbox(Id::of(("preset", "2", 1usize))).unwrap();
    show_tip(
        &mut h,
        Point::new(at.x + 10., at.y + 8.),
        Words::EN.t("ai.preset.ask"),
    );
}

#[test]
fn a_container_step_shows_its_image_only_after_expanding_in_the_chat() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let step = ai::Step::new(
        "restart",
        What::Container {
            kind: ai::ContainerKind::Container,
            name: "web".into(),
            act: "restart".into(),
        },
    );
    events(&mut h, vec![Event::Step(step)]);
    assert!(!h.shows("nginx:1.29"));
    h.click_id(Id::of(("work-step", id(), "restart")));
    h.repaint();
    assert!(h.shows("nginx:1.29"));
}

#[test]
fn the_new_chat_field_is_ready_without_scrolling_on_a_small_window() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(500., 460.);
    h.press_key(KeyPress::shortcut('j'));
    assert!(h.ime_enabled());
    assert!(h.hitbox(Id::of(("film-open", "ai/all"))).is_some());
}

#[test]
fn a_read_only_follower_shows_the_same_answer_without_approval_buttons() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut shown = running();
    shown.following = Some("terminal".into());
    let mut a = ai::Ask {
        id: "check".into(),
        what: What::Command {
            line: "ls".into(),
            folder: "/root".into(),
        },
        reach: ai::Reach::Command,
        choices: vec![ai::Choice::Once],
        always: vec![],
        state: ai::AskState::Open,
    };
    shown.items.push(Item::Ask(a.clone()));
    load(&mut h, shown.clone());
    assert!(h.hitbox(allow()).is_none());
    assert!(h.shows(Words::EN.t("ai.following.terminal")));
    a.state = ai::AskState::Allowed;
    shown.items = vec![Item::Ask(a)];
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(history(shown)))));
    assert!(h.shows(Words::EN.t("ai.answer.allowed")));
    assert!(h.hitbox(allow()).is_none());
}

#[test]
fn a_chat_remains_at_the_end_after_an_agent_sends_a_big_reply() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    events(
        &mut h,
        vec![
            Event::Text {
                id: "first".into(),
                add: "a\n".repeat(12000),
            },
            Event::Note(ai::Note::Program("last visible line".into())),
        ],
    );
    assert!(h.shows("last visible line"));
}

#[test]
fn a_question_on_another_page_preserves_the_window_buttons() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.set_window_frame(WindowFrame::Client { maximized: false });
    load(&mut h, running());
    h.click_id(Id::of("chat-close"));
    events(&mut h, vec![gate("printf hello")]);
    assert!(h.hitbox(Id::of("close")).is_some());
    h.click_id(Id::of(("chat-banner", id(), "check")));
    assert!(h.hitbox(allow()).is_some());
}

#[test]
fn the_tray_shows_pending_chats_and_forgets_withdrawn_questions() {
    use std::{cell::RefCell, rc::Rc};
    struct Tray(Rc<RefCell<Vec<String>>>);
    impl TrayView for Tray {
        fn show(&mut self, _: Option<&Snapshot>, _: Words) {}
        fn show_with_questions(&mut self, _: Option<&Snapshot>, _: Words, names: Vec<String>) {
            self.0.replace(names);
        }
    }
    let (_, mut h) = in_language(Mock::sample(), false);
    let pending = Rc::new(RefCell::new(Vec::new()));
    h.view_mut().app.set_tray(Box::new(Tray(pending.clone())));
    load(&mut h, running());
    events(&mut h, vec![gate("echo private")]);
    assert_eq!(pending.borrow().len(), 1);
    assert!(!pending.borrow()[0].contains("private"));
    events(&mut h, vec![Event::Withdrawn { id: "check".into() }]);
    assert!(pending.borrow().is_empty());
}

#[test]
fn a_choice_sends_the_original_option_even_when_its_display_has_changed() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let label = "a\nline";
    let query = ai::Query {
        id: "colour".into(),
        head: "Choose".into(),
        options: vec![(label.into(), String::new())],
        ..ai::Query::default()
    };
    events(
        &mut h,
        vec![Event::Interaction {
            id: "check".into(),
            reach: ai::Reach::Command,
            what: What::Question(vec![query]),
        }],
    );
    let ask = Id::of(("ask", id(), "check", 0usize));
    h.click_id(
        ask.with("colour")
            .with(("option", 0usize, ai::view::detail(label))),
    );
    assert!(h.shows(Words::EN.t("ai.send")));
    h.click_id(ask.with("reply"));
    assert!(h.shows(Words::EN.t("ai.answer.told")));
}

#[test]
fn the_terminal_stays_one_click_away_in_the_work_tab() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    assert!(h.hitbox(Id::of("terminal")).is_some());
}

#[test]
fn a_chat_docks_then_overlays_without_losing_the_draft_or_the_page() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.press_key(KeyPress::char("not sent"));
    for (width, sidebar, overlay) in [
        (1000., 212., false),
        (940., 52., false),
        (836., 52., false),
        (835., 52., true),
        (500., 52., true),
    ] {
        h.resize(width, 660.);
        let edge = h.hitbox(Id::of("sidebar-handle")).unwrap();
        assert_eq!(edge.x + 4., sidebar);
        assert_eq!(h.hitbox(Id::of("chat-shade")).is_some(), overlay);
        assert!(h.shows("not sent"));
    }
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.hitbox(Id::of("chat-close")).is_none());
    h.press_key(KeyPress::shortcut('j'));
    assert!(h.shows("not sent"));
    h.click_id(Id::of("chat-shade"));
    assert!(h.hitbox(Id::of("chat-close")).is_none());
}

#[test]
fn a_long_request_can_be_opened_and_copied_in_full_before_answering() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let command = "echo here\n".repeat(134) + "echo last";
    events(&mut h, vec![gate(&command)]);
    let ask = Id::of(("ask", id(), "check", 0usize));
    h.click_id(ask.with("expand"));
    h.click_id(ask.with("command").with("copy"));
    assert!(h.clipboard().read().is_some_and(|text| text == command));
    assert!(h.hitbox(allow()).is_some());
}

#[test]
fn picking_an_agent_does_not_move_the_composer_or_drop_the_draft() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(500., 460.);
    h.press_key(KeyPress::shortcut('j'));
    h.press_key(KeyPress::char("look here"));
    let chip = Id::of("chat-model");
    let before = h.hitbox(chip).unwrap();
    h.click_id(chip);
    assert_eq!(h.hitbox(chip), Some(before));
    let popup = h.hitbox(chip.with("menu")).unwrap();
    assert_eq!(popup.w, 272.);
    assert!(popup.bottom() <= before.y && popup.y >= 0.);
    assert!(h.shows("Claude") && h.shows("Codex"));
    h.press_key(KeyPress::named(NamedKey::ArrowUp));
    h.press_key(KeyPress::named(NamedKey::Enter));
    assert!(h.shows("GPT-6.3-Astra"));
    assert!(!h.texts().iter().any(|s| s == "max"));
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert_eq!(h.focused(), Some(chip));
    assert!(h.hitbox(chip.with("menu")).is_none());
    assert!(h.shows("look here"));
}

#[test]
fn permissions_apply_from_the_chip_and_only_the_last_row_leaves_the_chat() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.resize(735., 760.);
    let chip = Id::of(("chat-scope", "1"));
    let agent = Id::of("chat-model");
    let field = h.hitbox(Id::of(("chat-input", "1", Some(id())))).unwrap();
    let first = h.hitbox(chip).unwrap();
    assert_eq!(first.x, field.x);
    assert_eq!(h.hitbox(agent).unwrap().x - first.right(), 12.);
    h.click_id(chip);
    assert!(h.shows(Words::EN.t("ai.preset.look")));
    h.click_id(chip.with(("preset", 0usize)));
    assert_eq!(h.focused(), Some(chip));
    assert!(h.shows(Words::EN.t("scene.ctl.view")));
    assert!(h.hitbox(Id::of("chat-close")).is_some());
    h.click_id(chip);
    h.click_id(chip.with("custom"));
    selected_preset(&h, "1", 0);
    assert!(h.hitbox(Id::of("chat-close")).is_none());
}

#[test]
fn a_busy_agent_explains_why_the_model_cannot_change() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    let chip = Id::of("chat-model");
    h.click_id(chip);
    assert!(h.shows("You can change this when the reply ends."));
    assert!(h.hitbox(chip.with(Provider::Codex)).is_none());
    h.click(Point::new(227., 174.));
    assert!(h.hitbox(chip.with("menu")).is_none());
    assert!(h.hitbox(Id::of("chat-close")).is_some());
}

#[test]
fn permission_rows_align_and_explain_each_rule_on_demand() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(735., 1000.);
    h.click_id(Id::of(("ai", "ai.scope")));
    assert!(h.shows(Words::EN.t("ai.screen.password")));
    assert!(!h.shows(Words::EN.t("ai.screen.kept")));
    assert!(!h.shows(Words::EN.t("ai.scope_now")));
    let choice = |reach, i: usize| h.hitbox(Id::of(("rule", "1", reach, i))).unwrap();
    assert_eq!(
        choice(ai::Reach::Screen, 0).right(),
        choice(ai::Reach::Screen, 1).x
    );
    for i in 0..3 {
        let x = choice(ai::Reach::Command, i).x;
        for reach in ai::Reach::ALL.into_iter().skip(1) {
            assert_eq!(choice(reach, i).x, x);
        }
    }
    let labels = ai::Reach::ALL.map(|reach| ai::view::reach(reach, Words::EN).0);
    let xs = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .filter(|t| {
            t.y > choice(ai::Reach::Screen, 0).y - 4.
                && t.y < choice(ai::Reach::Sandbox, 0).bottom()
        })
        .filter(|t| t.x > 70. && labels.contains(&t.layout.text()))
        .map(|t| t.x)
        .collect::<Vec<_>>();
    assert_eq!(xs.len(), labels.len());
    assert!(xs.iter().all(|x| *x == xs[0]));
    h.click_id(Id::of("screen-info"));
    assert!(h.shows(Words::EN.t("ai.screen.kept")));
    h.click_id(Id::of("permissions-info"));
    assert!(h.shows(Words::EN.t("ai.rules.scope")));
    assert!(h.shows(Words::EN.t("ai.rules.read")));
}

#[test]
fn opening_one_ready_account_shows_its_models_and_account_actions() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1000., 1150.);
    h.click_id(Id::of(("ai", "ai.accounts")));
    assert!(!h.shows(Words::EN.t("ai.logout")));
    let p = Provider::Codex;
    h.click_id(Id::of(("account", "1", p)));
    let row = Id::of(("setup", "1", p));
    assert!(h.shows("GPT-6.3-Astra"));
    assert!(h.hitbox(row.with("logout")).is_some());
    assert!(h.hitbox(row.with("another")).is_some());
    h.click_id(Id::of(("account", "1", Provider::Claude)));
    assert!(h.hitbox(row.with("logout")).is_none());
    assert!(h.shows("Opus 5.6"));
}

#[test]
fn the_question_banner_names_the_sandbox_and_reserves_room_for_its_dot() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.click_id(Id::of("chat-close"));
    h.click_id(Id::of(("ai", "ai.scope")));
    h.resize(735., 760.);
    let tab = Id::of(("vm", "1"));
    let active = h.hitbox(tab).unwrap();
    events(&mut h, vec![gate("printf hello")]);
    let banner = h.hitbox(Id::of(("chat-banner", id(), "check"))).unwrap();
    assert_eq!(banner.w, 320.);
    assert_eq!(banner.right(), 735. - 16.);
    assert_eq!(banner.bottom(), 760. - 16.);
    assert!(h.texts().iter().any(|s| s == Words::EN.t("word.open")));
    assert!(h.texts().iter().filter(|s| *s == "dev").count() >= 3);
    assert_eq!(h.hitbox(tab), Some(active));
    h.click(Point::new(banner.right() - 18., banner.y + 16.));
    assert!(h.hitbox(Id::of(("chat-banner", id(), "check"))).is_none());
    assert!(h.hitbox(allow()).is_some());
}

#[test]
fn a_page_scrolls_its_last_row_clear_of_the_question_banner() {
    let (_, mut h) = in_language(Mock::sample().with_kernels(), false);
    load(&mut h, running());
    h.click_id(Id::of("chat-close"));
    h.click_id(Id::of(("manage", "kernel")));
    h.resize(1000., 480.);
    events(&mut h, vec![gate("printf hello")]);
    let auto = Id::of("kernel-auto");
    let banner = h.hitbox(Id::of(("chat-banner", id(), "check"))).unwrap();
    h.input(Synthetic::Scroll(
        Point::new(500., 300.),
        ScrollDelta::Pixels(0., -4000.),
    ));
    let row = h.hitbox(auto).unwrap();
    assert!(row.bottom() <= banner.y, "{row:?} {banner:?}");
}

#[test]
fn starting_a_chat_leaves_the_right_page_in_place_and_steps_expand_inline() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1250., 970.);
    load(&mut h, running());
    let step = |i| Id::of(("work-step", id(), format!("s{i}")));
    let mut rows = vec![];
    for i in 0..9 {
        let mut s = ai::Step::new(
            format!("s{i}"),
            What::Command {
                line: format!("echo {i}\nnext"),
                folder: "/".into(),
            },
        );
        s.state = match i {
            1 => ai::StepState::Failed,
            3 => ai::StepState::Refused,
            _ => ai::StepState::Done,
        };
        s.took = Some(std::time::Duration::from_secs(2));
        s.output.text = format!("result {i}");
        rows.push(Event::Step(s));
    }
    events(&mut h, rows);
    let fold = Id::of(("history", id())).with(0usize).with("earlier");
    assert!(h.hitbox(fold).is_some());
    assert!(h.hitbox(step(0)).is_none());
    for i in [1, 3, 6, 7, 8] {
        assert_eq!(h.hitbox(step(i)).unwrap().h, 28.);
    }
    assert!(!h.shows("result 8"));
    h.click_id(fold);
    assert!(h.hitbox(step(0)).is_some());
    let y = h.hitbox(step(0)).unwrap().y;
    h.click_id(step(0));
    assert_eq!(h.hitbox(step(0)).unwrap().y, y);
    assert!(h.shows("result 0"));
    let times = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .filter(|line| line.layout.text() == "2 s")
        .map(|line| line.x)
        .collect::<Vec<_>>();
    assert!(times.len() > 1 && times.iter().all(|x| *x == times[0]));
    h.click_id(step(1));
    assert!(!h.shows("result 0"));
    assert!(h.shows("result 1"));
    h.click_id(step(1));
    assert!(!h.shows("result 1"));
    h.click_id(fold);
    assert!(h.hitbox(step(0)).is_none());
}

#[test]
fn two_thousand_steps_only_lay_out_visible_rows_when_expanded() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut shown = running();
    shown.items = (0..2000)
        .map(|i| {
            let mut s = ai::Step::new(format!("s{i}"), What::Search(format!("needle{i}")));
            s.state = ai::StepState::Done;
            Item::Step(s)
        })
        .collect();
    load(&mut h, shown);
    h.click_id(Id::of(("history", id())).with(0usize).with("earlier"));
    assert!(h.texts().iter().filter(|t| t.contains("needle")).count() < 50);
    assert!(h.hitbox(Id::of(("work-step", id(), "s0"))).is_some());
}

#[test]
fn codex_keeps_the_knot_on_the_group_and_chip_only() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let chip = Id::of("chat-model");
    let codex = chip.with(Provider::Codex);
    h.press_key(KeyPress::shortcut('j'));
    h.click_id(chip);
    h.click_id(codex);
    let choice = h.hitbox(codex).unwrap();
    let button = h.hitbox(chip).unwrap();
    let icons = || h.scene().layers.iter().flat_map(|l| &l.icons);
    let knot = icons()
        .find(|i| button.contains(Point::new(i.rect.x, i.rect.y)))
        .unwrap()
        .icon;
    assert!(icons().any(|i| i.icon == knot
        && i.rect.w == 14.
        && i.rect.y < choice.y
        && i.rect.y >= choice.y - 32.
        && i.rect.x > choice.x
        && i.rect.x < choice.x + 44.));
    assert!(
        !icons()
            .any(|i| choice.contains(Point::new(i.rect.x, i.rect.y)) && i.rect.x < choice.x + 44.)
    );
}

#[test]
fn models_and_effort_can_be_chosen_without_leaving_the_popup() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.press_key(KeyPress::shortcut('j'));
    let chip = Id::of("chat-model");
    h.click_id(chip);
    assert!(h.shows("Default · Opus 5.6"));
    let menu = h.hitbox(chip.with("menu")).unwrap();
    let names = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .filter(|t| t.y >= menu.y && t.y < menu.bottom() && t.x >= menu.x && t.x < menu.right())
        .filter(|t| {
            matches!(
                t.layout.text(),
                "Claude" | "Codex" | "Default · Opus 5.6" | "Add provider"
            )
        })
        .map(|t| t.x)
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 4);
    assert!(names.iter().all(|x| *x == names[0]));
    assert!(
        h.hitbox(chip.with((Provider::Claude, None::<String>, "high")))
            .is_some()
    );
    h.click_id(chip.with(Provider::Claude));
    assert!(h.shows("Opus 5.6"));
    let high = chip.with((Provider::Claude, Some("opus"), "high"));
    h.click_id(high);
    assert_eq!(h.focused(), Some(chip));
    let r = h.hitbox(high).unwrap();
    assert!(
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.quads)
            .any(|q| q.rect.x == r.x
                && q.rect.y == r.y
                && (q.rect.w - r.w).abs() < 0.01
                && q.radius == 5.
                && q.border == 0.
                && q.blur == 0.
                && q.color == firecrab_desktop::look::window(false).surface)
    );
    h.press_key(KeyPress::named(NamedKey::Escape));
    assert!(h.shows("Opus 5.6"));
    assert!(!h.shows(Words::EN.t("ai.effort")));
}

#[test]
fn a_narrow_window_keeps_the_highlighted_permission_in_view() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(500., 460.);
    h.press_key(KeyPress::shortcut('j'));
    let chip = Id::of(("chat-scope", "1"));
    h.click_id(chip);
    for _ in 0..3 {
        h.press_key(KeyPress::named(NamedKey::ArrowDown));
    }
    let custom = h.hitbox(chip.with("custom")).unwrap();
    assert!(custom.h >= 33.);
    h.press_key(KeyPress::named(NamedKey::Enter));
    selected_preset(&h, "1", 1);
}

#[test]
fn a_four_letter_tab_keeps_all_four_letters_when_an_agent_is_waiting() {
    let (_, mut h) = in_language(
        sample(|s| {
            s.vms[0].name = "WWWW".into();
            for i in 4..=12 {
                s.vms.push(vm(
                    &i.to_string(),
                    &format!("sandbox-{i}"),
                    "ubuntu",
                    VmState::Running,
                ));
            }
        }),
        false,
    );
    load(&mut h, running());
    h.click_id(Id::of("chat-close"));
    h.resize(735., 660.);
    events(&mut h, vec![gate("echo hello")]);
    assert!(h.hitbox(Id::of("tabs-right")).is_some());
    assert!(
        h.scene()
            .layers
            .iter()
            .flat_map(|l| &l.texts)
            .any(|t| t.y < 44. && t.layout.text() == "WWWW")
    );
    events(
        &mut h,
        vec![
            Event::Withdrawn { id: "check".into() },
            Event::End(ai::EndOf::Done),
        ],
    );
    let tab = Id::of(("vm", "1"));
    let quiet = h.hitbox(tab).unwrap();
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(history(running())))));
    assert_eq!(h.hitbox(tab).unwrap().w, quiet.w);
    let mut next = history(running());
    next.head.chat = ChatId::try_from("SampleNextWindow".to_string()).unwrap();
    let mut index = Index::default();
    index.add(History {
        head: next.head.clone(),
        shown: next.shown.clone(),
    });
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(next))));
    assert_eq!(h.hitbox(tab).unwrap().w, quiet.w + 14.);
}

#[test]
fn the_model_chip_tracks_the_agent_when_it_reports_its_model_late() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.press_key(KeyPress::char("keep this"));
    events(
        &mut h,
        vec![Event::Ready {
            session: None,
            model: Some("claude-opus-5-6".into()),
            effort: Some("high".into()),
        }],
    );
    assert!(h.shows("Opus 5.6"));
    assert!(!h.shows("Default · Opus 5.6"));
    assert!(h.shows("keep this"));
    h.click_id(Id::of("chat-model"));
    assert!(h.shows("high"));
    assert!(h.shows(Words::EN.t("ai.model.busy")));
}

#[test]
fn changing_accounts_combines_both_drafts_and_clears_only_the_old_field() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.press_key(KeyPress::shortcut('j'));
    h.press_key(KeyPress::char("new draft"));
    load(&mut h, running());
    events(&mut h, vec![Event::End(ai::EndOf::Done)]);
    h.press_key(KeyPress::char("draft in the old chat"));
    let chip = Id::of("chat-model");
    h.click_id(chip);
    h.click_id(chip.with(Provider::Codex));
    assert!(h.shows("GPT-6.3-Astra"));
    assert!(
        h.hitbox(Id::of(("chat-input", "1", None::<ChatId>)))
            .is_some()
    );
    assert!(h.shows("new draft"));
    assert!(h.shows("draft in the old chat"));
    h.click_id(Id::of(("conversation", id())));
    assert!(!h.shows("draft in the old chat"));
}

#[test]
fn a_narrow_account_keeps_the_limit_and_leaves_the_reset_in_the_tooltip() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(500., 1280.);
    let mut shown = running();
    shown.usage = Some(ai::Usage {
        limits: vec![ai::Limit {
            used: Some(81.),
            minutes: Some(10080),
            resets: Some(4_000_000_000),
            ..ai::Limit::default()
        }],
        ..ai::Usage::default()
    });
    let usage = shown.usage.as_ref().unwrap();
    let gauge = ai::view::gauges(usage, SystemTime::now(), Words::EN)
        .pop()
        .unwrap();
    let mut index = Index::default();
    index.add(history(shown.clone()));
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    h.message(Msg::Ai(ai::Msg::Loaded(Box::new(history(shown)))));
    h.click_id(Id::of(("ai", "ai.accounts")));
    assert!(h.shows(&gauge.value));
    assert!(!h.shows(&gauge.reset.unwrap()));
    let number = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.texts)
        .find(|text| text.layout.text() == gauge.value)
        .unwrap();
    let end = number.x + number.layout.width.ceil();
    let bar = h
        .scene()
        .layers
        .iter()
        .flat_map(|l| &l.quads)
        .find(|q| q.rect.h == 4. && (q.rect.right() - end).abs() < 1.)
        .unwrap();
    assert!(bar.rect.w >= 64. && bar.rect.y > number.y);
}

#[test]
fn the_window_lists_each_permission_and_the_reason_before_allowing_access() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1040., 1040.);
    load(&mut h, running());
    events(
        &mut h,
        vec![Event::Interaction {
            id: "grant".into(),
            reach: ai::Reach::File,
            what: What::Grant {
                folders: vec!["/work".into(), "/tmp/docs".into()],
                internet: true,
                reason: "Read the guide".into(),
            },
        }],
    );
    for line in [
        "Can change files in /work",
        "Can change files in /tmp/docs",
        "Can use the internet freely",
        "Read the guide",
    ] {
        assert!(h.shows(line), "{line}");
    }
}

#[path = "screen.rs"]
mod screen;

#[test]
fn chat_width_stops_at_the_page_and_returns_when_there_is_space() {
    let (_, mut h) = in_language(Mock::sample(), false);
    load(&mut h, running());
    h.resize(1500., 700.);
    let id = Id::of("chat-handle");
    let x = h.hitbox(id).unwrap().x + 4.;
    assert_eq!(x, 1500. - 304.);
    h.drag(Point::new(x, 250.), Point::new(x - 400., 250.));
    assert_eq!(h.hitbox(id).unwrap().x + 4., 1500. - 640.);
    h.resize(1000., 700.);
    assert_eq!(h.hitbox(id).unwrap().x + 4., 212. + 480.);
    h.resize(735., 700.);
    assert!(h.hitbox(id).is_none());
    h.resize(1500., 700.);
    assert_eq!(h.hitbox(id).unwrap().x + 4., 1500. - 640.);
    h.click_id(id);
    h.press_key(KeyPress::named(NamedKey::Home));
    assert_eq!(h.hitbox(id).unwrap().x + 4., 1500. - 304.);
    h.press_key(KeyPress::named(NamedKey::ArrowLeft));
    assert_eq!(h.hitbox(id).unwrap().x + 4., 1500. - 320.);
}

#[test]
fn command_detail_follows_until_scrolled_and_can_return_to_the_end() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut step = ai::Step::new(
        "stream",
        What::Command {
            line: "npm test".into(),
            folder: "/workspace".into(),
        },
    );
    step.output = ai::Tail::from("line\n".repeat(50).as_str());
    step.output.push("output-last");
    load(
        &mut h,
        Shown {
            items: vec![Item::Step(step)],
            ..running()
        },
    );
    h.click_id(Id::of(("work-step", id(), "stream")));
    let log = h.hitbox(Id::of(("work-log", "stream"))).unwrap();
    let point = Point::new(log.x + 10., log.y + 10.);
    assert!(h.shows("output-last"));
    h.input(Synthetic::Scroll(point, ScrollDelta::Pixels(0., 4000.)));
    assert!(!h.shows("output-last"));
    events(
        &mut h,
        vec![Event::StepOutput {
            id: "stream".into(),
            add: "\nnext".into(),
        }],
    );
    assert!(!h.shows("output-last"));
    h.input(Synthetic::Scroll(point, ScrollDelta::Pixels(0., -4000.)));
    events(
        &mut h,
        vec![Event::StepOutput {
            id: "stream".into(),
            add: format!("\n{}end", "more\n".repeat(30)),
        }],
    );
    assert!(h.shows("end"));
}

#[test]
fn finished_command_detail_opens_at_the_top_and_does_not_crop_the_stored_output() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut step = ai::Step::new(
        "past",
        What::Command {
            line: "ls".into(),
            folder: "/workspace".into(),
        },
    );
    step.state = ai::StepState::Done;
    step.output =
        ai::Tail::from(format!("first line\n{}last line", "line\n".repeat(7000)).as_str());
    load(
        &mut h,
        Shown {
            items: vec![Item::Step(step)],
            ..running()
        },
    );
    h.click_id(Id::of(("work-step", id(), "past")));
    assert!(h.shows("first line"));
    let log = h.hitbox(Id::of(("work-log", "past"))).unwrap();
    h.input(Synthetic::Scroll(
        Point::new(log.x + 10., log.y + 10.),
        ScrollDelta::Pixels(0., -500_000.),
    ));
    assert!(h.shows("last line"));
}

#[test]
fn opening_a_second_step_keeps_its_row_in_place_when_scrolled() {
    let (_, mut h) = in_language(Mock::sample(), false);
    h.resize(1250., 970.);
    let items = (0..50)
        .map(|n| {
            let mut step = ai::Step::new(format!("s{n}"), What::Search(format!("term-{n}")));
            step.state = ai::StepState::Failed;
            Item::Step(step)
        })
        .collect();
    load(&mut h, Shown { items, ..running() });
    h.input(Synthetic::Scroll(
        Point::new(272., 76.),
        ScrollDelta::Pixels(0., 300.),
    ));
    let row = |i| Id::of(("work-step", id(), format!("s{i}")));
    let n = (0..49)
        .find(|&i| h.hitbox(row(i)).is_some_and(|r| r.y > 110. && r.y < 230.))
        .unwrap();
    h.click_id(row(n));
    let y = h.hitbox(row(n + 1)).unwrap().y;
    h.click_id(row(n + 1));
    h.repaint();
    assert_eq!(h.hitbox(row(n + 1)).unwrap().y, y);
}

#[test]
fn the_sidebar_shows_busy_chats_before_the_newest_and_opens_the_rest() {
    let (_, mut h) = open(Mock::sample());
    let mut index = Index::default();
    let key =
        |i| ChatId::try_from(format!("SampleSideChats{}", char::from(b'a' + i as u8))).unwrap();
    for i in 1..=5 {
        let mut head = Head::new(
            "1",
            key(i),
            &NewChat::new(Provider::Claude, format!("Conversation {i}")),
            SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(i),
        );
        let mut shown = Shown::default();
        if i == 1 {
            shown.phase = ai::Phase::Working;
        }
        head.phase = shown.phase.clone();
        index.add(History { head, shown });
    }
    h.message(Msg::Ai(ai::Msg::Catalog(index)));
    let row = |i| Id::of(("conversation", key(i)));
    assert!(h.hitbox(row(1)).unwrap().y < h.hitbox(row(5)).unwrap().y);
    assert!(h.hitbox(row(4)).is_some());
    assert!(h.hitbox(row(3)).is_none());
    assert!(h.shows("+2"));
    assert_eq!(h.hitbox(row(1)).unwrap().h, 28.);
    assert_eq!(h.hitbox(row(1)).unwrap().x, h.hitbox(row(4)).unwrap().x);
    assert_eq!(
        h.hitbox(row(1)).unwrap().x,
        h.hitbox(Id::of(("more-chats", "1"))).unwrap().x
    );
    h.click_id(Id::of(("more-chats", "1")));
    assert!(h.shows("Conversation 3"));
}

#[test]
fn short_command_details_fit_all_four_lines() {
    let (_, mut h) = in_language(Mock::sample(), false);
    let mut step = ai::Step::new(
        "short",
        What::Command {
            line: "cd ui\nnpm ci\nnpm test".into(),
            folder: "/workspace".into(),
        },
    );
    step.state = ai::StepState::Done;
    step.output = ai::Tail::from("12 passed");
    load(
        &mut h,
        Shown {
            items: vec![Item::Step(step)],
            ..running()
        },
    );
    h.click_id(Id::of(("work-step", id(), "short")));
    let log = h.hitbox(Id::of(("work-log", "short"))).unwrap();
    assert!(log.h >= 4. * 19., "{}", log.h);
}

#[test]
fn sidebar_activity_distinguishes_starting_waiting_and_failure() {
    use ai::view::{Tone, activity};
    let mut head = history(Shown::default()).head;
    assert_eq!(activity(&head, None), Tone::Quiet);
    head.phase = ai::Phase::Starting;
    assert_eq!(activity(&head, None), Tone::Now);
    head.asks = 1;
    assert_eq!(activity(&head, None), Tone::Warn);
    head.asks = 0;
    head.phase = ai::Phase::Ended(ai::EndOf::Failed(String::new()));
    assert_eq!(activity(&head, None), Tone::Bad);
}
