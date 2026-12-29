use super::*;
use crate::{mock::Mock, session::Jobs, settings::Store};
use ratatui::Terminal;
use ratatui::backend::TestBackend;

fn screen(app: &mut Tui, now: Instant, width: u16, height: u16) -> String {
    let mut term = Terminal::new(TestBackend::new(width, height)).unwrap();
    term.draw(|frame| app.draw_at(frame, now)).unwrap();
    term.backend()
        .buffer()
        .content
        .chunks(width as usize)
        .map(|row| {
            let mut text = String::new();
            let mut x = 0;
            while x < row.len() {
                let cell = row[x].symbol();
                text.push_str(cell);
                x += cell.width().max(1);
            }
            text.trim_end().to_owned()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn chatting(events: Vec<ai::Event>) -> (Tui, ChatId, Instant) {
    let mut app = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    let mut desk = Desk::sample(false);
    desk.start("1", ai::NewChat::new(Provider::Claude, "check"));
    let id = desk.chats("1")[0].chat.clone();
    let now = Instant::now();
    desk.frame(now);
    desk.apply(ai::Msg::Events {
        chat: id.clone(),
        events,
    });
    app.session.attach_ai(desk);
    app.open_chat("1", Some(id.clone()));
    (app, id, now)
}

#[test]
fn text_only_chats_keep_the_diamond_beside_a_codex_title() {
    let (mut app, _, now) = chatting(vec![]);
    app.session
        .ai
        .as_mut()
        .unwrap()
        .start("1", ai::NewChat::new(Provider::Codex, "audit"));
    assert!(screen(&mut app, now, 160, 45).contains("◇ audit"));
}

#[test]
fn each_interruption_explains_what_happened_and_offers_the_right_next_step() {
    let w = Words::EN;
    for (note, help, expected) in [
        (
            ai::Note::Off,
            view::Help::TurnOn,
            w.fill("ai.end.off", &[("vm", "dev")]),
        ),
        (
            ai::Note::Exited(Some(23)),
            view::Help::Restart,
            w.fill("ai.end.exited", &[("agent", "Claude")]),
        ),
        (ai::Note::Lost, view::Help::Reconnect, w.t("ai.lost").into()),
    ] {
        let (mut app, _, now) =
            chatting(vec![ai::Event::Note(note), ai::Event::End(ai::EndOf::Lost)]);
        let frame = screen(&mut app, now, 110, 27);
        assert!(
            frame.contains(help.label(w)) && frame.contains(&expected),
            "{frame}"
        );
        assert_eq!(frame.matches(&expected).count(), 1);
    }
}

#[test]
fn enter_starts_work_immediately_while_the_screen_is_in_use() {
    let (mut app, id, now) = chatting(vec![ai::Event::End(ai::EndOf::Done)]);
    let said = |app: &Tui| {
        let shown = app.session.ai.as_ref().unwrap().shown(&id).unwrap();
        shown
            .items
            .iter()
            .filter(|i| matches!(i, Item::Person(_)))
            .count()
    };
    let before = said(&app);
    app.session.ai.as_mut().unwrap().screens.prepare("1");
    app.chat_tick(now + Duration::from_millis(100));
    app.chat.columns.get_mut("1").unwrap().draft.edit = Edit::new("Again".into());
    app.chat_action(Act::Send);
    for i in 2..6 {
        app.chat_tick(now + Duration::from_millis(i * 100));
    }
    assert_eq!(said(&app), before + 1);
    assert!(app.chat.columns["1"].draft.edit.text.is_empty());
}

#[test]
fn a_question_keeps_all_spaces_and_line_breaks_without_interpreting_markup() {
    let command = format!("first{}\nlast \u{1b}[1m<script>", " ".repeat(200));
    let ask = ai::Ask {
        id: "ask".into(),
        reach: ai::Reach::Command,
        what: What::Command {
            line: command,
            folder: "/root".into(),
        },
        always: vec![],
        choices: vec![Choice::Once, Choice::No],
        state: ai::AskState::Open,
    };
    let card = view::card(&ask, &"z".repeat(10_000), Words::EN);
    let lines = column::body(&card, 34, 0, &[]);
    let rendered = lines.join("");
    assert!(rendered.contains(&format!("first{}last", " ".repeat(200))));
    assert!(rendered.contains("<script>") && !rendered.contains('\u{1b}'));
    assert!(lines.iter().any(|line| line.starts_with("last")));
    assert!(card.title.contains('…'));
}

#[test]
fn only_the_current_question_accepts_an_answer_from_the_other_page() {
    let (mut app, id, now) = chatting(vec![ai::Event::Asks {
        id: "gate".into(),
        reach: ai::Reach::Container,
        what: What::Command {
            line: "podbag volume rm data".into(),
            folder: "/root".into(),
        },
    }]);
    assert!(screen(&mut app, now, 90, 24).contains("Allow once"));
    app.open_ai_page(Page::All);
    assert!(screen(&mut app, now, 110, 40).contains("Allow once"));
    let answer = Act::Choose("1".into(), id.clone(), "gate".into(), 0);
    app.chat_action(answer.clone());
    assert!(app.chat_action(answer).is_none());
    assert!(!screen(&mut app, now, 100, 28).contains("Allow once"));
    app.open_chat("1", Some(id));
    assert!(screen(&mut app, now, 100, 28).contains("Allowed"));
}

#[test]
fn a_message_in_progress_stays_in_the_editor_when_the_question_arrives() {
    let (mut app, id, now) = chatting(vec![]);
    app.paste_chat("still typing ");
    app.session.ai.as_mut().unwrap().apply(ai::Msg::Events {
        chat: id,
        events: vec![ai::Event::Asks {
            id: "volume".into(),
            reach: ai::Reach::Container,
            what: What::Command {
                line: "podbag volume rm data".into(),
                folder: "/root".into(),
            },
        }],
    });
    let page = screen(&mut app, now, 90, 24);
    assert!(page.contains("Allow once"), "{page}");
    app.event_at(
        ratatui::crossterm::event::Event::Key(Char('1').into()),
        now + Duration::from_secs(1),
    );
    let page = screen(&mut app, now, 90, 24);
    assert!(page.contains("still typing 1") && page.contains("Allow once"));
}

#[test]
fn a_hidden_question_cannot_use_the_time_spent_behind_another_panel() {
    let (mut app, _, now) = chatting(vec![ai::Event::Asks {
        id: "gate".into(),
        reach: ai::Reach::Container,
        what: What::Command {
            line: "podbag volume rm data".into(),
            folder: "/root".into(),
        },
    }]);
    app.covered = true;
    screen(&mut app, now, 90, 24);
    app.covered = false;
    let later = now + Duration::from_secs(10);
    screen(&mut app, later, 90, 24);
    app.event_at(
        ratatui::crossterm::event::Event::Key(Char('1').into()),
        later,
    );
    assert!(screen(&mut app, later, 90, 24).contains("Allow once"));
}

#[test]
fn code_in_a_chat_can_be_read_separately_without_moving_the_conversation() {
    let code = (1..31)
        .map(|i| format!("line {i:02}\n"))
        .collect::<String>();
    let (mut app, _, now) = chatting(vec![ai::Event::Text {
        id: "code".into(),
        add: format!("{}rust\n{code}{}", "~~~", "~~~"),
    }]);
    let screen_before = screen(&mut app, now, 80, 44);
    assert!(screen_before.contains("line 30") && screen_before.contains("Copy"));
    app.chat_key(Tab.into(), true);
    let menu = screen(&mut app, now, 80, 44);
    assert!(menu.contains("Open  #"));
    let row = app
        .chat
        .menu
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .position(|(s, _)| s.starts_with("Open  #"))
        .unwrap();
    app.chat_action(Act::Menu(row));
    let start = screen(&mut app, now, 80, 14);
    assert!(start.contains("line 01") && !start.contains("line 30"));
    app.chat_key(End.into(), true);
    let end = screen(&mut app, now, 80, 14);
    assert!(end.contains("line 30") && !end.contains("line 01"));
    app.chat_key(Esc.into(), true);
    assert_eq!(screen_before, screen(&mut app, now, 80, 44));
}

#[test]
fn a_new_step_does_not_move_the_step_being_read() {
    let step = |name: &str| {
        ai::Event::Step(ai::Step::new(
            name,
            What::Command {
                line: name.into(),
                folder: "/root".into(),
            },
        ))
    };
    let (mut app, id, now) = chatting(vec![step("first"), step("second")]);
    screen(&mut app, now, 146, 36);
    app.open_work("1");
    app.ai_page_key(Down);
    let image = screen(&mut app, now, 146, 36);
    let detail = |text: &str| {
        text.lines()
            .take_while(|l| !l.contains("Back to now"))
            .any(|l| l.contains("first"))
    };
    assert!(detail(&image));
    app.session.ai.as_mut().unwrap().apply(ai::Msg::Events {
        chat: id,
        events: vec![step("third")],
    });
    let after = screen(&mut app, now, 146, 36);
    assert!(after.contains("Back to now") && detail(&after));
}

#[test]
fn a_multi_choice_question_marks_the_selection_and_offers_continue_from_the_keyboard() {
    let query = ai::Query {
        id: "item".into(),
        head: "Pick".into(),
        text: "Select a folder".into(),
        options: vec![("assets".into(), "".into()), ("src".into(), "".into())],
        many: true,
        free: true,
        secret: false,
    };
    let (mut app, _, now) = chatting(vec![ai::Event::Asks {
        id: "choice".into(),
        reach: ai::Reach::Command,
        what: What::Question(vec![query]),
    }]);
    screen(&mut app, now, 80, 24);
    app.event_at(
        ratatui::crossterm::event::Event::Key(Char('1').into()),
        now + Duration::from_millis(401),
    );
    let selected = screen(&mut app, now, 80, 24);
    assert!(selected.contains("[1] ✓ assets"));
    app.chat_key(Tab.into(), true);
    assert!(
        app.chat
            .menu
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|(s, _)| s == "Continue")
    );
}

#[test]
fn a_permission_row_offers_every_rule_before_changing_the_current_one() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Scope);
    screen(&mut app, now, 146, 48);
    app.ai_page_key(Down);
    let before = app.session.ai.as_ref().unwrap().rights("1");
    app.ai_page_key(Enter);
    assert!(app.session.ai.as_ref().unwrap().rights("1") == before);
    assert_eq!(app.chat.menu.as_ref().unwrap().entries.len(), 3);
}

