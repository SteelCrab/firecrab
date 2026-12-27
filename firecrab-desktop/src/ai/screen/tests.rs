use super::*;

#[test]
fn taking_one_sample_screen_pauses_only_that_sandbox() {
    let mut screens = Screens::sample();
    screens.prepare("dev");
    screens.prepare("test");
    screens.take("dev");
    screens.point("dev", 73, 98);
    let now = Instant::now();
    for i in 0..40 {
        screens.frame(now + Duration::from_millis(i * 200));
        let View::On { picture, title, .. } = screens.view("test") else {
            panic!()
        };
        assert_eq!(
            picture.bgrx.len(),
            usize::from(picture.w) * usize::from(picture.h) * 4
        );
        assert_eq!(title.ends_with("account"), i >= 37);
    }
    let View::On {
        pointer: Some(p),
        holder,
        title,
        ..
    } = screens.view("dev")
    else {
        panic!()
    };
    assert!(title.ends_with("login"));
    assert_eq!(holder, Holder::Person);
    assert_eq!((p.x, p.y), (73, 98));
    screens.give("dev");
    assert!(matches!(
        screens.view("dev"),
        View::On {
            holder: Holder::Agent,
            ..
        }
    ));
}

use crate::ai::{Desk, NewChat, Provider};
use crate::ai::{EndOf, Event, News, Preset, Reach, Rights, Rule, Talk, What, decide};
use std::time::SystemTime;

#[test]
fn the_screen_and_the_chat_share_a_single_takeover() {
    let mut desk = Desk::sample(false);
    desk.start("dev", NewChat::new(Provider::Claude, "Check"));
    let id = desk.chats("dev")[0].chat.clone();
    let now = Instant::now();
    desk.frame(now);
    desk.screens.look("dev", true);
    desk.screens.take("dev");
    desk.frame(now + Duration::from_secs(1));
    assert_eq!(desk.shown(&id).unwrap().holder, Holder::Person);
    desk.give(&id);
    assert!(matches!(
        desk.screens.view("dev"),
        View::On {
            holder: Holder::Agent,
            ..
        }
    ));
    desk.take(&id);
    assert!(matches!(
        desk.screens.view("dev"),
        View::On {
            holder: Holder::Person,
            ..
        }
    ));
}

#[test]
fn a_disconnected_control_channel_does_not_replace_setup_advice() {
    for v in [
        View::Off,
        View::Failed("screen.failed"),
        View::Missing(Need::Unsupported),
    ] {
        let mut screens = Screens::sample();
        screens.prepare("d");
        let sandbox = screens.sandboxes.get_mut("d").unwrap();
        sandbox.shared.set(v);
        sandbox.send = Some(mpsc::sync_channel(1).0);
        screens.look("d", false);
        assert!(!matches!(screens.view("d"), View::Lost));
    }
}

#[test]
fn taking_over_chat_does_not_start_a_screen() {
    let mut d = Desk::sample(false);
    d.start("d", NewChat::new(Provider::Claude, "Check"));
    let id = d.chats("d")[0].chat.clone();
    d.take(&id);
    assert!(d.screens.sandboxes.is_empty());
    assert_eq!(d.shown(&id).unwrap().holder, Holder::Person);
}

#[test]
fn the_screen_holds_even_without_a_turn_and_stop_does_not_give_it_back() {
    let mut desk = Desk::sample(false);
    desk.screens.take("d");
    let t = Instant::now();
    desk.frame(t);
    assert!(matches!(
        desk.start("d", NewChat::new(Provider::Claude, "Check"))
            .as_slice(),
        [News::Held]
    ));
    desk.screens.give("d");
    desk.frame(t + Duration::from_secs(1));
    desk.start("d", NewChat::new(Provider::Claude, "Check"));
    let id = desk.chats("d")[0].chat.clone();
    desk.take(&id);
    desk.stop(&id);
    for i in 2..12 {
        desk.frame(t + Duration::from_secs(i));
    }
    assert_eq!(desk.shown(&id).unwrap().holder, Holder::Person);
    assert!(matches!(desk.say(&id, "Again").as_slice(), [News::Held]));
    let draft = Draft::Say(id.clone());
    assert_eq!(desk.blocked(&draft, "Again"), Some(Hold::Mine));
    desk.give(&id);
    assert_ne!(desk.shown(&id).unwrap().holder, Holder::Person);
    desk.frame(t + Duration::from_secs(13));
    assert_eq!(desk.blocked(&draft, "Again"), None);
}

