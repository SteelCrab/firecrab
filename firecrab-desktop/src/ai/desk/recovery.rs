use super::*;

#[test]
fn a_failed_first_save_retries_with_every_message() {
    let folder = tempfile::tempdir().unwrap();
    let store = Store::new(folder.path()).unwrap();
    let mut desk = Desk::sample(false);
    desk.start("dev", NewChat::new(Provider::Claude, "first"));
    let head = desk.chats("dev")[0].clone();
    let id = head.chat.clone();
    let mut lock = store.lock("dev", &id, "test").unwrap().unwrap();
    let first = desk.open.get_mut(&id).unwrap().talk.delta(&head);
    let path = folder.path().join(format!("ai/dev/{id}.jsonl"));
    std::fs::create_dir(&path).unwrap();
    assert!(lock.update(first).is_err());
    desk.apply(Msg::Saved(id.clone(), false));
    std::fs::remove_dir(&path).unwrap();
    desk.apply(Msg::Events {
        chat: id.clone(),
        events: vec![Event::Text {
            id: "a".into(),
            add: "second".into(),
        }],
    });
    let second = desk.open.get_mut(&id).unwrap().talk.delta(&head);
    assert!(second.rewrite);
    lock.update(second).unwrap();
    assert!(lock.history().unwrap().shown.items == desk.shown(&id).unwrap().items);
}

#[cfg(fc_screen)]
#[test]
fn a_first_message_waits_for_the_check() {
    let mut d = Desk::sample(false);
    d.screens = screen::Screens::with_pending_check("dev");
    d.start("dev", NewChat::new(Provider::Codex, "check"));
    let id = d.chats("dev")[0].chat.clone();
    let Some(Running::Checking(now)) = d.open[&id].driver else {
        panic!()
    };
    d.frame(now + Duration::from_secs(2));
    assert!(matches!(d.open[&id].driver, Some(Running::Checking(_))));
    d.say(&id, "also check the title");
    d.add(&id, 0);
    assert_eq!(d.shown(&id).unwrap().waiting, ["also check the title"]);
    d.frame(now + Duration::from_secs(3));
    assert!(matches!(d.open[&id].driver, Some(Running::Sample(_))));
    let orders = d.open.get_mut(&id).unwrap().talk.on(
        Event::Ready {
            session: None,
            model: None,
            effort: None,
        },
        SystemTime::UNIX_EPOCH,
    );
    assert!(matches!(orders.as_slice(),[Order::Say{text,..}] if text.ends_with("check")));
    assert_eq!(d.shown(&id).unwrap().waiting, ["also check the title"]);
}

#[test]
fn a_terminal_login_slows_after_ten_minutes_and_stops_quietly() {
    let mut desk = Desk::sample(false);
    let now = Instant::now();
    let at = |s| now + Duration::from_secs(s);
    desk.logins.insert("dev".into(), (at(3), at(3600)));
    for (time, next) in [(3, 6), (597, 600), (600, 615), (613, 615), (615, 630)] {
        desk.poll_logins(at(time));
        assert_eq!(desk.logins["dev"].0, at(next));
    }
    desk.poll_logins(at(3600));
    assert!(desk.logins.is_empty());
    assert!(
        matches!(desk.news().as_slice(), [News::LoginStopped { vm, provider: Provider::Claude }] if vm == "dev")
    );
    assert!(!desk.poll_logins(at(3615)));
    assert!(desk.news().is_empty());
}