#[test]
fn leaving_a_local_service_never_reuses_the_previous_chat_or_draft() {
    let (mut app, _, now) = chatting(vec![]);
    app.paste_chat("unsent text");
    let temp = tempfile::tempdir().unwrap();
    let access = Access::at(
        std::path::absolute(temp.path()).unwrap(),
        "http://127.0.0.1:5523",
    )
    .unwrap();
    app.chat.service = Some(Service {
        guests: Guests::sample(),
        access: Some(Arc::new(access)),
    });
    let page = screen(&mut app, now, 100, 30);
    assert!(
        app.session.ai.is_none()
            && page.contains(Words::EN.t("guest.elsewhere"))
            && !page.contains("unsent text")
    );
}

fn waiting() -> (Tui, ChatId, Instant) {
    chatting(vec![ai::Event::Asks {
        id: "first".into(),
        reach: ai::Reach::Command,
        what: What::Command {
            line: "echo hello".into(),
            folder: "/work".into(),
        },
    }])
}

#[test]
fn at_a_glance_opens_a_chat_and_reserves_uppercase_s_for_stop_all() {
    use ratatui::crossterm::event::Event;
    let (mut app, id, now) = waiting();
    app.open_ai_page(Page::All);
    let page = screen(&mut app, now, 80, 24);
    assert!(
        page.lines()
            .any(|l| l.contains("waiting") && l.contains("S Stop all"))
    );
    assert!(
        page.lines()
            .any(|l| l.contains("▌") && l.contains("Claude") && l.contains("Open"))
    );
    app.event_at(Event::Key(Char('s').into()), now);
    assert!(app.chat.menu.is_none());
    app.event_at(Event::Key(Char('S').into()), now);
    assert!(matches!(
        app.chat.menu.as_ref().unwrap().entries[0].1,
        Act::Back
    ));
    app.event_at(Event::Key(Esc.into()), now);
    screen(&mut app, now, 80, 24);
    app.event_at(Event::Key(Enter.into()), now);
    assert!(app.chat_open() && app.chat.current("1") == Some(&id));
}

