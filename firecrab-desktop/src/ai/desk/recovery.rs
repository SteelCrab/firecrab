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
fn a_first_message_waits_for_the_check_but_a_takeover_has_no_deadline() {
    for take in [false, true] {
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
        if take {
            d.take(&id);
        }
        d.frame(now + Duration::from_secs(3));
        assert!(matches!(d.open[&id].driver, Some(Running::Sample(_))));
        let mut orders = d.open.get_mut(&id).unwrap().talk.on(
            Event::Ready {
                session: None,
                model: None,
                effort: None,
            },
            SystemTime::UNIX_EPOCH,
        );
        if take {
            assert_eq!(d.shown(&id).unwrap().holder, Holder::Person);
            assert!(orders.is_empty());
            orders = d.open.get_mut(&id).unwrap().talk.give();
        }
        assert!(matches!(orders.as_slice(),[Order::Say{text,..}] if text.ends_with("check")));
        assert_eq!(d.shown(&id).unwrap().waiting, ["also check the title"]);
    }
}
