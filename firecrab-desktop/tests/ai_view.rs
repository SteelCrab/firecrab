use std::time::{Duration, SystemTime};

use firecrab_desktop::ai::prose::{Block, Prose, Span};
use firecrab_desktop::ai::view::{self, Body, DiffKind, Help, Icon, Tone};
use firecrab_desktop::ai::*;
use firecrab_desktop::words::Words;

fn blocks(text: &str) -> Vec<Block> {
    let mut prose = Prose::default();
    prose.set(text);
    prose.blocks().to_vec()
}

fn text(spans: &[Span]) -> String {
    spans.iter().map(|span| span.text.as_str()).collect()
}

#[test]
fn the_caption_names_the_affected_container_or_keeps_the_action_for_several() {
    for (line, id, verb) in [
        ("docker rm -f web", "web", "Delete"),
        ("docker rm -f web db", "", "Delete"),
        ("docker rm -- -web", "", "Delete"),
        ("docker rm -f", "", "Delete"),
        ("docker exec -it web rm -rf /data", "web", "Run"),
        (
            "docker exec -u root -w /tmp -e LANG=C web true",
            "web",
            "Run",
        ),
        ("docker volume rm -f data", "data", "Delete"),
        ("docker stop -t 10 web", "web", "Stop"),
        ("docker kill -s TERM web", "web", ""),
        ("docker restart web db", "", "Restart"),
        ("docker run --name web image", "web", "Create"),
        ("docker create --name=web image", "web", "Create"),
        ("docker run image", "", "Create"),
    ] {
        let what = What::Command {
            line: line.into(),
            folder: ".".into(),
        };
        let What::Container { name, .. } = what.touched() else {
            panic!()
        };
        assert_eq!(name, id);
        let ask = Ask {
            id: "one".into(),
            what,
            reach: Reach::Container,
            always: vec![],
            choices: vec![],
            state: AskState::Open,
        };
        let card = view::card(&ask, "dev", Words::EN);
        assert!(card.title.starts_with(verb));
        if id.is_empty() {
            assert!(!card.title.contains("web"));
        }
        if line == "docker rm -f web" {
            assert_eq!(card.title, "Delete the web container in dev?");
        }
    }
}

#[test]
fn extra_files_and_network_access_need_the_person_in_every_preset() {
    use serde_json::json;
    for p in [Preset::Ask, Preset::LookOnly, Preset::Approve, Preset::All] {
        let mut driver = codex::Codex::new(p.rights(), ".", None);
        driver.line(&json!({"method":"turn/started","params":{"turn":{"id":"one"}}}));
        let request = json!({"id":7,"method":"item/permissions/requestApproval","params":{
            "turnId":"one","reason":"Check <docs>","permissions":{"fileSystem":{"write":["/work","/tmp/x"]},"network":{"enabled":true}}
        }});
        let mut talk = Talk::new(Provider::Codex, p.rights());
        talk.say("start");
        for event in driver.line(&request).events {
            assert!(talk.on(event, SystemTime::UNIX_EPOCH).is_empty());
        }
        let ask = talk.shown().asks().next().unwrap();
        assert!(ask.always.is_empty() && !ask.choices.contains(&Choice::Always));
        let card = view::card(ask, "dev", Words::EN);
        assert_eq!(card.title, "Give more access for this reply?");
        assert!(
            matches!(&card.body, Body::Grant(lines) if lines == &["Can change files in /work","Can change files in /tmp/x","Can use the internet freely","“Check <docs>”"])
        );
        assert!(card.risk.is_some());
        let korean = view::card(ask, "dev", Words::KO);
        assert_eq!(korean.title, "이번 답변 동안 권한을 더 줄까요?");
        assert!(talk.answer("7", Choice::Always).is_empty());
        let order = talk.answer("7", Choice::Once).pop().unwrap();
        assert_eq!(
            driver.order(order).send[0]["result"]["permissions"],
            request["params"]["permissions"]
        );
    }
}

#[test]
fn a_lookalike_dot_never_hides_the_real_host() {
    for dot in ['\u{2024}', '\u{fe52}', '\u{ff0e}', '\u{3002}', '\u{ff61}'] {
        let b = blocks(&format!("[safe{dot}example](https://other.example)"));
        assert!(matches!(&b[..],[Block::Text(s)] if text(s).ends_with(" [other.example]")));
    }
}

#[test]
fn appended_words_leave_finished_blocks_in_place() {
    let mut prose = Prose::default();
    assert_eq!(prose.set("One\n\nTwo\n\nThree"), 0);
    assert_eq!(prose.set("One\n\nTwo\n\nThree!"), 2);
    assert_eq!(prose.set("One\n\nTwo\n\nThree!"), 3);
    assert_eq!(prose.set("One\n\nTwo"), 2);
    assert_eq!(prose.set("One\n\nAgain"), 1);
}