#[test]
fn an_overview_answer_requires_a_visible_question_a_fresh_press_and_an_empty_draft() {
    use ratatui::crossterm::event::{Event, KeyEventKind};
    let (mut app, id, now) = waiting();
    app.open_ai_page(Page::All);
    let press = Event::Key(Char('1').into());
    let page = screen(&mut app, now, 80, 24);
    assert!(page.contains("[1] Allow once"));
    let t = |ms| now + Duration::from_millis(ms);
    app.event_at(press.clone(), t(399));
    app.event_at(
        Event::Key(KeyEvent::new_with_kind(
            Char('1'),
            KeyModifiers::NONE,
            KeyEventKind::Repeat,
        )),
        t(500),
    );
    app.event_at(Event::FocusLost, t(510));
    app.event_at(Event::FocusGained, t(700));
    screen(&mut app, t(710), 80, 24);
    app.event_at(press.clone(), t(800));
    app.chat.columns.get_mut("1").unwrap().draft.edit.text = "draft".into();
    app.event_at(press.clone(), t(1200));
    let waiting = |app: &Tui| {
        app.session
            .ai
            .as_ref()
            .unwrap()
            .shown(&id)
            .unwrap()
            .asks()
            .count()
    };
    assert_eq!(waiting(&app), 1);
    app.chat
        .columns
        .get_mut("1")
        .unwrap()
        .draft
        .edit
        .text
        .clear();
    app.event_at(press, t(1250));
    assert_eq!(waiting(&app), 0);
}

