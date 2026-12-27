use firecrab_desktop::ai::*;
use std::fs;
use std::io::Write;
use std::time::{Duration, SystemTime};

struct Folder(std::path::PathBuf);
impl Folder {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("ai-test-{}", ChatId::new().unwrap()));
        fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn head() -> Head {
    Head::new(
        "dev",
        ChatId::new().unwrap(),
        &NewChat::new(Provider::Claude, "test"),
        SystemTime::UNIX_EPOCH,
    )
}

#[test]
fn older_file_and_network_permission_cards_still_open() {
    let dir = Folder::new();
    let store = Store::new(&dir.0).unwrap();
    let h = head();
    let mut writer = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    talk.say("check");
    for (key, what) in [
        ("files", What::Files(vec![])),
        ("net", What::Fetch("reason".into())),
    ] {
        talk.on(
            Event::Asks {
                id: key.into(),
                reach: what.reach(),
                what,
            },
            h.made,
        );
        talk.answer(key, Choice::No);
    }
    writer.save(&h, talk.shown()).unwrap();
    let history = writer.history().unwrap();
    assert!(
        history.shown.items.iter().any(
            |item| matches!(item,Item::Ask(Ask{what:What::Files(files),..}) if files.is_empty())
        )
    );
    assert!(
        history
            .shown
            .items
            .iter()
            .any(|item| matches!(item,Item::Ask(Ask{what:What::Fetch(why),..}) if why=="reason"))
    );
}

#[test]
fn only_one_face_drives_and_power_loss_leaves_no_approval() {
    let dir = Folder::new();
    let store = Store::new(&dir.0).unwrap();
    let h = head();
    let id = &h.chat;
    let mut writer = store.lock("dev", id, "window").unwrap().unwrap();
    let mut talk = Talk::new(Provider::Claude, Rights::default());
    talk.say("help");
    talk.on(
        Event::Asks {
            id: "1".into(),
            what: What::Screen(ScreenAct::Click),
            reach: Reach::Screen,
        },
        h.made,
    );
    writer.save(&h, talk.shown()).unwrap();
    assert!(store.lock("dev", id, "terminal").unwrap().is_none());
    let follower = store.follow("dev", id).unwrap();
    assert_eq!(follower.shown.following.as_deref(), Some("window"));
    assert_eq!(follower.shown.asks().count(), 1);
    let path = dir.0.join(format!("ai/dev/{id}.jsonl"));
    fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{\"Item\":")
        .unwrap();
    drop(writer);
    let mut writer = store.lock("dev", id, "terminal").unwrap().unwrap();
    let loaded = writer.history().unwrap();
    assert_eq!(loaded.shown.phase, Phase::Ended(EndOf::Lost));
    assert!(
        matches!(&loaded.shown.items[..],[_,Item::Ask(a),Item::Note(Note::Lost)] if a.state==AskState::Unanswered)
    );
    writer.rename("next").unwrap();
    assert_eq!(writer.history().unwrap().head.title, "next");
    writer.forget().unwrap();
    assert!(!path.exists());
}