#[test]
fn open_code_keeps_its_position_and_contents_when_the_fence_closes() {
    let mut prose = Prose::default();
    for fence in ["```", "~~~~"] {
        let start = format!("Text\n\n{fence}rust extra\nlet n = 1;\n");
        prose.set(&start);
        assert!(
            matches!(&prose.blocks()[1], Block::Code {lang, text, open:true}
            if lang=="rust" && text=="let n = 1;\n")
        );
        assert_eq!(prose.set(&format!("{start}{fence}")), 1);
        assert!(
            matches!(&prose.blocks()[1], Block::Code {text, open:false, ..} if text=="let n = 1;\n")
        );
    }
}

#[test]
fn remote_images_are_links_and_impostor_links_show_their_destination() {
    let b = blocks(
        "[https://safe.example](https://else.example/a) ![bird](https://pics.example/bird) [bad](javascript:alert) [mail](mailto:user@example.org)",
    );
    let [Block::Text(spans)] = &b[..] else {
        panic!()
    };
    let line = text(spans);
    assert!(line.contains("[else.example]"));
    assert!(line.contains("bird") && line.contains("bad") && line.contains("mail"));
    assert!(
        spans
            .iter()
            .any(|s| s.link.as_deref() == Some("https://pics.example/bird"))
    );
    assert!(
        spans
            .iter()
            .filter_map(|s| s.link.as_deref())
            .all(|l| l.starts_with("https://"))
    );
}

#[test]
fn markup_is_inert_and_unicode_control_characters_cannot_hide_text() {
    let b = blocks("<script>alert(1)</script>\n\nabc\u{202e}xyz\u{1b}");
    assert!(matches!(&b[0],Block::Text(s) if text(s).contains("<script>alert(1)</script>")));
    assert!(matches!(&b[1],Block::Text(s) if text(s)=="abc�xyz�"));
}

#[test]
fn a_letter_at_a_time_and_a_complete_message_give_the_same_blocks() {
    for sample in [
        "# 첫 줄\n\nA **bold** *word*, ~~gone~~ and `code`.\n\n---\n\n> quote\n>\n> - A\n> - B\n",
        "3. first\n4. second\n\n   another paragraph\n\n5. last\n\nend",
        "a | b\n--|--\n1|**two**\n\n```js\nexample\n```\n\ntail",
        "[a][id]\n\nfirst\n\nsecond\n\n[id]: https://real.example\n",
        "alpha\n\nsecond\n---\n\n![a](https://host.test/image)\n\nfinal\n",
        "a\n\n    code\n\n    more\n\nplain text",
        "before\n\n> \u{60}\u{60}\u{60}sh\n> echo 1\n> \u{60}\u{60}\u{60}\n\nlast",
        "A\n\nB\nC\n---\n\nD\n\nE\n\n* * *\n",
        "first\n\n[id]: https://docs.example\n\nother\n\n[a][id]\n\n[more][ref]\n\n[ref]: https://new.example",
        "hello\n\n   <div>\nabc\n\nfoo\n\n<!-- hello\n\nend -->\nworld",
        "A\r\n\r\n- one\r\n- two\r\n\r\n\u{60}\u{60}\u{60}sh\r\necho 1\r\n\u{60}\u{60}\u{60}",
        "***\n[abc]: https://example.org\n<b>\n",
        "### hi\n[abc]: https://example.org\n1. hi\n",
        ":::\n\r\n> b\n1.\n|:--:|\n|:--:|\n--",
        "x\r\ry\r\rhi",
        "- prefix\n  > hello\n  > world\n\n- bullet\n\ntrailing",
    ] {
        let mut prose = Prose::default();
        for (at, c) in sample.char_indices() {
            let prefix = &sample[..at + c.len_utf8()];
            prose.set(prefix);
            assert_eq!(prose.blocks(), blocks(prefix), "at byte {at}");
        }
    }
}

#[test]
fn extreme_nesting_and_long_messages_stay_bounded() {
    let nested = format!("{}ok", "> ".repeat(10_000));
    let b = blocks(&nested);
    let mut tail = b.as_slice();
    for _ in 0..6 {
        let [Block::Quote(inner)] = tail else {
            panic!()
        };
        tail = inner;
    }
    assert!(matches!(tail,[Block::Text(s)] if text(s).ends_with("ok")));
    let a = "a".repeat(200 * 1024);
    assert!(matches!(&blocks(&a)[..], [Block::Text(s)] if text(s)==a));
}

#[test]
fn a_long_reply_and_its_next_piece_stay_responsive() {
    use std::time::{Duration, Instant};

    for part in [
        "a",
        "## Output\n\nThe **first** result is `ok`.\n\n- one\n- two\n\n",
    ] {
        let mut message = part.repeat(204_800 / part.len() + 1);
        message.truncate(204_800);
        let mut prose = Prose::default();
        let start = Instant::now();
        prose.set(&message);
        let first = start.elapsed();
        message.push_str(" again");
        let start = Instant::now();
        let changed = prose.set(&message);
        let next = start.elapsed();
        assert!(changed + 2 >= prose.blocks().len());
        eprintln!("200 KiB in {first:?}, next piece in {next:?}");
        assert!(first < Duration::from_secs(3));
        assert!(next < Duration::from_millis(500));
    }
}