#[test]
fn permissions_offer_aligned_options_and_return_to_the_previous_page() {
    use ratatui::crossterm::event::Event;
    let (mut app, _, now) = chatting(vec![]);
    app.open_link(Link::Containers);
    let from = app.nav.page().clone();
    app.open_ai_page(Page::Scope);
    let page = screen(&mut app, now, 146, 48);
    assert!(page.contains("f ‹ dev ›"));
    assert!(
        page.lines()
            .any(|l| l.contains("Mode") && l.contains("View only") && l.contains("Allow all"))
    );
    assert!(!page.contains("[Ask]") && !page.contains("Sandbox  legacy"));
    let before = app.session.ai.as_ref().unwrap().rights("1");
    app.event_at(Event::Key(Right.into()), now);
    assert!(app.session.ai.as_ref().unwrap().rights("1") != before);
    app.event_at(Event::Key(Left.into()), now);
    assert!(app.session.ai.as_ref().unwrap().rights("1") == before);
    app.event_at(Event::Key(Char('f').into()), now);
    assert_eq!(app.chat.menu.as_ref().unwrap().entries.len(), 3);
    app.event_at(Event::Key(Esc.into()), now);
    app.event_at(Event::Key(Esc.into()), now);
    assert!(app.nav.page() == &from);
}

#[test]
fn accounts_highlight_the_first_needed_action_and_keep_the_rest_in_a_menu() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    let page = screen(&mut app, now, 146, 48);
    assert!(page.contains("f ‹ dev ›"));
    assert!(
        page.lines()
            .any(|l| l.contains("▌") && l.contains("Install and sign in"))
    );
    assert!(page.lines().any(|l| l.contains("Codex")
        && l.contains("● Ready")
        && l.ends_with("…")
        && !l.contains("Sign out")));
    assert!(
        !page
            .lines()
            .any(|l| l.contains("legacy") && l.contains("Ready"))
    );
    app.ai_page_key(Home);
    screen(&mut app, now, 80, 24);
    app.ai_page_key(Char(' '));
    assert!(
        app.chat
            .menu
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|(label, _)| label == "Update")
    );
}

#[test]
fn a_moving_layer_keeps_the_registry_label_and_the_permission_frame_intact() {
    let (mut app, _, now) = chatting(vec![]);
    app.remote = false;
    app.reduced = false;
    app.manage("image");
    app.image_key(ratatui::crossterm::event::KeyCode::Char('g'));
    screen(&mut app, now, 146, 48);
    for tick in 1..=13 {
        let page = screen(&mut app, now + Duration::from_millis(100 * tick), 146, 48);
        assert!(page.contains("Docker Hub"), "frame {tick}");
    }
    app.open_ai_page(Page::Scope);
    for tick in 15..=64 {
        let page = screen(&mut app, now + Duration::from_millis(100 * tick), 146, 48);
        if tick > 30 {
            assert!(page.contains("┤") && page.contains("├"), "frame {tick}");
        }
    }
}

#[test]
fn forty_columns_leave_room_for_the_last_answer_and_the_current_mode() {
    for words in [Words::KO, Words::EN] {
        let (mut app, _, now) = chatting(vec![]);
        app.words = words;
        app.session.attach_ai(Desk::examples(words));
        for tick in 0..5 {
            app.chat_tick(now + Duration::from_millis(500 * tick));
        }
        app.open_ai_page(Page::All);
        let page = screen(&mut app, now + Duration::from_secs(3), 40, 12);
        assert!(page.contains(&format!("[4] {}", words.t("ai.deny_stop"))));
        assert!(page.contains(words.t("tui.hint.answer")));
        app.open_ai_page(Page::Scope);
        let page = screen(&mut app, now + Duration::from_secs(4), 40, 12);
        assert!(
            page.lines()
                .any(|line| line.contains(words.t("ai.scope.preset"))
                    && line.contains(words.t("scene.ctl.ask_first")))
        );
    }
}

#[test]
fn accounts_show_limit_bars_without_token_counts_at_every_width() {
    let (mut app, _, now) = chatting(vec![]);
    app.session.attach_ai(Desk::examples(Words::EN));
    app.open_ai_page(Page::Accounts);
    for tick in 0..12 {
        screen(&mut app, now + Duration::from_millis(500 * tick), 146, 48);
    }
    for (width, size) in [(146, 20), (80, 20), (79, 10)] {
        let page = screen(&mut app, now + Duration::from_secs(7), width, 48);
        for key in ["ai.gauge.input", "ai.gauge.output", "ai.gauge.window"] {
            assert!(!page.contains(Words::EN.t(key)));
        }
        let bar = page.lines().find(|l| l.contains("20%")).unwrap();
        assert_eq!(bar.matches(['━', '─']).count(), size);
        assert!(page.contains("Enter Install and sign in"));
    }
}

#[test]
fn the_whole_box_stays_closed_while_a_request_moves_through_it() {
    let (mut app, _, now) = chatting(vec![]);
    app.reduced = false;
    app.remote = false;
    app.open_ai_page(Page::Scope);
    for tick in 0..=54 {
        let page = screen(&mut app, now + Duration::from_millis(100 * tick), 146, 48);
        if tick < 10 {
            continue;
        }
        let lines: Vec<_> = page.lines().collect();
        let (index, top) = lines
            .iter()
            .enumerate()
            .find(|(_, l)| l.contains("╭─────────────────╮"))
            .unwrap();
        let x = top
            .split_once("╭─────────────────╮")
            .unwrap()
            .0
            .chars()
            .count();
        for row in &lines[index + 1..index + 6] {
            assert!(
                matches!(row.chars().nth(x), Some('│' | '┤' | '├')),
                "frame {tick}"
            );
        }
    }
}