use crate::ai::{Draft, Hold};

/// A person holds the sample screen of `d`, and a new task for it was refused.
fn refused(t: Instant) -> (Desk, Draft) {
    let mut desk = Desk::sample(false);
    desk.screens.take("d");
    desk.frame(t);
    let news = desk.start("d", NewChat::new(Provider::Claude, "Check"));
    assert!(matches!(news.as_slice(), [News::Held]));
    (desk, Draft::New("d".into()))
}

/// The helper of `d` stops answering. Keep the receiver: a closed channel loses the screen.
fn deaf(desk: &mut Desk) -> mpsc::Receiver<Control> {
    let (send, helper) = mpsc::sync_channel(8);
    desk.screens.sandboxes.get_mut("d").unwrap().send = Some(send);
    helper
}

#[test]
fn a_refused_task_waits_at_its_field_and_is_handed_over_once_the_screen_is_back() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    assert!(desk.chats("d").is_empty());
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Mine));
    assert_eq!(
        Hold::Mine.words(),
        ("ai.hold.blocked", Some("ai.hold.send"))
    );
    desk.give_back(&draft, "Check");
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Giving));
    assert!(desk.frame(t + Duration::from_secs(1)));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Ready));
    assert!(desk.blocked_in("d").contains(&(draft.clone(), Hold::Ready)));
    desk.start("d", NewChat::new(Provider::Claude, "Check"));
    assert_eq!(desk.chats("d").len(), 1);
    assert_eq!(desk.blocked(&draft, "Check"), None);
    desk.frame(t + Duration::from_secs(2));
    assert_eq!(desk.blocked(&draft, "Check"), None);
    assert_eq!(desk.chats("d").len(), 1);
}

#[test]
fn a_confirmation_nobody_picks_up_is_dropped_instead_of_sent_later() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    desk.give_back(&draft, "Check");
    desk.frame(t + Duration::from_secs(1));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Ready));
    desk.frame(t + Duration::from_millis(2900));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Ready));
    desk.frame(t + Duration::from_secs(3));
    assert_eq!(desk.blocked(&draft, "Check"), None);
    assert!(desk.chats("d").is_empty());
}

#[test]
fn a_screen_that_does_not_confirm_in_five_seconds_keeps_the_text_and_sends_nothing() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    let helper = deaf(&mut desk);
    desk.give_back(&draft, "Check");
    assert!(helper.try_iter().any(|c| c.0 == stream::HOLD));
    desk.frame(t + Duration::from_millis(4900));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Giving));
    desk.frame(t + Duration::from_secs(5));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Failed));
    assert_eq!(
        Hold::Failed.words(),
        ("screen.input_failed", Some("ai.hold.send"))
    );
    {
        let mut s = desk.screens.sandboxes["d"].shared.lock();
        if let View::On { holder, .. } = &mut s.view {
            *holder = Holder::Agent;
        }
        s.mine = false;
        s.reported = Some(false);
    }
    desk.frame(t + Duration::from_secs(6));
    assert_eq!(desk.blocked(&draft, "Check"), None);
    assert!(desk.chats("d").is_empty());
}

#[test]
fn a_screen_held_in_another_place_offers_no_button() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    desk.screens.sandboxes["d"].shared.lock().mine = false;
    let helper = deaf(&mut desk);
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Other));
    assert_eq!(Hold::Other.words(), ("ai.screen.other", None));
    assert!(desk.give_back(&draft, "Check").is_empty());
    assert_eq!(helper.try_iter().count(), 0);
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Other));
}