#[test]
fn indented_fences_inside_code_are_content() {
    for suffix in ["    ```", ">```"] {
        let b = blocks(&format!("```\nline\n{suffix}"));
        assert!(matches!(&b[..], [Block::Code { open:true, text,.. }] if text.ends_with(suffix)));
    }
}

fn change(kind: Kind, path: &str, diff: &str) -> Change {
    Change {
        path: path.into(),
        kind,
        plus: 2,
        minus: 1,
        diff: diff.into(),
    }
}

fn command_in_dev(line: &str) -> What {
    What::Command {
        line: line.into(),
        folder: "/home/dev".into(),
    }
}

fn action(key: &str) -> What {
    match key {
        "command" => command_in_dev("ls"),
        "port" => command_in_dev("nc -l 7000"),
        "power" => command_in_dev("poweroff"),
        "file.add" => What::Files(vec![change(Kind::Added, "src/main.rs", "")]),
        "file.change" => What::Files(vec![change(Kind::Changed, "src/main.rs", "")]),
        "file.remove" => What::Files(vec![change(Kind::Removed, "src/main.rs", "")]),
        "files" => What::Files(vec![
            change(Kind::Added, "a", ""),
            change(Kind::Removed, "b", ""),
        ]),
        "app" => What::App { id: "api".into() },
        "search" => What::Search("crabs".into()),
        "fetch" => What::Fetch("https://docs.example/manual/".into()),
        "tool" => What::Tool {
            server: "team".into(),
            name: "api".into(),
        },
        "screen.see" => What::Screen(ScreenAct::See),
        "screen.click" => What::Screen(ScreenAct::Click),
        "screen.type" => What::Screen(ScreenAct::Type),
        "screen.scroll" => What::Screen(ScreenAct::Scroll),
        key if key.starts_with("screen.") => screen_action(&key[7..], "17"),
        "question" => What::Question(vec![Query {
            text: "Which one?".into(),
            ..Query::default()
        }]),
        "plan" => What::Plan("Apply the plan?".into()),
        _ => {
            let (kind, act) = key.split_once('.').unwrap();
            let kind = match kind {
                "container" => ContainerKind::Container,
                "image" => ContainerKind::Image,
                "volume" => ContainerKind::Volume,
                "network" => ContainerKind::Network,
                _ => panic!("unknown action {key}"),
            };
            What::Container {
                kind,
                name: "api".into(),
                act: act.into(),
            }
        }
    }
}

fn ask(what: What) -> Ask {
    Ask {
        id: "q".into(),
        reach: what.reach(),
        what,
        always: vec![],
        choices: vec![Choice::Once, Choice::No],
        state: AskState::Open,
    }
}

fn screen_action(name: &str, text: &str) -> What {
    What::Screen(ScreenAct::Action(screen::ScreenAction {
        name: name.into(),
        text: text.into(),
        title: "Editor".into(),
        point: None,
        to: None,
        reading: matches!(name, "look" | "windows" | "wait"),
    }))
}

#[test]
fn screen_steps_keep_the_supplied_mask_and_questions_show_the_whole_action() {
    let long = "1".repeat(4096);
    for (name, text, icon) in [
        ("look", "", Icon::Screen),
        ("type", "••••", Icon::Screen),
        ("scroll", "down", Icon::Pointer),
        ("click", "left", Icon::Pointer),
        ("drag", "left", Icon::Pointer),
        ("key", "Enter", Icon::Screen),
        ("open", "https://example.org", Icon::Globe),
        ("open", "editor", Icon::App),
        ("windows", "", Icon::Screen),
        ("windows_show", "17", Icon::Screen),
        ("windows_close", "17", Icon::Screen),
        ("wait", long.as_str(), Icon::Screen),
        ("other", "18", Icon::Tool),
    ] {
        let step = Step::new("step", screen_action(name, text));
        let line = view::line(&step, Words::EN);
        assert_eq!(line.icon, icon);
        assert_eq!(line.mono.as_deref(), Some(text));
        let card = view::card(&ask(screen_action(name, text)), "dev", Words::EN);
        assert_eq!(card.detail.as_deref(), Some("Editor"));
        let Body::Command { line, folder } = card.body else {
            panic!()
        };
        assert_eq!(line, text);
        assert!(folder.is_empty());
    }
}