#[test]
fn install_information_is_never_a_choice_and_cancel_starts_selected() {
    use ratatui::crossterm::event::Event;
    for key in [Left, Right, Up, Down, Tab, BackTab] {
        let (mut app, _, now) = chatting(vec![]);
        app.open_ai_page(Page::Accounts);
        app.account("3", Provider::Codex, Account::Install);
        let menu = app.chat.menu.as_ref().unwrap();
        assert_eq!(menu.entries.len(), 2);
        assert!(matches!(menu.entries[menu.at].1, Act::Back));
        let page = screen(&mut app, now, 80, 24);
        assert!(page.contains(&format!("Codex {}", ai::versions::CODEX)));
        assert!(page.contains("chatgpt.com") && !page.contains("install.sh"));
        assert!(page.contains("? More"));
        app.event_at(Event::Key(Char('?').into()), now);
        let details = screen(&mut app, now, 80, 24);
        assert!(details.contains(ai::setup::install(Provider::Codex).unwrap().url));
        assert!(details.contains("› Cancel"));
        app.event_at(Event::Key(Char('?').into()), now);
        assert!(page.contains("https://openai.com/policies/terms-of-use/"));
        assert!(page.contains("Install Codex · about 200 MB") && page.contains("› Cancel"));
        app.event_at(Event::Key(key.into()), now);
        let page = screen(&mut app, now, 40, 12);
        assert!(page.contains("› Install Codex · about 200 MB"));
        app.event_at(Event::Key(Esc.into()), now);
        assert!(app.chat.menu.is_none());
    }
}

#[test]
fn accounts_filter_the_whole_catalog_and_keep_more_providers_open() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    let folded = screen(&mut app, now, 146, 48);
    assert!(folded.contains("More providers"));
    assert!(!folded.contains("OpenRouter"));
    app.ai_page_key(End);
    app.ai_page_key(Enter);
    assert!(screen(&mut app, now, 146, 48).contains("OpenRouter"));
    app.open_ai_page(Page::Scope);
    app.open_ai_page(Page::Accounts);
    assert!(screen(&mut app, now, 146, 48).contains("OpenRouter"));
    for c in "/deep".chars() {
        app.ai_page_key(Char(c));
    }
    let filtered = screen(&mut app, now, 80, 28);
    assert!(filtered.contains("DeepSeek API"));
    assert!(!filtered.contains("OpenRouter"));
    app.ai_page_key(Esc);
    assert!(screen(&mut app, now, 146, 48).contains("OpenRouter"));
}

#[test]
fn a_stopped_sandbox_cannot_start_a_sign_in_or_fetch_models() {
    let (mut app, _, now) = chatting(vec![]);
    let mut snap = app.session.snapshot().unwrap().clone();
    for vm in &mut snap.vms {
        vm.state = VmState::Stopped;
    }
    let _ = app.session.apply(crate::session::Msg::Snapshot(Ok(snap)));
    app.open_ai_page(Page::Accounts);
    let page = screen(&mut app, now, 80, 32);
    assert!(page.contains("▾ dev"));
    assert!(!page.contains("Checking") && !page.contains("Sign in"));
    app.ai_page_key(Enter);
    let collapsed = screen(&mut app, now, 80, 32);
    assert!(collapsed.contains("▸ dev"));
}

#[test]
fn the_permissions_picker_puts_running_sandboxes_first() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Scope);
    screen(&mut app, now, 80, 24);
    app.ai_page_key(Char('f'));
    let menu = app.chat.menu.as_ref().unwrap();
    let names = menu
        .entries
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["dev", "web-test", "legacy"]);
}

#[test]
fn installation_shows_the_phase_and_elapsed_time_with_a_cancel_action() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    app.account("3", Provider::Claude, Account::Prepare);
    for (tick, key) in [
        (0, "ai.install.check"),
        (1, "ai.install.check"),
        (2, "ai.install.download"),
        (3, "ai.install.download"),
        (4, "ai.install.install"),
    ] {
        let page = screen(
            &mut app,
            now + Duration::from_secs(tick) + Duration::from_millis(100),
            146,
            48,
        );
        assert!(
            page.lines()
                .any(|l| l.contains(Words::EN.t(key)) && l.contains(" s"))
        );
        assert!(
            page.lines()
                .any(|l| l.contains("Claude") && l.contains("Cancel") && l.contains("Installing"))
        );
        assert!(!page.contains("Unnamed"));
    }
    app.account("3", Provider::Claude, Account::Cancel);
    assert!(app.chat.setup.is_empty());
}