#[test]
fn giving_the_screen_back_elsewhere_clears_the_line() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    desk.screens.give("d");
    desk.frame(t + Duration::from_secs(1));
    assert_eq!(desk.blocked(&draft, "Check"), None);
    assert!(desk.blocked_in("d").is_empty());
    assert!(desk.chats("d").is_empty());
}

#[test]
fn a_new_text_or_a_sandbox_switched_off_cancels_the_wait() {
    let t = Instant::now();
    let (mut desk, draft) = refused(t);
    let _helper = deaf(&mut desk);
    desk.give_back(&draft, "Check");
    assert_eq!(desk.blocked(&draft, "Check it"), Some(Hold::Giving));
    assert_eq!(desk.blocked(&draft, "Check"), Some(Hold::Giving));
    {
        let mut s = desk.screens.sandboxes["d"].shared.lock();
        if let View::On { holder, .. } = &mut s.view {
            *holder = Holder::Agent;
        }
        s.reported = Some(false);
    }
    desk.frame(t + Duration::from_secs(1));
    assert_eq!(desk.blocked(&draft, "Check"), None);
    assert!(desk.chats("d").is_empty());

    let (mut desk, draft) = refused(t);
    let _helper = deaf(&mut desk);
    desk.give_back(&draft, "Check");
    desk.power("d", false);
    assert_eq!(desk.blocked(&draft, "Check"), None);
}

#[test]
fn a_ready_event_without_an_id_cannot_erase_a_session() {
    let now = SystemTime::UNIX_EPOCH;
    let mut talk = Talk::new(Provider::Codex, Rights::default());
    for session in [Some("saved".into()), None] {
        talk.say("Check");
        talk.on(
            Event::Ready {
                session,
                model: None,
                effort: None,
            },
            now,
        );
        talk.on(Event::End(EndOf::Done), now);
        assert_eq!(talk.shown().session.as_deref(), Some("saved"));
    }
}

#[test]
fn a_program_needs_command_rights_but_reading_needs_only_the_screen() {
    let mut rights = Preset::LookOnly.rights();
    let open = |what: &str| tool("open", &json!({"what":what}), &Value::Null);
    assert_eq!(decide(rights, &open("foot"), &[]), Rule::Block);
    assert_eq!(decide(rights, &open("https://example.org"), &[]), Rule::Ask);
    for name in ["look", "wait", "windows"] {
        let read = tool(name, &json!({}), &Value::Null);
        assert_eq!(decide(rights, &read, &[]), Rule::Allow);
        let mut talk = Talk::new(Provider::Claude, rights);
        talk.say("Check");
        let orders = talk.on(
            Event::Asks {
                id: "step".into(),
                what: read,
                reach: Reach::Screen,
            },
            SystemTime::UNIX_EPOCH,
        );
        assert!(!orders.is_empty());
    }
    rights[Reach::Screen] = Rule::Block;
    assert_eq!(
        decide(rights, &tool("look", &json!({}), &Value::Null), &[]),
        Rule::Block
    );
    let allow = Preset::All.rights();
    for line in [
        "fc-screen stream",
        "cat /run/fc-screen/sock",
        "ls /run/fc-screen-user",
    ] {
        assert_eq!(
            decide(
                allow,
                &What::Command {
                    line: line.into(),
                    folder: "/".into()
                },
                &[]
            ),
            Rule::Ask
        );
    }
    assert_eq!(allow.rule(&[]), Rule::Ask);
}

#[test]
fn a_ready_program_can_be_used_before_any_page_opens() {
    let mut s = Screens::sample();
    s.prepare("d");
    let state = &s.sandboxes["d"].shared;
    state.set(View::Off);
    state.lock().need = Some(Need::Ready);
    assert!(s.ready("d"));
}