#[test]
fn every_action_keeps_its_words_as_its_mark_changes() {
    use AskState::*;
    use StepState::*;
    let mut rows = include_str!("data/ai-lines.tsv").lines().skip(4);
    let answers = [rows.next().unwrap(), rows.next().unwrap()];
    rows.next();
    for row in rows {
        let cells: Vec<_> = row.split('\t').collect();
        assert_eq!(cells.len(), 7);
        let key = cells[0];
        let mut step = Step::new("step", action(key));
        let mut request = ask(action(key));
        for (i, words) in [Words::EN, Words::KO].into_iter().enumerate() {
            let at = 1 + i * 3;
            for (state, tone) in [
                (Waiting, Tone::Warn),
                (Running, Tone::Now),
                (Done, Tone::Good),
                (Failed, Tone::Bad),
                (StepState::Refused, Tone::Warn),
                (Unknown, Tone::Quiet),
            ] {
                step.state = state;
                let line = view::line(&step, words);
                assert_eq!(line.label, cells[at], "{key} {state:?}");
                assert_eq!(line.tone, tone, "{key} {state:?}");
            }
            let states = [
                Open,
                Allowed,
                AskState::Refused,
                Answered,
                Withdrawn,
                Unanswered,
            ];
            assert_eq!(answers[i].split('\t').count(), 1 + states.len());
            for (state, answer) in states.into_iter().zip(answers[i].split('\t').skip(1)) {
                request.state = state;
                let card = view::card(&request, "dev", words);
                assert_eq!(card.title, cells[at + 1], "{key} {state:?}");
                assert_eq!(card.risk.unwrap_or("-"), cells[at + 2], "{key} {state:?}");
                assert_eq!(card.answer.unwrap_or("-"), answer);
                assert_eq!(card.buttons.is_empty(), state != Open);
            }
        }
    }
}

#[test]
fn a_question_keeps_the_entire_command_and_the_exact_order_of_its_buttons() {
    let line = format!("docker restart api\r\u{1b}[0m\n{}", "x".repeat(300));
    let mut request = ask(command_in_dev(&line));
    request.choices = vec![Choice::NoAndStop, Choice::Once, Choice::Always, Choice::No];
    request.always = vec![Reach::Command, Reach::Internet, Reach::Port];
    let card = view::card(&request, "dev", Words::EN);
    assert!(
        matches!(card.body,Body::Command{line,folder} if line==format!("docker restart api��[0m\n{}", "x".repeat(300)) && folder=="/home/dev")
    );
    assert_eq!(
        card.buttons
            .iter()
            .map(|(_, label)| *label)
            .collect::<Vec<_>>(),
        ["Deny and stop", "Allow once", "Always allow", "Deny"]
    );
    assert_eq!(
        card.always.as_deref(),
        Some("No more questions in dev for: Command, Internet, Port")
    );
    assert!(card.why.contains(&"Internet") && card.why.contains(&"Port"));
    let card = view::card(&ask(command_in_dev("docker restart api")), "dev", Words::KO);
    assert_eq!(card.title, "api 컨테이너를 다시 시작할까요?");
    assert!(matches!(card.body,Body::Command {line,..} if line=="docker restart api"));
}

#[test]
fn names_are_short_only_in_labels_and_cannot_reverse_text() {
    let long = format!("{}끝", "가".repeat(100));
    let mut step = Step::new("s", What::App { id: long.clone() });
    step.took = Some(Duration::from_secs(4));
    let line = view::line(&step, Words::EN);
    assert_eq!(line.label.chars().count(), 65);
    assert!(line.label.contains('…') && line.label.ends_with('끝'));
    assert_eq!(line.took.as_deref(), Some("4 s"));
    assert_eq!(line.icon, Icon::App);
    assert_eq!(
        view::card(&ask(step.what), "dev", Words::EN).detail,
        Some(long)
    );
    let file = view::file(&change(Kind::Removed, "src/x\u{202e}txt", ""));
    assert_eq!(file.name, "x�txt");
    assert_eq!(file.folder, "src");
    let empty = What::Container {
        kind: ContainerKind::Container,
        name: String::new(),
        act: "restart".into(),
    };
    assert_eq!(
        view::card(&ask(empty), "dev", Words::KO).title,
        "dev에서 컨테이너를 다시 시작할까요?"
    );
}

#[test]
fn hunk_numbers_only_advance_on_the_side_that_changed() {
    let mut c = change(
        Kind::Changed,
        "a",
        "\u{002d}-- a/file\n+++ b/file\n@@ -12,2 +20,3 @@ main\n kept\n-old\n+new\n+++text\n@@ -0,0 +44 @@\n+last",
    );
    c.diff.cut = 3;
    let f = view::file(&c);
    assert!(f.cut);
    assert_eq!((f.plus, f.minus), (2, 1));
    let rows: Vec<_> = f
        .lines
        .iter()
        .filter(|r| r.old.is_some() || r.new.is_some())
        .map(|r| (r.kind, r.old, r.new, r.text.as_str()))
        .collect();
    use DiffKind::*;
    assert_eq!(
        rows,
        [
            (Context, Some(12), Some(20), "kept"),
            (Removed, Some(13), None, "old"),
            (Added, None, Some(21), "new"),
            (Added, None, Some(22), "++text"),
            (Added, None, Some(44), "last")
        ]
    );
}