#[test]
fn the_first_sign_in_action_copies_the_code_and_leaves_cancel_available() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    app.account("3", Provider::Codex, Account::Login);
    let page = screen(&mut app, now + Duration::from_millis(100), 80, 24);
    assert!(page.contains("Enter Copy code"));
    assert!(page.contains("Cancel"));
    let login = app.chat.login.as_ref().unwrap();
    let code = login.code.clone().unwrap();
    assert!(
        page.lines()
            .any(|l| l.split('│').next_back().unwrap().trim() == code)
    );
    app.ai_page_key(Enter);
    assert!(app.chat.private_copy.as_ref() == Some(&code));
    assert!(app.chat.login.is_some());
}

#[test]
fn enter_on_a_ready_account_opens_actions_and_sign_out_requires_a_second_choice() {
    use ratatui::crossterm::event::Event;
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    screen(&mut app, now, 146, 48);
    app.ai_page_key(Home);
    let ready = screen(&mut app, now, 146, 48);
    assert!(ready.contains("Enter Actions"));
    assert!(!ready.contains("Sign out"));
    let small = screen(&mut app, now, 40, 12);
    assert!(
        small
            .lines()
            .any(|line| line.contains("● Ready") && line.ends_with("…"))
    );
    let press = |app: &mut Tui, key, ms| {
        app.event_at(
            Event::Key(KeyEvent::from(key)),
            now + Duration::from_millis(ms),
        );
    };
    for round in 0..2 {
        let t = round * 4000;
        press(&mut app, Enter, t);
        let menu = app.chat.menu.as_ref().unwrap();
        assert_eq!(menu.entries[menu.at].0, "Update");
        assert!(menu.entries.iter().any(|(name, _)| name == "Sign out"));
        press(&mut app, Down, t + 400);
        press(&mut app, Enter, t + 800);
        let page = screen(&mut app, now + Duration::from_millis(t + 850), 80, 24);
        assert!(page.contains("Sign out of Codex in dev? Running chats stop."));
        assert!(page.contains("› Cancel"));
        if round == 1 {
            press(&mut app, Left, t + 1200);
        }
        press(&mut app, Enter, t + 1600);
        assert!(app.chat.menu.is_none());
        let page = screen(&mut app, now + Duration::from_millis(t + 3300), 80, 24);
        let selected = page.lines().find(|l| l.contains('▌')).unwrap();
        assert!(selected.contains("Codex"));
        if round == 0 {
            assert!(selected.contains("● Ready"));
        } else {
            assert!(selected.contains("! Sign in"));
            assert!(!selected.contains("● Ready"));
        }
    }
}

#[test]
fn the_terminal_lists_each_permission_and_the_reason_before_allowing_access() {
    let (mut app, _, now) = chatting(vec![ai::Event::Asks {
        id: "grant".into(),
        reach: ai::Reach::File,
        what: What::Grant {
            folders: vec!["/work".into(), "/tmp/docs".into()],
            internet: true,
            reason: "Read the guide".into(),
        },
    }]);
    let page = screen(&mut app, now, 110, 42);
    for line in [
        "Can change files in /work",
        "Can change files in /tmp/docs",
        "Can use the internet freely",
        "Read the guide",
    ] {
        assert!(page.contains(line), "{line}");
    }
}

#[test]
fn an_unchecked_account_offers_sign_in_and_a_separate_retry() {
    for provider in [Provider::Codex, Provider::Claude] {
        let (mut app, _, now) = chatting(vec![]);
        app.session.ai.as_mut().unwrap().apply(ai::Msg::Agents {
            vm: "1".into(),
            agents: vec![ai::Agent {
                known: SystemTime::UNIX_EPOCH,
                provider,
                state: ai::Availability::Unchecked,
                path: Some("/bin/program".into()),
                email: None,
            }],
        });
        app.open_ai_page(Page::Accounts);
        let page = screen(&mut app, now, 80, 28);
        let row = page
            .lines()
            .find(|l| l.contains(provider.title(Words::EN)))
            .unwrap();
        assert!(row.contains("Sign in"), "{row}");
        let action = app
            .chat
            .actions
            .iter()
            .find(|a| matches!(a.run, Act::Account(_, p, _) if p == provider))
            .unwrap();
        assert!(matches!(action.run, Act::Account(_, _, Account::Login)));
        assert!(
            action
                .extra
                .iter()
                .any(|(_, a)| matches!(a, Act::Account(_, _, Account::Retry)))
        );
        assert!(app.chat.login.is_none());
    }
}

#[test]
fn a_cached_account_on_a_stopped_sandbox_shows_only_its_own_last_check() {
    let (mut app, _, now) = chatting(vec![]);
    let _ = app.session.ai.as_mut().unwrap().apply(ai::Msg::Agents {
        vm: "2".into(),
        agents: vec![ai::Agent {
            known: SystemTime::now() - Duration::from_secs(600),
            provider: Provider::Codex,
            state: ai::Availability::Ready("1".into()),
            path: None,
            email: None,
        }],
    });
    app.session.choose("2".into());
    app.open_ai_page(Page::Accounts);
    let page = screen(&mut app, now, 80, 30);
    assert!(
        page.lines()
            .any(|l| l.contains("Codex") && l.contains("Off · checked"))
    );
    assert!(
        !page
            .lines()
            .any(|l| l.contains("Claude") && l.contains("Off · checked"))
    );
}