#[test]
fn transcripts_and_debug_omit_sensitive_words_and_keep_only_the_last_output() {
    let dir = Folder::new();
    let store = Store::new(&dir.0).unwrap();
    let h = head();
    let secrets = [
        "sk-example",
        "ghp_example",
        "github_pat_example",
        "AKIAEXAMPLE",
        "eyJexample.abc.def",
        "-----BEGIN PRIVATE KEY-----\nhidden\n-----END PRIVATE KEY-----",
        "password='long value'",
        "token=example",
        "secret=example",
        "me@example.com",
        "MY_VAR=private",
    ];
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    talk.say(&secrets.join(" "));
    let mut step = Step::new("a", What::Search("x".into()));
    step.output = Tail::from("a".repeat(97000).as_str());
    step.state = StepState::Done;
    talk.on(Event::Step(step), h.made);
    talk.on(Event::End(EndOf::Done), h.made);
    let mut held = store.lock("dev", &h.chat, "terminal").unwrap().unwrap();
    held.save(&h, talk.shown()).unwrap();
    let file = dir.0.join(format!("ai/dev/{}.jsonl", h.chat));
    let text = fs::read_to_string(&file).unwrap();
    for secret in secrets {
        assert!(!text.contains(secret));
        assert!(!format!("{talk:?}", talk = talk.shown()).contains(secret));
    }
    assert!(!text.contains("hidden"));
    assert!(
        matches!(held.history().unwrap().shown.items.last(),Some(Item::Step(s)) if s.output.text.len()==65536 && s.output.cut==97000-65536)
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(
            file.parent()
                .unwrap()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
    }
    assert!(store.lock("../dev", &h.chat, "bad").is_err());
}
#[test]
fn a_search_over_a_hundred_thousand_items_returns_the_newest_forty_chats() {
    let mut index = Index::default();
    for n in 0..200 {
        let mut h = head();
        h.made += Duration::from_secs(n);
        let item = Item::Agent(Said {
            text: "checkout button".into(),
            ..Said::default()
        });
        index.add(History {
            head: h,
            shown: Shown {
                items: vec![item; 500],
                ..Shown::default()
            },
        });
    }
    // Even a miss scans at most one indexed string per chat.
    assert_eq!(index.heads().count(), 200);
    let hits = index.find("CheckOUT", 80);
    assert_eq!(hits.len(), 40);
    assert_eq!(
        hits[0].head.made,
        SystemTime::UNIX_EPOCH + Duration::from_secs(199)
    );
    assert!(index.find("missing", 40).is_empty());
}

#[test]
fn a_full_chat_leaves_room_for_the_next_thousand_items() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut held = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    let items = (0..5003)
        .map(|n| {
            Item::Person(Said {
                text: n.to_string(),
                ..Said::default()
            })
        })
        .collect();
    let shown = Shown {
        items,
        ..Shown::default()
    };
    held.save(&h, &shown).unwrap();
    let history = held.history().unwrap();
    assert_eq!(history.shown.items.len(), 4000);
    assert!(matches!(history.shown.items.first(), Some(Item::Note(_))));
}

#[test]
fn redaction_stops_at_word_edges_and_at_the_end_of_a_value() {
    for s in [
        "pip install flask-cors",
        "git log --format=%H",
        "<div class=\"row\">",
        "The token expires soon.",
        "password\n= ordinary",
        "task-runner",
        "/root/desk-app",
        "mask-option",
        "name=value",
        "The token\nexpires now",
    ] {
        assert!(mask(s) == s);
    }
    for prefix in [
        "AKIA",
        "ASIA",
        "glpat-",
        "xoxb-",
        "xoxp-",
        "sk_live_",
        "rk_live_",
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "npm_",
        "AIza",
        "hf_",
        "sk-",
        "postgres://app:",
        "redis://:",
        "aws_secret_access_key = ",
        "SECRET_KEY = ",
        "secret_key_base: ",
        "\"aws_secret_access_key\": ",
        "device code: ",
        "Bearer ",
    ] {
        let end = if prefix.contains("://") { "@local" } else { "" };
        let masked = mask(&format!("{prefix}EXAMPLE{end} rest\nnext"));
        assert!(
            !masked.contains("EXAMPLE") && masked.ends_with(" rest\nnext"),
            "case {}",
            prefix.len()
        );
    }
    assert!(
        !mask(
            "-----BEGIN PGP PRIVATE KEY BLOCK-----\nEXAMPLE\n-----END PGP PRIVATE KEY BLOCK-----"
        )
        .contains("EXAMPLE")
    );
}