#[test]
fn a_partial_diff_and_a_binary_notice_do_not_invent_line_numbers() {
    for s in [
        "Binary files a and b differ",
        "-old\n+new",
        "@@ broken @@\n+x",
        "some text",
    ] {
        let f = view::file(&change(Kind::Changed, "a", s));
        assert!(
            f.lines
                .iter()
                .all(|l| l.kind == DiffKind::Plain && l.old.is_none() && l.new.is_none())
        );
        assert_eq!(
            f.lines
                .iter()
                .map(|l| l.text.as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            s
        );
    }
}

#[test]
fn the_preset_descriptions_agree_with_every_permission() {
    use Rule::{Allow, Ask, Block};
    for (preset, rules) in [
        (
            Preset::LookOnly,
            [Ask, Block, Block, Block, Block, Block, Block, Block],
        ),
        (Preset::Ask, [Allow, Ask, Ask, Ask, Ask, Ask, Ask, Ask]),
        (
            Preset::Approve,
            [Allow, Allow, Allow, Ask, Allow, Allow, Ask, Ask],
        ),
        (
            Preset::All,
            [Allow, Allow, Allow, Allow, Allow, Allow, Allow, Ask],
        ),
    ] {
        let (_, en) = view::preset(Some(preset), Words::EN);
        let (_, ko) = view::preset(Some(preset), Words::KO);
        assert_eq!(
            Reach::ALL.map(|r| preset.rights()[r]),
            rules,
            "Review {preset:?} in both languages. {en} / {ko}"
        );
        assert_ne!(en, ko);
    }
}

fn head() -> Head {
    Head {
        chat: ChatId::try_from("abcdefghijklmnop".to_string()).unwrap(),
        vm: "dev".into(),
        provider: Provider::Claude,
        title: "Fix the page".into(),
        folder: "/src".into(),
        model: None,
        session: None,
        effort: None,
        made: SystemTime::UNIX_EPOCH,
        changed: SystemTime::UNIX_EPOCH,
        phase: Phase::Idle,
        last: "one\ntwo".into(),
        asks: 0,
    }
}

#[test]
fn an_open_question_says_the_agent_is_waiting() {
    let s = Shown {
        phase: Phase::Asking,
        ..Shown::default()
    };
    assert_eq!(
        view::status(&s, Provider::Claude, Words::EN),
        "Claude is waiting for your answer"
    );
    assert_eq!(
        view::status(&s, Provider::Claude, Words::KO),
        "Claude가 대답을 기다립니다"
    );
}

#[test]
fn a_running_sandbox_has_the_same_short_label_as_an_active_container() {
    for w in [Words::EN, Words::KO] {
        assert_eq!(w.t("state.running"), w.t("containers.on"));
        assert_eq!(w.t("cell.running"), w.t("containers.on"));
    }
}

#[test]
fn the_sidebar_follows_the_current_turn_and_names_the_face_that_owns_it() {
    let h = head();
    let w = Words::KO;
    let mut s = Shown::default();
    assert_eq!(view::row(&h, None, w).line, "one two");
    s.phase = Phase::Starting;
    assert_eq!(view::row(&h, Some(&s), w).line, "시작하는 중");
    s.phase = Phase::Working;
    assert_eq!(view::row(&h, Some(&s), w).line, "생각하는 중");
    s.touching = Some(action("network.create"));
    assert_eq!(view::row(&h, Some(&s), w).line, "api 네트워크 만들기");
    s.phase = Phase::Asking;
    assert_eq!(view::row(&h, Some(&s), w).line, "허락 기다림");
    s.items.push(Item::Ask(ask(action("question"))));
    assert_eq!(view::row(&h, Some(&s), w).line, "답 기다림");
    s.phase = Phase::Working;
    assert_eq!(view::status(&s, h.provider, w), "Claude 작업 중");
    for (face, line) in [
        ("web", "브라우저에서 쓰는 중"),
        ("tui", "터미널에서 쓰는 중"),
        ("window", "다른 창에서 쓰는 중"),
    ] {
        s.following = Some(face.into());
        assert_eq!(view::row(&h, Some(&s), w).line, line);
    }
}

#[test]
fn a_chat_ends_with_the_cause_of_this_turn_only() {
    let h = head();
    let w = Words::KO;
    let mut s = Shown {
        phase: Phase::Ended(EndOf::Lost),
        ..Shown::default()
    };
    let end = |s: &Shown| view::end(s, &h, w).unwrap();
    assert_eq!(end(&s).help, Some(Help::Reconnect));
    s.items.push(Item::Note(Note::Off));
    assert_eq!(end(&s).help, Some(Help::TurnOn));
    assert_eq!(view::row(&h, Some(&s), w).line, "샌드박스 꺼짐");
    s.items.push(Item::Person(Said::default()));
    s.phase = Phase::Ended(EndOf::Failed("bad\u{1b} input".into()));
    assert_eq!(end(&s).help, Some(Help::Again));
    assert_eq!(end(&s).detail.as_deref(), Some("bad� input"));
    s.items.push(Item::Note(Note::Exited(Some(12))));
    assert_eq!(end(&s).help, Some(Help::Restart));
    assert_eq!(end(&s).detail.as_deref(), Some("종료 코드 12"));
    s.items.push(Item::Person(Said::default()));
    s.phase = Phase::Ended(EndOf::Stopped);
    assert_eq!(end(&s).text, "내가 멈췄습니다.");
    assert_eq!(end(&s).help, None);
    s.phase = Phase::Ended(EndOf::Done);
    assert!(view::end(&s, &h, w).is_none());
    s.usage = Some(Usage {
        limits: vec![Limit {
            used: Some(100.0),
            ..Limit::default()
        }],
        ..Usage::default()
    });
    assert_eq!(end(&s).text, "한도에 닿았습니다.");
    assert_eq!(end(&s).detail, None);
    s.phase = Phase::Working;
    assert!(view::end(&s, &h, w).is_none());
}

#[test]
fn a_missing_prerequisite_offers_one_way_forward() {
    let h = head();
    for (blocker, help, label) in [
        (view::Blocker::Login, Help::Login, "로그인"),
        (view::Blocker::Missing, Help::Install, "설치"),
        (view::Blocker::Folder, Help::Folder, "폴더 고르기"),
    ] {
        let end = view::blocked(&h, blocker, Words::KO);
        assert_eq!(end.help, Some(help));
        assert_eq!(help.label(Words::KO), label);
    }
}

#[test]
fn each_sample_opens_with_an_answer_about_its_own_request() {
    use std::time::{Duration, Instant};
    for (run, en, ko) in [
        (
            Run::Volume,
            "I checked that no container uses the data volume. None does.",
            "data 볼륨을 쓰는 컨테이너가 없는지 먼저 봤습니다. 쓰는 것이 없습니다.",
        ),
        (
            Run::Refused,
            "I will see which containers use the volume.",
            "어느 컨테이너가 볼륨을 쓰는지 보겠습니다.",
        ),
        (
            Run::Lost,
            "I will read the latest logs.",
            "최근 로그를 읽겠습니다.",
        ),
        (
            Run::Long,
            "I will run the tests and sum up the result.",
            "시험을 돌리고 결과를 정리하겠습니다.",
        ),
    ] {
        for (korean, answer) in [(false, en), (true, ko)] {
            let mut sample = Sample::new(run, korean);
            let now = Instant::now();
            sample.order(Order::Say {
                text: "test".into(),
                model: None,
                effort: None,
            });
            assert!(matches!(sample.frame(now), Some(Event::Turn)));
            assert!(
                matches!(sample.frame(now + Duration::from_secs(1)), Some(Event::Text { add, .. }) if add == answer)
            );
        }
    }
}

#[test]
fn limits_use_the_largest_whole_unit_and_resets_count_from_the_callers_time() {
    let usage = Usage {
        limits: [(10080, 86430), (2880, 3601), (300, 3599), (90, 20)]
            .map(|(minutes, left)| Limit {
                minutes: Some(minutes),
                resets: Some(500 + left),
                ..Limit::default()
            })
            .into(),
        ..Usage::default()
    };
    let now = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(500);
    let gauges = view::gauges(&usage, now, Words::EN);
    assert_eq!(
        gauges.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(),
        ["Weekly", "2 d", "5 h", "90 min"]
    );
    assert_eq!(gauges[0].reset.as_deref(), Some("Refills in 1 d"));
    assert_eq!(gauges[1].reset.as_deref(), Some("Refills in 1 h"));
    let gauges = view::gauges(&usage, now, Words::KO);
    assert_eq!(gauges[0].label, "주간");
    assert_eq!(gauges[2].reset.as_deref(), Some("59분 뒤 다시 채워짐"));
    assert_eq!(gauges[3].reset.as_deref(), Some("1분 뒤 다시 채워짐"));
}

#[test]
fn account_usage_shows_only_reported_figures_and_valid_reset_times() {
    let mut u = Usage::default();
    let w = Words::EN;
    let now = SystemTime::UNIX_EPOCH;
    assert!(view::gauges(&u, now, w).is_empty());
    u.input = Some(0);
    u.cost = Some(f64::NAN);
    u.limits.push(Limit {
        used: Some(78.0),
        minutes: Some(300),
        resets: Some(3600),
        ..Limit::default()
    });
    u.limits.push(Limit {
        used: Some(100.0),
        resets: Some(u64::MAX),
        ..Limit::default()
    });
    let gauges = view::gauges(&u, now, w);
    assert_eq!(gauges.len(), 3);
    assert_eq!(gauges[0].value, "0");
    assert_eq!(gauges[1].percent, Some(78.0));
    assert_eq!(gauges[1].value, "78%");
    assert_eq!(gauges[1].reset.as_deref(), Some("Refills in 1 h"));
    assert_eq!(gauges[2].tone, Tone::Warn);
    assert_eq!(gauges[2].reset, None);
    let mut a = Agent {
        known: now,
        provider: Provider::Codex,
        path: None,
        state: Availability::Missing,
        email: None,
    };
    assert_eq!(
        view::agent(&a, Words::KO),
        ("설치 안 됨".to_owned(), Tone::Quiet)
    );
    a.state = Availability::Ready("1.0".into());
    assert_eq!(view::agent(&a, w), ("Ready".to_string(), Tone::Good));
    let checked = now + std::time::Duration::from_secs(90_000);
    assert_eq!(view::offline_at(&a, checked, w), "Off · checked 1 d ago");
    assert_eq!(
        view::offline_at(&a, checked, Words::KO),
        "꺼짐 · 1일 전에 확인함"
    );
}

#[test]
fn english_counts_agree_with_the_noun_and_korean_has_one_count_form() {
    assert_eq!(
        Words::EN.count("ai.all_quit", 1),
        "1 chat is running. Closing the app will stop it."
    );
    assert_eq!(
        Words::EN.count("ai.all_quit", 3),
        "3 chats are running. Closing the app will stop them."
    );
    assert_eq!(
        Words::KO.count("ai.all.confirm", 3),
        "실행 중인 대화 3개를 모두 멈출까요?"
    );
}

#[test]
fn styles_tables_and_list_numbers_reach_the_reader() {
    let b = blocks(
        "# **title**\n\n7. *first*\n8. second\n\n---\n\nA | B\n--|--\n~~gone~~ | \u{60}code\u{60}",
    );
    assert!(matches!(&b[0],Block::Title(1,s) if s[0].bold));
    assert!(
        matches!(&b[1], Block::List { first:Some(7),items } if items.len()==2 && matches!(&items[0][0],Block::Text(s) if s[0].italic))
    );
    assert!(matches!(&b[2], Block::Line));
    assert!(
        matches!(&b[3],Block::Table { head,rows } if head.len()==2 && rows[0][0][0].gone && rows[0][1][0].code)
    );
}

#[test]
fn a_safe_link_never_hides_its_actual_host_behind_other_words() {
    let b = blocks(
        "[**safe.example**](https://evil.example/x) [same.example](https://same.example/x) [x](http://safe.example@else.example) [bad](file:///etc/hosts)",
    );
    let [Block::Text(s)] = &b[..] else { panic!() };
    assert!(text(s).contains("safe.example [evil.example]"));
    assert!(!text(s).contains("[same.example]"));
    assert_eq!(s.iter().filter(|s| s.link.is_some()).count(), 2);
}

#[test]
fn a_port_row_supplied_by_the_program_adds_the_risk_even_for_a_plain_command() {
    let mut a = ask(command_in_dev("run-service"));
    a.always = vec![Reach::Command, Reach::Port];
    a.choices.push(Choice::Always);
    let c = view::card(&a, "dev", Words::EN);
    assert_eq!(c.risk, Some("This computer can connect to the port."));
    assert_eq!(c.why, ["Port"]);
}

#[test]
fn the_full_sandbox_name_stays_in_a_question_about_a_long_name() {
    let vm = "e\u{301}".repeat(61);
    let a = ask(action("screen.see"));
    let c = view::card(&a, &vm, Words::EN);
    assert!(c.title.contains('…'));
    assert!(c.detail.as_ref().is_some_and(|full| full == &vm));
}

#[test]
fn the_first_changed_block_accounts_for_disappearing_reference_definitions() {
    let mut p = Prose::default();
    p.set("See [docs].\n\nx\n\ny\n\n[docs]: https://first.example");
    assert_eq!(
        p.set("See [docs].\n\nx\n\ny\n\n[docs]: https://new.example"),
        0
    );
    assert_eq!(p.set("See [docs].\n\nx\n\ny"), 0);
}

#[test]
fn secret_answers_and_program_output_are_absent_from_debug_text() {
    let input = "private-sample";
    let mut a = ask(What::Question(vec![Query {
        text: input.into(),
        secret: true,
        ..Query::default()
    }]));
    a.choices = vec![Choice::Told(vec![("q".into(), vec![input.into()])])];
    let c = view::card(&a, "dev", Words::KO);
    let l = view::line(&Step::new("step", command_in_dev(input)), Words::EN);
    let b = blocks(input);
    let f = view::file(&change(Kind::Changed, "a", input));
    assert!(!format!("{c:?} {l:?} {b:?} {f:?}").contains(input));
}

#[test]
fn replacing_a_reply_restarts_before_its_leading_blank_lines_and_definitions() {
    let mut prose = Prose::default();
    prose.set("\n\n\nhello");
    prose.set("x");
    assert_eq!(prose.blocks(), blocks("x"));
    let first = "[url]: https://real.example\n\n[link][url]";
    prose.set(first);
    let next = format!("{first} and more");
    prose.set(&next);
    assert_eq!(prose.blocks(), blocks(&next));
}

#[test]
fn the_usage_bar_changes_from_green_to_amber_at_eighty_percent() {
    let usage = Usage {
        limits: [12.0, 79.0, 80.0, 100.0]
            .map(|p| Limit {
                used: Some(p),
                ..Limit::default()
            })
            .into(),
        ..Usage::default()
    };
    let gauges = view::gauges(&usage, SystemTime::UNIX_EPOCH, Words::EN);
    assert_eq!(
        gauges.iter().map(|g| g.tone).collect::<Vec<_>>(),
        [Tone::Good, Tone::Good, Tone::Warn, Tone::Warn]
    );
}

#[test]
fn a_link_with_an_address_and_more_words_still_identifies_the_real_host() {
    let b = blocks("[Sign in at **safe.example** now](https://other.example/session)");
    assert!(matches!(&b[..],[Block::Text(s)] if text(s).ends_with(" [other.example]")));
}

#[test]
fn nested_inline_markup_also_stops_after_six_levels() {
    let b = blocks("> > > > > > **plain**");
    let mut tail = b.as_slice();
    for _ in 0..6 {
        let [Block::Quote(inner)] = tail else {
            panic!()
        };
        tail = inner;
    }
    assert!(matches!(tail,[Block::Text(s)] if !s[0].bold && text(s)=="**plain**"));
}

#[test]
fn many_styles_do_not_multiply_a_long_address_in_memory() {
    let b = blocks(&format!(
        "[{}](https://host.example/{})",
        "**word** ".repeat(300),
        "a".repeat(8000)
    ));
    let [Block::Text(s)] = &b[..] else { panic!() };
    assert!(text(s).starts_with("word word"));
    let bytes = s
        .iter()
        .filter_map(|s| s.link.as_deref())
        .map(str::len)
        .sum::<usize>();
    assert!((8000..=256 * 1024).contains(&bytes));
}

#[test]
fn the_sample_volume_request_keeps_both_its_warning_and_its_original_command() {
    let input = "podbag volume rm data";
    let a = ask(command_in_dev(input));
    let card = view::card(&a, "dev", Words::KO);
    assert_eq!(card.title, "data 볼륨을 삭제할까요?");
    assert_eq!(card.risk, Some("안에 있는 데이터도 삭제됩니다."));
    assert!(matches!(card.body, Body::Command {line, ..} if line==input));
    assert_eq!(
        view::line(&Step::new("rm", a.what), Words::EN).icon,
        Icon::Volume
    );
}

#[test]
fn every_permission_and_account_state_has_a_label_in_both_languages() {
    for row in Reach::ALL {
        let en = view::reach(row, Words::EN);
        let ko = view::reach(row, Words::KO);
        assert_ne!(en.0, ko.0);
        assert_ne!(en.1, ko.1);
    }
    for r in [Rule::Allow, Rule::Ask, Rule::Block] {
        assert_ne!(
            view::rule_of(Reach::Command, r, Words::EN),
            view::rule_of(Reach::Command, r, Words::KO)
        );
    }
    for state in [
        Availability::Missing,
        Availability::NoLogin,
        Availability::Old,
        Availability::Ready("1".into()),
    ] {
        let a = Agent {
            known: SystemTime::UNIX_EPOCH,
            provider: Provider::Codex,
            path: None,
            state,
            email: None,
        };
        assert_ne!(view::agent(&a, Words::EN).0, view::agent(&a, Words::KO).0);
    }
}

#[test]
fn action_rows_put_the_target_after_the_label_and_keep_it_in_the_tooltip() {
    for w in [Words::EN, Words::KO] {
        for (what, value) in [
            (
                What::App {
                    id: "my-editor".into(),
                },
                "my-editor",
            ),
            (
                What::Tool {
                    server: "lab".into(),
                    name: "lookup".into(),
                },
                "lookup",
            ),
            (
                What::Container {
                    kind: ContainerKind::Container,
                    act: "restart".into(),
                    name: "web".into(),
                },
                "web",
            ),
            (
                What::Fetch("https://example.com/page".into()),
                "example.com",
            ),
        ] {
            let step = Step::new("s", what);
            let row = view::step_row(&step, &view::line(&step, w), w);
            assert!(
                !row.title.is_empty() && !row.title.contains(value),
                "{}",
                row.title
            );
            assert!(row.detail.contains(value) && row.tooltip.contains(value));
        }
    }
}