#[test]
fn a_long_install_uses_the_shared_time_unit() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    app.session.choose("3".into());
    let mut step = ai::Step::new("install", What::Setup(ai::SetupPhase::Install));
    step.at = SystemTime::now() - Duration::from_secs(125);
    step.state = ai::StepState::Running;
    let label = view::line(&step, Words::EN);
    app.ai_news(vec![News::Prepared {
        vm: "3".into(),
        provider: Provider::Claude,
        step,
    }]);
    let page = screen(&mut app, now, 80, 28);
    assert!(
        page.lines()
            .any(|line| line.contains(&label.label) && line.contains(label.took.as_ref().unwrap()))
    );
}

#[test]
fn the_control_scope_offers_screen_removal_without_opening_work() {
    let mut app = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    let mut desk = Desk::sample(false);
    desk.screens = ai::screen::Screens::low_memory_screen(true);
    app.session.attach_ai(desk);
    app.open_ai_page(Page::Scope);
    let shown = screen(&mut app, Instant::now(), 146, 48);
    assert!(shown.contains(Words::EN.t("screen.remove")));
    app.chat_action(Act::RemoveScreen("1".into()));
    let menu = app.chat.menu.as_ref().unwrap();
    assert!(matches!(menu.entries[menu.at].1, Act::Back));
    assert!(menu.title.contains("dev"));
}

#[test]
fn the_scope_shows_when_screen_removal_is_busy_and_allows_a_retry_on_failure() {
    use ai::screen::{Screens, View};
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Scope);
    let set = |app: &mut Tui, screens| app.session.ai.as_mut().unwrap().screens = screens;
    set(&mut app, Screens::low_memory_screen(false));
    assert!(!screen(&mut app, now, 146, 48).contains(Words::EN.t("screen.remove")));
    set(&mut app, Screens::low_memory_screen(true));
    assert!(screen(&mut app, now, 146, 48).contains(Words::EN.t("screen.remove")));
    let change = |app: &Tui, view| {
        app.session
            .ai
            .as_ref()
            .unwrap()
            .screens
            .removing_screen(view)
    };
    change(&app, View::Preparing("screen.check"));
    let busy = screen(&mut app, now, 146, 48);
    assert!(busy.contains(Words::EN.t("screen.removing")));
    assert!(
        !app.chat
            .actions
            .iter()
            .any(|a| matches!(a.run, Act::RemoveScreen(_)))
    );
    change(&app, View::Missing(ai::screen::Need::Busy));
    assert!(screen(&mut app, now, 146, 48).contains(Words::EN.t("screen.package_busy")));
    assert!(
        !app.chat
            .actions
            .iter()
            .any(|a| matches!(a.run, Act::RemoveScreen(_)))
    );
    change(&app, View::Failed("screen.agent_busy"));
    assert!(screen(&mut app, now, 146, 48).contains(Words::EN.t("screen.agent_busy")));
    change(&app, View::Failed("screen.failed"));
    let failed = screen(&mut app, now, 146, 48);
    assert!(failed.contains(Words::EN.t("screen.failed")));
    assert!(failed.contains(Words::EN.t("screen.remove")));
    assert!(
        app.chat
            .actions
            .iter()
            .any(|a| matches!(a.run, Act::RemoveScreen(_)))
    );
    set(&mut app, Screens::low_memory_screen(false));
    assert!(!screen(&mut app, now, 146, 48).contains(Words::EN.t("screen.remove")));
}

#[test]
fn each_ai_page_opens_with_the_key_shown_in_help() {
    use ratatui::crossterm::event::Event;
    let mut app = Tui::new(
        std::sync::Arc::new(Mock::sample()),
        Jobs::Inline,
        Store::sample(),
        Words::EN,
    );
    app.session.attach_ai(Desk::sample(false));
    let now = Instant::now();
    app.event_at(Event::Key(Char('?').into()), now);
    let help = screen(&mut app, now, 120, 44);
    app.event_at(Event::Key(Esc.into()), now);
    for (sign, label) in [
        ("c", "ai.chat"),
        ("C", "sandbox.copy_address"),
        ("0", "ai.work"),
    ]
    .into_iter()
    .chain(Page::ALL.map(|page| (page.sign(), page.key())))
    {
        assert!(
            help.lines()
                .any(|line| line.contains(&format!("{sign:13}{}", Words::EN.t(label)))),
            "{sign}"
        );
    }
    for page in Page::ALL {
        let key = page.sign().chars().next().unwrap();
        app.event_at(Event::Key(Char(key).into()), now);
        assert_eq!(app.ai_page(), Some(page));
        app.event_at(Event::Key(Esc.into()), now);
    }
}