#[test]
fn a_follower_reads_exact_structural_fields_and_only_redacted_text() {
    let dir = Folder::new();
    let store = Store::new(&dir.0).unwrap();
    let mut h = head();
    h.chat = ChatId::try_from("AKIAabcdefghijkL".to_string()).unwrap();
    h.vm = "task-runner".into();
    h.folder = "/root/desk-app".into();
    h.title = "token=example".into();
    let mut t = Talk::new(h.provider, Rights::default());
    t.say("gho_example");
    t.on(
        Event::Ready {
            session: Some("task-demo".into()),
            model: Some("flask-model".into()),
            effort: Some("task-level".into()),
        },
        h.made,
    );
    t.on(
        Event::Step(Step::new(
            "task-id",
            What::Command {
                line: "echo glpat-example".into(),
                folder: h.folder.clone(),
            },
        )),
        h.made,
    );
    t.on(
        Event::Asks {
            id: "ask-id".into(),
            what: What::Search("ghs_example".into()),
            reach: Reach::File,
        },
        h.made,
    );
    let mut held = store.lock(&h.vm, &h.chat, "terminal").unwrap().unwrap();
    held.save(&h, t.shown()).unwrap();
    let path = dir
        .0
        .join("ai")
        .join(&h.vm)
        .join(format!("{}.jsonl", h.chat));
    let b = store.follow(&h.vm, &h.chat).unwrap();
    assert!(
        b.head.chat == h.chat
            && b.head.vm == h.vm
            && b.head.folder == h.folder
            && b.head.provider == h.provider
            && b.head.made == h.made
    );
    assert!(
        b.shown.model == t.shown().model
            && b.shown.effort == t.shown().effort
            && b.shown.session == t.shown().session
    );
    assert!(
        matches!(&b.shown.items[..],[_,Item::Step(s),Item::Ask(a)] if s.id=="task-id" && a.id=="ask-id" && matches!(&s.what,What::Command{folder,..} if folder==&h.folder))
    );
    assert!(!fs::read_to_string(&path).unwrap().contains("example"));
    assert_eq!(
        fs::read_to_string(path.with_extension("who")).unwrap(),
        "terminal"
    );
    fs::remove_file(path.with_extension("who")).unwrap();
    assert!(
        store
            .follow(&h.vm, &h.chat)
            .unwrap()
            .shown
            .following
            .is_some()
    );
}

#[test]
fn losing_a_line_does_not_hide_the_items_after_it() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut held = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    let mut t = Talk::new(h.provider, Rights::default());
    t.say("first");
    held.save(&h, t.shown()).unwrap();
    let file = root.0.join(format!("ai/dev/{}.jsonl", h.chat));
    fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .unwrap()
        .write_all(b"{\n")
        .unwrap();
    t.on(Event::Note(Note::Held), h.made);
    held.save(&h, t.shown()).unwrap();
    let result = held.history().unwrap();
    assert!(matches!(
        result.shown.items.last(),
        Some(Item::Note(Note::Held))
    ));
    assert!(matches!(
        result.shown.items.first(),
        Some(Item::Note(Note::Damaged(1)))
    ));
    assert_eq!(result.shown.items.len(), 3);
}

#[test]
fn a_deferred_message_does_not_take_a_later_question_with_it() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut held = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    let mut t = Talk::new(h.provider, Rights::default());
    t.say("first");
    t.on(Event::Turn, h.made);
    t.say("second");
    t.add(0);
    t.on(
        Event::Asks {
            id: "one".into(),
            reach: Reach::File,
            what: What::Search("path".into()),
        },
        h.made,
    );
    held.save(&h, t.shown()).unwrap();
    t.on(Event::Deferred("second".into()), h.made);
    t.on(Event::Note(Note::Held), h.made);
    held.save(&h, t.shown()).unwrap();
    assert!(store.follow("dev", &h.chat).unwrap().shown.items == t.shown().items);
}