#[test]
fn the_windows_build_uses_two_whole_paths() {
    let source = include_str!("../../../build.rs");
    assert!(
        source.contains("std::path::absolute")
            && source.contains("FC_SCREEN_AARCH64")
            && source.contains("FC_SCREEN_X86_64")
    );
}

#[test]
fn the_sample_keeps_the_phone_size_and_the_last_picture_after_a_disconnect() {
    let mut screens = Screens::sample();
    screens.take("dev");
    screens.size("dev", 390, 844);
    screens.point("dev", 1310, 865);
    let View::On {
        picture,
        pointer: Some(pointer),
        title,
        ..
    } = screens.view("dev")
    else {
        panic!()
    };
    assert_eq!((picture.w, picture.h), (390, 844));
    assert_eq!((pointer.x, pointer.y), (389, 843));
    screens.sandboxes["dev"].shared.set(View::Lost);
    assert!(matches!(screens.view("dev"), View::Lost));
    let last = screens.last_picture("dev").unwrap();
    assert!(Arc::ptr_eq(&last.bgrx, &picture.bgrx));
    assert_eq!(screens.last_title("dev").unwrap().0, title);
    assert_eq!(last.changed.len(), 1);
}

#[test]
fn pasting_across_a_chunk_boundary_preserves_one_return_and_the_next_letter() {
    let mut screens = Screens::sample();
    screens.take("dev");
    let (tx, rx) = mpsc::sync_channel(128);
    screens.sandboxes.get_mut("dev").unwrap().send = Some(tx);
    screens.text("dev", &format!("{}\r\n한", "a".repeat(1999)));
    let mut received = String::new();
    for Control(kind, data) in rx.try_iter() {
        assert_eq!(kind, stream::TEXT);
        let text = data["text"].as_str().unwrap();
        assert!(text.chars().count() <= 2000);
        received.push_str(text);
    }
    assert_eq!(received.chars().count(), 2001);
    assert!(received.ends_with("\n한"));
}

#[test]
fn paste_can_stop_before_the_second_chunk_and_focus_loss_releases_every_key() {
    let mut screens = Screens::sample();
    screens.take("dev");
    let (tx, rx) = mpsc::sync_channel(128);
    screens.sandboxes.get_mut("dev").unwrap().send = Some(tx);
    screens.button("dev", "left", true);
    screens.key("dev", 0xffe3, true);
    screens.release("dev");
    assert!(!screens.paste("dev", &"x".repeat(102401)));
    assert!(screens.paste("dev", &"한".repeat(2100)));
    let now = Instant::now();
    screens.frame(now);
    screens.stop_paste("dev");
    screens.frame(now + Duration::from_secs(1));
    let messages: Vec<_> = rx.try_iter().collect();
    assert_eq!(messages.len(), 5);
    assert_eq!(messages[2].1["down"], false);
    assert_eq!(messages[3].1["down"], false);
    assert_eq!(
        messages[4].1["text"].as_str().unwrap().chars().count(),
        2000
    );
}