#[test]
fn earlier_steps_fold_in_the_terminal_and_enter_opens_the_selected_command() {
    use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
    let (mut app, _, now) = chatting(
        (0..9)
            .map(|i| {
                let mut step = ai::Step::new(
                    format!("run{i}"),
                    What::Command {
                        line: format!("echo {i}"),
                        folder: "/".into(),
                    },
                );
                step.state = if i == 2 {
                    ai::StepState::Failed
                } else {
                    ai::StepState::Done
                };
                step.output.text = format!("output {i}");
                ai::Event::Step(step)
            })
            .collect(),
    );
    let frame = screen(&mut app, now, 110, 39);
    assert!(
        frame.contains("5 earlier steps")
            && frame.contains("echo 2")
            && !frame.contains("echo 0")
            && frame.contains("echo 8"),
        "{frame}"
    );
    for code in [KeyCode::Up, KeyCode::Enter] {
        app.chat_key(KeyEvent::new(code, KeyModifiers::NONE), false);
        screen(&mut app, now, 110, 39);
    }
    let frame = screen(&mut app, now, 110, 39);
    assert!(frame.contains("output 8"), "{frame}");
}

#[test]
fn a_different_host_does_not_remove_the_chat_draft_or_section() {
    let (mut app, id, _) = chatting(vec![]);
    app.nav.show("1", Section::Apps);
    app.chat.columns.get_mut("1").unwrap().draft.edit = Edit::new("unfinished".into());
    let all = app.session.snapshot().unwrap().clone();
    let mut other = all.clone();
    other.vms.retain(|v| v.id != "1");
    app.apply(crate::session::Msg::Snapshot(Ok(other)));
    app.apply(crate::session::Msg::Snapshot(Ok(all)));
    assert_eq!(app.chat.current("1"), Some(&id));
    assert_eq!(app.chat.columns["1"].draft.edit.text, "unfinished");
    assert_eq!(app.nav.section("1"), Section::Apps);
}

#[test]
fn a_new_terminal_chat_keeps_the_last_account_model_and_level_of_its_sandbox() {
    let (mut app, _, _) = chatting(vec![]);
    let mut chat = ai::NewChat::new(Provider::Codex, "audit");
    chat.model = Some("chosen".into());
    chat.effort = Some("low".into());
    app.session.ai.as_mut().unwrap().start("1", chat);
    app.open_chat("1", None);
    let draft = &app.chat.columns["1"].draft;
    assert_eq!(draft.provider, Provider::Codex);
    assert_eq!(draft.model.as_deref(), Some("chosen"));
    assert_eq!(draft.effort.as_deref(), Some("low"));
}

#[test]
fn a_login_waiting_for_its_first_code_can_be_cancelled_immediately() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    app.account("3", Provider::Codex, Account::Login);
    let page = screen(&mut app, now, 100, 32);
    assert!(
        page.lines()
            .any(|line| line.contains("Codex") && line.contains("◐"))
    );
    assert!(
        app.chat
            .actions
            .iter()
            .any(|a| matches!(a.run, Act::Account(_, Provider::Codex, Account::Cancel)))
    );
}

#[test]
fn a_failed_model_list_offers_retry_in_both_terminal_menus() {
    let (mut app, _, now) = chatting(vec![]);
    app.open_ai_page(Page::Accounts);
    app.session.ai.as_mut().unwrap().apply(ai::Msg::Fault {
        vm: "1".into(),
        provider: Some(Provider::Codex),
        message: String::new(),
    });
    let page = screen(&mut app, now, 120, 36);
    assert!(page.contains("Models could not be read"));
    app.chat_action(Act::Model);
    assert!(
        app.chat
            .menu
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .any(|(label, _)| label.contains("Try again"))
    );
}

#[test]
fn changing_accounts_combines_both_terminal_drafts_and_keeps_the_new_folder() {
    let (mut app, id, _) = chatting(vec![ai::Event::End(ai::EndOf::Done)]);
    app.open_chat("1", None);
    let c = app.chat.columns.get_mut("1").unwrap();
    c.draft.edit = Edit::new("new".into());
    c.draft.folder = Edit::new("/keep".into());
    app.open_chat("1", Some(id.clone()));
    app.chat.columns.get_mut("1").unwrap().draft.edit = Edit::new("old".into());
    app.chat_action(Act::PickModel(
        Provider::Codex,
        "selected".into(),
        Some("low".into()),
    ));
    let c = &app.chat.columns["1"];
    assert!(c.id.is_none());
    assert_eq!(c.draft.edit.text, "new\n\nold");
    assert_eq!(c.draft.folder.text, "/keep");
    assert_eq!(c.draft.model.as_deref(), Some("selected"));
    app.open_chat("1", Some(id));
    assert!(app.chat.columns["1"].draft.edit.text.is_empty());
}