#[test]
fn one_large_item_cannot_prevent_later_saves() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut held = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    let mut t = Talk::new(h.provider, Rights::default());
    t.say("first");
    let change = Change {
        path: "test".into(),
        kind: Kind::Changed,
        plus: 1,
        minus: 0,
        diff: Tail::from("a".repeat(65000).as_str()),
    };
    t.on(
        Event::Step(Step::new("files", What::Files(vec![change; 80]))),
        h.made,
    );
    t.on(
        Event::Step(Step::new(
            "large",
            What::Search("x".repeat(3 * 1024 * 1024)),
        )),
        h.made,
    );
    t.on(Event::Note(Note::Held), h.made);
    held.save(&h, t.shown()).unwrap();
    let saved = held.history().unwrap();
    assert!(
        matches!(&saved.shown.items[..],[_,Item::Step(_),Item::Step(s),Item::Note(Note::Held)] if s.id=="large")
    );
    for shown in [t.shown(), &saved.shown] {
        let Item::Step(step) = &shown.items[1] else {
            panic!()
        };
        let What::Files(files) = &step.what else {
            panic!()
        };
        assert!(
            files
                .iter()
                .all(|c| c.diff.text.len() <= 16384 && c.diff.text.len() + c.diff.cut == 65000)
        );
        assert!(files.iter().map(|c| c.diff.text.len()).sum::<usize>() <= 1024 * 1024);
    }
    let path = root.0.join(format!("ai/dev/{}.jsonl", h.chat));
    assert!(
        fs::read_to_string(path)
            .unwrap()
            .lines()
            .all(|s| s.len() < 2 * 1024 * 1024)
    );
}

#[test]
fn a_live_chat_trims_old_items_without_losing_a_pending_question() {
    let mut t = Talk::new(Provider::Claude, Rights::default());
    t.say("start");
    t.on(
        Event::Asks {
            id: "one".into(),
            reach: Reach::Screen,
            what: What::Screen(ScreenAct::Click),
        },
        SystemTime::UNIX_EPOCH,
    );
    for _ in 0..4999 {
        t.on(Event::Note(Note::Held), SystemTime::UNIX_EPOCH);
    }
    assert!(matches!(
        t.shown().items.first(),
        Some(Item::Note(Note::Older(1002)))
    ));
    assert_eq!(t.shown().items.len(), 4000);
    assert_eq!(t.answer("one", Choice::No).len(), 1);
    assert_eq!(t.shown().phase, Phase::Working);
}

#[test]
fn a_search_never_returns_the_unmasked_title() {
    let mut h = head();
    h.title = "start ghp_example end".into();
    let mut index = Index::default();
    index.add(History {
        head: h,
        shown: Shown::default(),
    });
    assert!(index.find("example", 1).is_empty());
}

#[test]
fn a_search_returns_only_one_matching_message_or_just_the_title() {
    let mut h = head();
    h.title = "Hidden title".into();
    let mut index = Index::default();
    let items = ["first", "둘째\n Match\tand MATCH", "last"].map(|s| {
        Item::Agent(Said {
            text: s.into(),
            ..Said::default()
        })
    });
    index.add(History {
        head: h,
        shown: Shown {
            items: items.into(),
            ..Shown::default()
        },
    });
    let hit = &index.find("match", 1)[0];
    assert_eq!(hit.piece, "둘째 Match and MATCH");
    assert_eq!(&hit.piece[hit.at.clone()], "Match");
    assert_eq!(
        hit.ranges
            .iter()
            .map(|range| &hit.piece[range.clone()])
            .collect::<Vec<_>>(),
        ["Match", "MATCH"]
    );
    assert!(hit.title_ranges.is_empty());
    let title = &index.find("hidden", 1)[0];
    assert!(title.piece.is_empty());
    assert_eq!(title.at, 0..0);
    assert_eq!(&title.head.title[title.title_ranges[0].clone()], "Hidden");
    assert!(title.ranges.is_empty());
    assert!(index.find("first\n둘째", 1).is_empty());
}