#[test]
fn the_second_message_resumes_the_session_after_setup_and_after_reopening_the_app() {
    use crate::ai::{ChatId, Head, Store, codex::Codex};
    let now = SystemTime::UNIX_EPOCH;
    let folder = tempfile::tempdir().unwrap();
    let mut rights = Rights::default();
    rights[Reach::Screen] = Rule::Block;
    let mut talk = Talk::new(Provider::Codex, rights);
    let mut head = Head::new(
        "dev",
        ChatId::new().unwrap(),
        &NewChat::new(Provider::Codex, "first"),
        now,
    );
    talk.say("first");
    talk.on(
        Event::Ready {
            session: Some("saved".into()),
            model: None,
            effort: None,
        },
        now,
    );
    talk.on(Event::End(EndOf::Done), now);
    head.update(talk.shown());
    let store = Store::new(folder.path()).unwrap();
    let mut writer = store.lock("dev", &head.chat, "window").unwrap().unwrap();
    writer.save(&head, talk.shown()).unwrap();
    drop(writer);
    drop(store);
    let store = Store::new(folder.path()).unwrap();
    let reader = store.lock("dev", &head.chat, "window").unwrap().unwrap();
    let loaded = reader.history().unwrap();
    rights[Reach::Screen] = Rule::Ask;
    let mut resumed = Talk::restore(Provider::Codex, rights, loaded.shown);
    assert!(!resumed.say("second").is_empty());
    for id in [
        head.session,
        loaded.head.session,
        resumed.shown().session.clone(),
    ] {
        let mut d = Codex::new(rights, "/", id);
        let start = d.line(&json!({"id":1,"result":{}}));
        assert_eq!(start.send[1]["method"], "thread/resume");
        assert_eq!(start.send[1]["params"]["threadId"], "saved");
        assert_eq!(
            start.send[1]["params"]["config"]["mcp_servers"]["screen"]["command"],
            PROGRAM
        );
    }
}

#[test]
fn rechecking_keeps_the_known_screen_while_the_new_answer_is_pending() {
    let mut s = Screens::sample();
    s.prepare("d");
    let shared = &s.sandboxes["d"].shared;
    shared.set(View::Off);
    shared.lock().installed = true;
    shared.lock().need = Some(Need::Tight(Sizes::default()));
    s.check("d");
    let state = s.sandboxes["d"].shared.lock();
    assert!(state.installed && state.need.is_some());
}

#[test]
fn a_full_queue_while_starting_does_not_disconnect_the_screen() {
    let mut s = Screens::sample();
    s.prepare("d");
    let (tx, rx) = mpsc::sync_channel(1);
    let sandbox = s.sandboxes.get_mut("d").unwrap();
    sandbox.send = Some(tx);
    sandbox.shared.set(View::Preparing("screen.start"));
    s.look("d", false);
    s.look("d", false);
    assert!(s.sandboxes["d"].send.is_some());
    assert_eq!(rx.try_iter().count(), 1);
}

#[cfg(fc_screen)]
mod automatic {
    use super::*;

    impl Screens {
        pub(crate) fn with_pending_check(vm: &str) -> Self {
            let mut s = Screens::sample();
            s.prepare(vm);
            s.host = Some(Arc::new(Offline));
            s.sandboxes[vm].shared.set(View::Preparing("screen.check"));
            s
        }
    }

    pub struct Offline;
    impl Host for Offline {
        fn open(&self, _: &str, _: &str) -> io::Result<std::process::Child> {
            Err(bad())
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            Preset::All.rights()
        }
        fn save_rights(&self, _: &str, _: Rights) {}
    }

    #[test]
    fn a_failed_first_probe_is_retried_after_a_pause() {
        let mut s = Screens::sample();
        s.prepare("d");
        s.host = Some(Arc::new(Offline));
        let old = s.sandboxes["d"].shared.clone();
        old.set(View::Failed("screen.failed"));
        old.lock().attempted = Some(Instant::now());
        assert!(s.need("d").is_none());
        assert!(Arc::ptr_eq(&old.0, &s.sandboxes["d"].shared.0));
        old.lock().attempted = Some(Instant::now() - Duration::from_secs(6));
        assert!(s.need("d").is_none());
        assert!(!Arc::ptr_eq(&old.0, &s.sandboxes["d"].shared.0));
    }

    #[test]
    fn power_on_checks_before_the_first_message() {
        let mut d = Desk::sample(false);
        d.screens = Screens::new(Arc::new(Offline));
        d.power("d", true);
        assert!(d.screens.sandboxes.contains_key("d"));
    }

    #[test]
    fn closing_a_screen_cancels_its_setup() {
        let mut s = Screens::sample();
        s.prepare("d");
        let active = s.sandboxes["d"].shared.clone();
        active.set(View::Preparing("screen.check"));
        s.close("d");
        assert!(active.lock().stop);
    }
}

