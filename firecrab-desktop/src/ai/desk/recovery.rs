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
    desk.logins
        .insert(("dev".into(), Provider::Claude), (at(3), at(3600)));
    for (time, next) in [(3, 6), (597, 600), (600, 615), (613, 615), (615, 630)] {
        desk.poll_logins(at(time));
        assert_eq!(desk.logins[&("dev".into(), Provider::Claude)].0, at(next));
    }
    desk.poll_logins(at(3600));
    assert!(desk.logins.is_empty());
    assert!(
        matches!(desk.news().as_slice(), [News::LoginStopped { vm, provider: Provider::Claude }] if vm == "dev")
    );
    assert!(!desk.poll_logins(at(3615)));
    assert!(desk.news().is_empty());
}

#[test]
fn starting_the_same_sign_in_twice_keeps_the_first_prompt_and_deadline() {
    for p in [Provider::Grok, Provider::Claude, Provider::Codex] {
        let mut d = Desk::sample(false);
        let now = Instant::now();
        d.frame(now);
        d.login("dev", p);
        assert!(d.busy_signing_in("dev", p));
        d.frame(now + Duration::from_secs(1));
        assert!(d.news().iter().any(|n| matches!(n, News::Login { .. })));
        d.sign_in("dev", p, setup::Credentials::default());
        d.login("dev", p);
        d.frame(now + Duration::from_secs(2));
        assert!(d.news().is_empty());
        d.frame(now + Duration::from_secs(4));
        assert!(!d.busy_signing_in("dev", p));
    }
}

#[test]
fn an_old_program_is_updated_without_starting_a_second_login() {
    for (state, login) in [(Availability::Old, false), (Availability::Missing, true)] {
        let mut d = Desk::sample(false);
        let p = Provider::Grok;
        d.apply(Msg::Agents {
            vm: "dev".into(),
            agents: vec![Agent {
                provider: p,
                state,
                known: SystemTime::UNIX_EPOCH,
                email: None,
                path: None,
            }],
        });
        d.add_provider("dev", p);
        assert!(d.preparing("dev", p));
        assert_eq!(d.after_install.contains(&("dev".into(), p)), login);
    }
}

fn model(id: &str, standard: bool, efforts: &[&str]) -> Model {
    Model {
        id: id.into(),
        name: id.into(),
        standard,
        efforts: efforts.iter().map(|s| s.to_string()).collect(),
    }
}

#[test]
fn a_refresh_keeps_the_good_list_through_a_failure_and_replaces_it_on_success() {
    let mut d = Desk::sample(false);
    let p = Provider::Codex;
    let old = vec![model("first", true, &[])];
    d.apply(Msg::Models {
        vm: "1".into(),
        provider: p,
        models: old.clone(),
    });
    d.refresh_models("1", p);
    assert_eq!(d.models("1", p), View::Ready(old.clone()));
    d.apply(Msg::Fault {
        vm: "1".into(),
        provider: Some(p),
        message: String::new(),
    });
    assert_eq!(d.models("1", p), View::Ready(old));
    let new = vec![model("next", true, &[])];
    d.apply(Msg::Models {
        vm: "1".into(),
        provider: p,
        models: new.clone(),
    });
    assert_eq!(d.models("1", p), View::Ready(new));
}

#[test]
fn chat_models_can_add_choices_but_cannot_change_the_default_or_move_levels() {
    let mut d = Desk::sample(false);
    let p = Provider::Codex;
    let old = vec![model("first", true, &["low"]), model("second", false, &[])];
    d.apply(Msg::Models {
        vm: "1".into(),
        provider: p,
        models: old.clone(),
    });
    d.start("1", NewChat::new(p, "hello"));
    let id = d.chats("1")[0].chat.clone();
    d.event(
        &id,
        Event::Models(vec![
            model("first", false, &["wrong"]),
            model("second", true, &["high"]),
        ]),
    );
    d.event(&id, Event::Models(vec![model("extra", true, &[])]));
    assert_eq!(
        d.models("1", p),
        View::Ready(vec![
            old[0].clone(),
            model("second", false, &["high"]),
            model("extra", false, &[])
        ])
    );
}

#[test]
fn a_first_failure_is_a_retryable_group_but_a_late_failure_after_power_off_is_ignored() {
    let mut d = Desk::sample(false);
    let p = Provider::Codex;
    let fail = || Msg::Fault {
        vm: "1".into(),
        provider: Some(p),
        message: String::new(),
    };
    d.power("1", false);
    d.apply(fail());
    assert!(!d.models.contains_key(&("1".into(), p)));
    d.power("1", true);
    d.models.insert(("1".into(), p), View::Loading);
    d.apply(fail());
    assert!(matches!(d.models("1", p), View::Failed(_)));
    assert!(
        d.groups("1")
            .iter()
            .any(|(a, m)| a.provider == p && m.is_empty())
    );
}

struct UnreachableHost;
impl Host for UnreachableHost {
    fn open(&self, _: &str, _: &str) -> std::io::Result<std::process::Child> {
        Err(std::io::ErrorKind::NotConnected.into())
    }
    fn on(&self, _: &str) -> bool {
        true
    }
    fn rights(&self, _: &str) -> Rights {
        Rights::default()
    }
    fn save_rights(&self, _: &str, _: Rights) {}
}