#[test]
fn the_sample_chats_include_recent_search_results_from_two_days() {
    let mut desk = firecrab_desktop::mock::Mock::chats(firecrab_desktop::words::Words::EN);
    let now = std::time::Instant::now();
    for i in 0..16 {
        desk.frame(now + Duration::from_secs(i));
    }
    let recent = &desk.find("checkout", 1)[0];
    let earlier = &desk.find("API logs", 1)[0];
    assert!(
        recent.when.duration_since(earlier.when).unwrap_or_default() >= Duration::from_secs(86400)
    );
    assert_eq!(
        view::hit_time(earlier, recent.when, firecrab_desktop::words::Words::KO),
        "1일 전"
    );
    assert_eq!(
        view::hit_time(earlier, recent.when, firecrab_desktop::words::Words::EN),
        "1 d ago"
    );
    assert!(!desk.find("data volume", 1).is_empty());
}

#[test]
fn a_search_keeps_the_original_spelling_within_a_short_safe_excerpt() {
    let mut h = head();
    h.changed += Duration::from_secs(10);
    let text = format!(
        "{} me@example.com 결제Button {}",
        "가".repeat(200),
        "ü".repeat(200)
    );
    let mut index = Index::default();
    let when = h.changed;
    index.add(History {
        head: h,
        shown: Shown {
            items: vec![Item::Agent(Said {
                text,
                ..Said::default()
            })],
            ..Shown::default()
        },
    });
    let hit = &index.find("결제button", 1)[0];
    assert!(hit.piece.chars().count() <= 80);
    assert_eq!(&hit.piece[hit.at.clone()], "결제Button");
    assert!(!hit.piece.contains('@'));
    assert_eq!(hit.when, when);
}

#[test]
fn the_last_change_sets_the_order_even_after_reopening_a_chat() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let mut h = head();
    let mut held = store.lock("dev", &h.chat, "one").unwrap().unwrap();
    held.save(&h, &Shown::default()).unwrap();
    let mut later = head();
    later.made += Duration::from_secs(1);
    later.changed = later.made;
    store
        .lock("dev", &later.chat, "two")
        .unwrap()
        .unwrap()
        .save(&later, &Shown::default())
        .unwrap();
    h.changed += Duration::from_secs(3);
    held.save(&h, &Shown::default()).unwrap();
    assert_eq!(store.index().unwrap().find("test", 2)[0].head.chat, h.chat);
    assert_eq!(held.history().unwrap().head.changed, h.changed);
}

#[test]
fn appending_one_line_after_compaction_keeps_the_same_older_count() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut lock = store.lock("dev", &h.chat, "one").unwrap().unwrap();
    let mut shown = Shown {
        items: vec![Item::Note(Note::Held); 5001],
        ..Shown::default()
    };
    lock.save(&h, &shown).unwrap();
    shown.items.push(Item::Note(Note::Resumed));
    lock.save(&h, &shown).unwrap();
    let after = lock.history().unwrap();
    assert_eq!(after.shown.items.len(), 4001);
    assert!(matches!(
        after.shown.items[0],
        Item::Note(Note::Older(1002))
    ));
}

#[test]
fn a_follower_also_redacts_a_transcript_from_an_older_version() {
    let root = Folder::new();
    let store = Store::new(&root.0).unwrap();
    let h = head();
    let mut held = store.lock("dev", &h.chat, "window").unwrap().unwrap();
    held.save(&h, &Shown::default()).unwrap();
    let file = root.0.join(format!("ai/dev/{}.jsonl", h.chat));
    let mut append = fs::OpenOptions::new().append(true).open(&file).unwrap();
    let item = Item::Person(Said {
        text: "glpat-example".into(),
        ..Said::default()
    });
    writeln!(append, "{}", serde_json::json!({"Item":[0,item]})).unwrap();
    let shown = store.follow("dev", &h.chat).unwrap();
    assert!(matches!(&shown.shown.items[..],[Item::Person(s)] if !s.text.contains("example")));
    assert!(!shown.head.last.contains("example"));
}