#[test]
fn a_closed_or_expired_setup_cannot_open_another_shell() {
    let shared = Shared::default();
    shared.lock().attempted = Some(Instant::now() - Duration::from_secs(45 * 60));
    assert_eq!(shared.check().unwrap_err().kind(), io::ErrorKind::TimedOut);
    shared.lock().closed = true;
    assert_eq!(
        shared.check().unwrap_err().kind(),
        io::ErrorKind::ConnectionAborted
    );
}

#[test]
fn a_repeated_setup_cannot_replace_the_running_one() {
    let mut s = Screens::sample();
    s.prepare("d");
    let shared = s.sandboxes["d"].shared.clone();
    shared.set(View::Off);
    let job = Arc::new(());
    s.setups.insert("d".into(), Arc::downgrade(&job));
    s.prepare("d");
    assert!(matches!(s.view("d"), View::Off));
    drop(job);
    s.prepare("d");
    assert!(matches!(s.view("d"), View::On { .. }));
}

#[cfg(fc_screen)]
#[test]
fn power_snapshots_do_not_repeat_the_probe_but_a_visible_screen_does() {
    let mut d = Desk::sample(false);
    d.screens = Screens::with_pending_check("dev");
    let old = d.screens.sandboxes["dev"].shared.clone();
    old.set(View::Failed("screen.failed"));
    old.lock().diagnostic = Some("retry".into());
    old.lock().attempted = Some(Instant::now() - Duration::from_secs(6));
    d.power("dev", true);
    assert!(Arc::ptr_eq(&old.0, &d.screens.sandboxes["dev"].shared.0));
    assert!(matches!(
        d.screens.view("dev"),
        View::Failed("screen.failed")
    ));
    assert!(!Arc::ptr_eq(&old.0, &d.screens.sandboxes["dev"].shared.0));
    assert_eq!(d.screens.diagnostic("dev").as_deref(), Some("retry"));
}

#[cfg(fc_screen)]
#[test]
fn a_visible_busy_screen_rechecks_the_package_manager_after_five_seconds() {
    // The check waits, so that its result cannot come before the assertions.
    struct Waits(Mutex<()>);
    impl Host for Waits {
        fn open(&self, _: &str, _: &str) -> io::Result<std::process::Child> {
            drop(self.0.lock());
            Err(bad())
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            Preset::All.rights()
        }
        fn save_rights(&self, _: &str, _: Rights) {}
    }
    let host = Arc::new(Waits(Mutex::new(())));
    let mut s = Screens::with_pending_check("d");
    let _wait = host.0.lock().unwrap();
    s.host = Some(host.clone());
    let old = s.sandboxes["d"].shared.clone();
    old.set(View::Missing(Need::Busy));
    old.lock().need = Some(Need::Busy);
    old.lock().attempted = Some(Instant::now() - Duration::from_secs(6));
    assert!(matches!(s.view("d"), View::Missing(Need::Busy)));
    assert!(!Arc::ptr_eq(&old.0, &s.sandboxes["d"].shared.0));
}

#[test]
fn an_agent_and_a_running_check_give_distinct_reasons_for_refusing_removal() {
    let mut s = Screens::sample();
    s.prepare("d");
    s.give("d");
    assert!(!s.remove("d"));
    assert_eq!(s.problem("d"), Some("screen.agent_busy"));
    s.sandboxes["d"].shared.set(View::Preparing("screen.check"));
    assert!(!s.remove("d"));
    assert_eq!(s.problem("d"), Some("screen.check_busy"));
    assert!(!s.prepare("d"));
    assert!(!s.check("d"));
}

#[test]
fn failed_checks_back_off_to_a_minute_and_busy_keeps_its_short_interval() {
    let s = Shared::default();
    for seconds in [5, 10, 20, 60, 60] {
        s.set(View::Failed("screen.failed"));
        let state = s.lock();
        let at = state.attempted.unwrap();
        assert!(!state.retry(at + Duration::from_secs(seconds - 1)));
        assert!(state.retry(at + Duration::from_secs(seconds)));
    }
    s.set(View::Missing(Need::Busy));
    let state = s.lock();
    assert!(state.retry(state.attempted.unwrap() + Duration::from_secs(5)));
}