#[test]
fn ten_minutes_in_chat_never_clear_or_refresh_a_list_and_only_acp_accounts_refresh() {
    let folder = tempfile::tempdir().unwrap();
    let mut d = Desk::connect(Arc::new(UnreachableHost), folder.path().into(), "test");
    let providers = [Provider::Codex, Provider::Claude, Provider::Grok];
    let agents = providers.map(|p| Agent {
        provider: p,
        state: Availability::Ready("1".into()),
        path: None,
        email: None,
        known: SystemTime::UNIX_EPOCH,
    });
    d.apply(Msg::Agents {
        vm: "dev".into(),
        agents: agents.to_vec(),
    });
    let before = Instant::now() - Duration::from_secs(601);
    for p in providers {
        d.fetched.insert(("dev".into(), p), before);
        d.models.insert(
            ("dev".into(), p),
            View::Ready(vec![model("kept", true, &[])]),
        );
        assert!(matches!(d.models("dev", p), View::Ready(_)));
    }
    assert_eq!(d.groups("dev").len(), 3);
    assert!(d.fetched.values().all(|v| *v == before));
    d.accounts("dev");
    for p in providers {
        assert_eq!(d.fetched[&("dev".into(), p)] != before, p == Provider::Grok);
        assert!(matches!(d.models("dev", p), View::Ready(_)));
    }
}

#[test]
fn replacing_or_cancelling_a_model_read_discards_its_queued_and_late_results() {
    let mut d = Desk::sample(false);
    let p = Provider::Grok;
    let key = ("dev".to_owned(), p);
    let mut begin = || {
        let (send, replies) = mpsc::channel();
        let job = setup::spawn(
            Arc::new(UnreachableHost),
            "dev".into(),
            setup::Task::Models(p),
            send.clone(),
        );
        d.reading.insert(
            key.clone(),
            ModelRead {
                job,
                replies,
                preview: false,
            },
        );
        send
    };
    let late = || Msg::Models {
        vm: "dev".into(),
        provider: p,
        models: vec![model("stale", true, &[])],
    };
    let first = begin();
    first.send(late()).unwrap();
    let second = begin();
    assert!(first.send(late()).is_err());
    second.send(late()).unwrap();
    d.cancel_setup("dev", p);
    assert!(second.send(late()).is_err());
    assert!(!d.model_replies());
    assert!(!d.models.contains_key(&key));
}

#[test]
fn an_expired_terminal_login_clears_only_its_numbered_account() {
    let mut desk = Desk::sample(false);
    let now = Instant::now();
    let p = Provider::Claude.numbered(2).unwrap();
    desk.logins.insert(("dev".into(), p), (now, now));
    desk.logins.insert(
        ("dev".into(), Provider::Claude),
        (
            now + Duration::from_secs(3),
            now + Duration::from_secs(3600),
        ),
    );
    assert!(desk.poll_logins(now));
    assert!(
        matches!(desk.news().as_slice(), [News::LoginStopped {vm, provider}] if vm == "dev" && *provider == p)
    );
    assert!(desk.busy_signing_in("dev", Provider::Claude));
    assert!(!desk.busy_signing_in("dev", p));
}

#[test]
fn a_provider_default_is_sent_without_pinning_the_chat() {
    let mut desk = Desk::sample(false);
    let p = Provider::Grok.numbered(2).unwrap();
    desk.apply(Msg::Models {
        vm: "dev".into(),
        provider: p,
        models: vec![model("first", true, &[])],
    });
    desk.start("dev", NewChat::new(p, "read this"));
    let id = desk.chats("dev")[0].chat.clone();
    assert_eq!(desk.chats("dev")[0].model, None);
    assert_eq!(
        desk.shown(&id).unwrap().running_model.as_deref(),
        Some("first")
    );
    desk.event(
        &id,
        Event::Ready {
            session: None,
            model: None,
            effort: None,
        },
    );
    assert_eq!(
        desk.shown(&id).unwrap().running_model.as_deref(),
        Some("first")
    );
    desk.event(&id, Event::End(EndOf::Stopped));
    desk.apply(Msg::Models {
        vm: "dev".into(),
        provider: p,
        models: vec![model("next", true, &[])],
    });
    desk.say(&id, "read that");
    assert_eq!(desk.chats("dev")[0].model, None);
    assert_eq!(
        desk.shown(&id).unwrap().running_model.as_deref(),
        Some("next")
    );
}

#[test]
fn a_second_claude_account_keeps_its_choice_after_ready() {
    let mut desk = Desk::sample(false);
    let p = Provider::Claude.numbered(2).unwrap();
    desk.start("dev", NewChat::new(p, "test"));
    let id = desk.chats("dev")[0].chat.clone();
    desk.event(
        &id,
        Event::Ready {
            session: None,
            model: Some("resolved".into()),
            effort: None,
        },
    );
    assert_eq!(desk.chats("dev")[0].model, None);
    assert_eq!(
        desk.shown(&id).unwrap().running_model.as_deref(),
        Some("resolved")
    );
}