#[test]
fn the_question_names_the_new_source_and_removal_reports_what_stayed() {
    let mut s = Screens::sample();
    s.prepare("d");
    s.sandboxes["d"].shared.lock().mozilla = true;
    let v = View::Missing(Need::Packages(Sizes::default()));
    for w in [Words::EN, Words::KO] {
        assert!(
            s.message("d", &v, w)
                .unwrap()
                .ends_with(w.t("screen.mozilla"))
        );
    }
    assert!(s.kept("d", Words::EN).is_none());
    s.sandboxes["d"].shared.lock().kept = 1;
    assert_eq!(
        s.kept("d", Words::EN).unwrap(),
        "Kept 1 package that other programs use."
    );
    s.sandboxes["d"].shared.lock().kept = 2;
    assert_eq!(
        s.kept("d", Words::KO).unwrap(),
        "다른 프로그램이 쓰는 패키지 2개는 남겼습니다."
    );
}

#[test]
fn the_removal_row_tracks_progress_and_keeps_the_failure() {
    let mut screens = Screens::sample();
    screens.prepare("dev");
    let shared = screens.sandboxes["dev"].shared.clone();
    shared.set(View::Preparing("screen.check"));
    shared.lock().found = true;
    assert!(!screens.installed("dev"));
    shared.set(View::Missing(Need::Program));
    assert!(screens.installed("dev"));
    assert!(screens.removal("dev", Words::EN).is_none());
    shared.lock().installed = true;
    shared.lock().removal = true;
    shared.set(View::Preparing("screen.check"));
    assert!(matches!(
        screens.removal("dev", Words::EN),
        Some(Removal::Running)
    ));
    assert!(matches!(
        screens.view("dev"),
        View::Preparing("screen.removing")
    ));
    assert!(screens.installed("dev"));
    assert!(!screens.remove("dev"));
    shared.set(View::Failed("screen.failed"));
    assert!(
        matches!(screens.removal("dev", Words::KO), Some(Removal::Failed(message)) if message == Words::KO.t("screen.failed"))
    );
    assert!(screens.installed("dev"));
}

impl Screens {
    pub(crate) fn removing_screen(&self, view: View) {
        let shared = &self.sandboxes["1"].shared;
        shared.lock().removal = true;
        shared.set(view);
    }

    pub(crate) fn sample_windows(&mut self, vm: &str, windows: Windows) {
        self.sandboxes[vm].shared.lock().windows = windows;
    }

    pub(crate) fn low_memory_screen(installed: bool) -> Self {
        let mut screens = Self::sample();
        screens.prepare("1");
        let need = Need::Tight(Sizes::default());
        {
            let mut state = screens.sandboxes["1"].shared.lock();
            state.installed = installed;
            state.need = Some(need);
            state.view = View::Missing(need);
        }
        screens
    }
}

#[cfg(all(unix, fc_screen))]
mod scope {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[derive(Default)]
    struct Installed(AtomicUsize);
    impl Host for Installed {
        fn open(&self, vm: &str, line: &str) -> io::Result<std::process::Child> {
            use std::process::{Command, Stdio};
            assert_eq!(vm, "1");
            let answer = if line.starts_with("uname") {
                self.0.fetch_add(1, Ordering::SeqCst);
                format!("x86_64 {} fc-screen", "0".repeat(64))
            } else {
                "ready 1".into()
            };
            Command::new("printf")
                .args(["%s", &answer])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
        }
        fn on(&self, vm: &str) -> bool {
            vm == "1"
        }
        fn rights(&self, _: &str) -> Rights {
            crate::ai::Preset::Ask.rights()
        }
        fn save_rights(&self, _: &str, _: Rights) {}
    }

    #[test]
    fn an_older_screen_can_be_removed_without_first_installing_the_new_one() {
        let screens = Screens::low_memory_screen(false);
        let shared = &screens.sandboxes["1"].shared;
        setup::run(
            &Installed::default(),
            "1",
            shared,
            Words::EN,
            setup::Task::Check,
            None,
        )
        .unwrap();
        assert!(screens.installed("1"));
        assert!(!screens.ready("1"));
    }

    #[test]
    fn opening_the_control_scope_checks_once_without_watching_or_taking_the_screen() {
        use crate::{
            mock::Mock,
            session::{Jobs, Session},
        };
        let host = Arc::new(Installed::default());
        let mut s = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
        let _ = s.refresh();
        let mut desk = Desk::sample(false);
        desk.screens = Screens::new(host.clone());
        s.ai = Some(desk);
        assert!(!s.screen_in_scope("2"));
        assert!(s.ai.as_ref().unwrap().screens.sandboxes.is_empty());
        for _ in 0..10 {
            s.screen_in_scope("1");
        }
        let limit = Instant::now() + Duration::from_secs(10);
        while !s.ai.as_ref().unwrap().screens.installed("1") {
            assert!(Instant::now() < limit);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(s.screen_in_scope("1"));
        assert_eq!(host.0.load(Ordering::SeqCst), 1);
        let screens = &s.ai.as_ref().unwrap().screens;
        assert!(!screens.sandboxes["1"].watching);
        assert!(!screens.person("1"));
        assert!(screens.review("1", "dev").is_none());
    }
}

#[cfg(fc_screen)]
#[test]
fn a_waiting_removal_retries_removal_without_opening_work() {
    let mut screens = Screens::with_pending_check("dev");
    let before = screens.sandboxes["dev"].shared.clone();
    before.lock().removal = true;
    before.set(View::Missing(Need::Busy));
    let start = before.lock().attempted.unwrap();
    screens.frame(start + Duration::from_secs(4));
    assert!(Arc::ptr_eq(&before.0, &screens.sandboxes["dev"].shared.0));
    screens.frame(start + Duration::from_secs(5));
    let after = &screens.sandboxes["dev"].shared;
    assert!(!Arc::ptr_eq(&before.0, &after.0));
    assert!(after.lock().removal);
}

#[test]
fn a_refused_removal_does_not_turn_into_a_package_check() {
    for reason in ["screen.agent_busy", "screen.busy"] {
        let shared = Shared::default();
        shared.lock().removal = true;
        shared.set(View::Failed(reason));
        assert!(
            !shared
                .lock()
                .retry(Instant::now() + Duration::from_secs(61))
        );
    }
}

#[test]
fn removing_our_own_screen_first_requests_a_give_back() {
    let mut s = Screens::sample();
    s.prepare("dev");
    s.take("dev");
    s.look("dev", false);
    let (tx, rx) = mpsc::sync_channel(16);
    s.sandboxes.get_mut("dev").unwrap().send = Some(tx);
    assert!(s.remove("dev"));
    assert!(
        rx.try_iter()
            .any(|msg| msg.0 == stream::HOLD && msg.1["person"] == false)
    );
    assert!(matches!(
        s.removal("dev", Words::EN),
        Some(Removal::Running)
    ));
    let shared = s.sandboxes["dev"].shared.clone();
    let mut state = shared.lock();
    if let View::On { holder, .. } = &mut state.view {
        *holder = Holder::Nobody;
    }
    state.asked = None;
    drop(state);
    s.frame(Instant::now());
    assert!(shared.lock().closed);
}

#[test]
fn another_persons_hold_is_never_released_by_removal() {
    let mut s = Screens::sample();
    s.prepare("dev");
    s.take("dev");
    s.sandboxes["dev"].shared.lock().wanted = false;
    assert!(!s.remove("dev"));
    assert_eq!(s.problem("dev"), Some("screen.busy"));
}
