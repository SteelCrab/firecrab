use super::*;
use crate::host::Trouble;
use crate::mock::Mock;
use crate::session::{Jobs, Msg, Session};

#[test]
fn a_failed_list_and_a_late_address_keep_work_forwards_and_unread_news() {
    let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let mut snapshot = session.snapshot().unwrap().clone();
    let pages = &mut session.inside;
    pages.address("1", "db", 5432, false);
    let forward = Arc::downgrade(&pages.actions.forwards[&("1".into(), 5432, false)]);
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    pages.act("1", draft.finish().unwrap());
    let (tx, _rx) = mpsc::channel();
    pages.send = Some(Arc::new(move |msg| {
        let _ = tx.send(msg);
    }));
    pages.act("1", Pod::Pull("nginx".into()));
    session.read(Err(Trouble::ServiceOff));
    assert!(session.inside.busy("1", "nginx").is_some());
    snapshot
        .vms
        .iter_mut()
        .find(|vm| vm.id == "1")
        .unwrap()
        .ipv4 = Some("192.0.2.15".into());
    session.read(Ok(snapshot));
    assert!(session.inside.busy("1", "nginx").is_some());
    assert!(forward.upgrade().is_some());
    assert_eq!(
        session
            .inside
            .news()
            .iter()
            .filter(|n| matches!(n, News::Secret { .. }))
            .count(),
        1
    );
}

#[test]
fn a_completed_create_delivers_its_secret_once_even_after_stop() {
    let mut pages = super::super::tests::sample();
    let (tx, rx) = mpsc::channel();
    pages.send = Some(Arc::new(move |msg| {
        let _ = tx.send(msg);
    }));
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    let key = pages.act("1", draft.finish().unwrap()).unwrap();
    loop {
        let Msg::Inside(reply) = rx.recv_timeout(Duration::from_secs(5)).unwrap() else {
            panic!()
        };
        if matches!(reply.0, Message::Action(_)) {
            pages.stop(&key);
            pages.apply(*reply);
            break;
        }
        pages.apply(*reply);
    }
    assert!(matches!(
        pages.news().as_slice(),
        [
            News::Secret { .. },
            News::Done {
                notice: Some(_),
                ..
            }
        ]
    ));
    assert!(pages.news().is_empty());
}

fn paused() -> Pages {
    let mut pages = super::super::tests::sample();
    pages.send = Some(Arc::new(|_| {}));
    pages
}

#[test]
fn reading_the_plan_is_not_a_package_write() {
    let mut pages = paused();
    pages.plan("1", App::Update(None)).unwrap();
    assert!(!pages.writing_packages("1"));
}

#[test]
fn a_package_write_warns_the_tray_before_the_sandbox_turns_off() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let key = session.inside.plan("1", App::Update(None)).unwrap();
    session.inside.send = Some(Arc::new(|_| {}));
    assert!(session.inside.go(&key));
    let _ = session.apply(Msg::Menu(crate::session::MenuChoice::Stop("1".into())));
    assert!(host.asked().is_empty());
    assert_eq!(session.take_stop_question().as_deref(), Some("1"));
    let (title, explanation) = session.stop_question("1").unwrap();
    assert!(title.contains("Packages are being changed"));
    assert_eq!(explanation, "Turning it off now can break its system.");
    assert!(session.stop_question("2").is_none());
}

#[test]
fn a_package_write_keeps_the_warning_about_unsaved_files() {
    let host = Arc::new(Mock::sample());
    host.state
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .abilities
        .orderly_stop = false;
    let mut session = Session::new(host, Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let key = session.inside.plan("1", App::Update(None)).unwrap();
    session.inside.send = Some(Arc::new(|_| {}));
    assert!(session.inside.go(&key));
    let (_, text) = session.stop_question("1").unwrap();
    assert!(text.starts_with(Words::EN.t("sandbox.breakage")));
    assert!(text.ends_with(Words::EN.of(crate::words::label::STOP_WARNING)));
}

#[test]
fn restarting_the_service_offers_cancel_before_changing_any_sandbox() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let _ = session.load_catalog();
    let key = session.inside.plan("1", Pod::Prepare).unwrap();
    session.inside.send = Some(Arc::new(|_| {}));
    assert!(session.inside.go(&key));
    let form = crate::commands::Form::new(
        session
            .commands
            .catalog()
            .unwrap()
            .command("service restart")
            .unwrap(),
    );
    let _ = session.run(form.line());
    let (first, title, text) = session.stop_prompt().unwrap();
    assert!(title.contains(&session.vm("1").unwrap().name));
    assert!(text.contains("service restart"));
    let _ = session.answer_stop(first, false);
    assert!(host.lines().is_empty());
    let _ = session.run(form.line());
    let (second, ..) = session.stop_prompt().unwrap();
    let _ = session.answer_stop(first, true);
    assert!(host.lines().is_empty());
    let _ = session.answer_stop(second, true);
    assert_eq!(host.lines().len(), 1);
}

#[test]
fn a_new_package_writer_needs_a_new_service_confirmation() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let _ = session.load_catalog();
    let key = session.inside.plan("1", App::Update(None)).unwrap();
    let later = session.inside.plan("3", App::Update(None)).unwrap();
    session.inside.send = Some(Arc::new(|_| {}));
    assert!(session.inside.go(&key));
    let form = crate::commands::Form::new(
        session
            .commands
            .catalog()
            .unwrap()
            .command("service restart")
            .unwrap(),
    );
    let _ = session.run(form.line());
    let (first, title, ..) = session.stop_prompt().unwrap();
    assert!(!title.contains("web-test"));
    assert!(session.inside.go(&later));
    let _ = session.answer_stop(first, true);
    assert!(host.lines().is_empty());
    let (second, title, ..) = session.stop_prompt().unwrap();
    assert_ne!(first, second);
    assert!(title.contains("dev") && title.contains("web-test"));
    let _ = session.answer_stop(first, true);
    assert!(host.lines().is_empty());
    let _ = session.answer_stop(second, true);
    assert_eq!(host.lines().len(), 1);
}

#[test]
fn an_interactive_stop_only_returns_to_the_terminal_after_approval() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let _ = session.load_catalog();
    session.commands.use_calling_terminal();
    let key = session.inside.plan("1", App::Update(None)).unwrap();
    session.inside.send = Some(Arc::new(|_| {}));
    assert!(session.inside.go(&key));
    let command = session
        .commands
        .catalog()
        .unwrap()
        .command("vm stop")
        .unwrap();
    let mut form = crate::commands::Form::new(command);
    form.set("<VM>", "1");
    let mut line = form.line();
    line.terminal = true;
    let _ = session.run(line.clone());
    let (number, ..) = session.stop_prompt().unwrap();
    assert!(session.commands.take_foreground().is_none());
    let _ = session.answer_stop(number, true);
    assert_eq!(session.commands.take_foreground(), Some(line));
    assert!(session.commands.take_foreground().is_none());
    assert!(host.asked().is_empty());
}

#[test]
fn a_foreign_package_write_only_allows_the_same_boot_to_be_stopped() {
    let host = Arc::new(Mock::sample());
    let mut session = Session::new(host.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    let vm = session.vm("1").unwrap().clone();
    session.foreign_write(&vm.id, None);
    let (number, title, _) = session.stop_prompt().unwrap();
    assert!(title.contains(&vm.name));
    assert!(host.asked().is_empty());
    let mut next = session.snapshot().unwrap().clone();
    next.vms.retain(|v| v.id != vm.id);
    let _ = session.apply(Msg::Snapshot(Ok(next)));
    let _ = session.answer_stop(number, true);
    assert!(host.asked().is_empty());
}

#[test]
fn an_install_leaves_all_four_readers_free_and_search_waits() {
    use super::super::{Look, What};
    use crate::nav::Shelf;
    let mut pages = paused();
    let key = pages.act("1", App::Install("test".into())).unwrap();
    pages.frame(
        pages.now,
        &[Look {
            vm: "1",
            what: What::Apps(Shelf::Installed),
        }],
    );
    let find = pages.find("1", "one").unwrap();
    assert!(pages.active.is_empty());
    assert!(pages.waiting.iter().any(|(vm, _)| vm == "1"));
    assert!(pages.waiting(&find));
    pages.finished(ResultOfAct {
        key,
        output: Ok(Output::Done(Default::default(), None)),
    });
    assert!(!pages.waiting(&find));
    assert_eq!(pages.active.len(), 1);
}

#[test]
fn a_container_an_app_and_their_tools_have_independent_busy_keys() {
    let mut pages = paused();
    pages.act("1", Pod::Start("web".into())).unwrap();
    pages.act("1", App::Launch("web".into())).unwrap();
    pages.read_processes("1", "web").unwrap();
    pages.address("1", "web", 80, false).unwrap();
    pages.address("1", "web", 81, false).unwrap();
    pages.terminal("1", "web").unwrap();
    for name in [
        "web",
        "app:web",
        "processes:web",
        "address:web:80",
        "address:web:81",
        "terminal:web",
    ] {
        assert!(pages.busy("1", name).is_some());
    }
}

#[test]
fn reading_processes_preserves_the_row_error_and_has_its_own_failure() {
    let mut pages = paused();
    let key = pages.act("1", Pod::Start("web".into())).unwrap();
    pages.finished(ResultOfAct {
        key: key.clone(),
        output: Err(Lack::Invalid.into()),
    });
    let read = pages.read_processes("1", "web").unwrap();
    pages.finished(ResultOfAct {
        key: read,
        output: Err(Lack::Busy.into()),
    });
    assert_eq!(pages.error("1", "web").unwrap().0, &key);
    assert!(pages.error("1", "processes:web").is_none());
    assert!(matches!(
        pages.processes("1", "web"),
        super::super::View::Lack(Lack::Busy)
    ));
    pages.act("1", Pod::Start("web".into())).unwrap();
    assert!(pages.error("1", "web").is_none());
}

#[test]
fn the_last_search_replaces_waiting_words_and_ignores_a_late_result() {
    let mut pages = paused();
    let old = pages.find("1", "first").unwrap();
    pages.find("1", "middle").unwrap();
    let last = pages.find("1", "last").unwrap();
    assert!(pages.actions.work[0].stop.asked());
    assert_eq!(pages.actions.work.len(), 2);
    let Phase::Queued(r) = &pages.actions.work[1].phase else {
        panic!()
    };
    assert!(matches!(&r.act, Act::Find(q) if q=="last"));
    pages.finished(ResultOfAct {
        key: old,
        output: Ok(Output::Found(vec![])),
    });
    pages.finished(ResultOfAct {
        key: last.clone(),
        output: Ok(Output::Found(vec![])),
    });
    assert!(matches!(pages.news().as_slice(),[News::Found{key,..}] if *key==last));
}

#[test]
fn a_change_of_link_ends_the_forward_and_keeps_the_unread_notice() {
    let mut pages = super::super::tests::sample();
    pages.address("1", "db", 5432, false);
    let forward = Arc::downgrade(&pages.actions.forwards[&("1".into(), 5432, false)]);
    let mut draft = pages.draft("1");
    draft.typed("postgres");
    pages.act("1", draft.finish().unwrap());
    let mut vm = pages.rows[0].vm.clone();
    vm.state = crate::host::VmState::Stopped;
    pages.sync(&[vm]);
    assert!(forward.upgrade().is_none());
    assert_eq!(
        pages
            .news()
            .iter()
            .filter(|n| matches!(n, News::Secret { .. }))
            .count(),
        1
    );
}

#[test]
fn retries_clear_both_kinds_of_container_errors_but_leave_programs_alone() {
    let mut pages = paused();
    let key = pages.act("1", Pod::Start("web".into())).unwrap();
    pages.finished(ResultOfAct {
        key,
        output: Err(Lack::Invalid.into()),
    });
    assert!(pages.error("1", "web").is_some());
    pages.act("1", Pod::Pull("web".into())).unwrap();
    assert!(pages.error("1", "web").is_none());
}

impl Pages {
    /// The launch of `id` ending in `problem`, for the tests of the faces.
    pub(crate) fn fail_launch(&mut self, vm: &str, id: &str, problem: Problem) -> Key {
        let act = Act::Apps(App::Launch(id.into()));
        let key = Key {
            vm: vm.into(),
            name: act.key_name(),
            queue: act.queue(),
            serial: self.number(),
        };
        self.failed(key.clone(), Failure::apps(problem, self.words));
        key
    }
}

fn printed(count: usize) -> Vec<String> {
    (1..=count)
        .map(|n| format!("(gnome-calculator:{n}): Gtk-WARNING **: theme parsing error"))
        .collect()
}

#[test]
fn a_long_failure_is_one_sentence_with_the_lines_behind_it() {
    let mut pages = paused();
    let key = pages.act("1", App::Launch("calc".into())).unwrap();
    pages.finished(ResultOfAct {
        key: key.clone(),
        output: Err(Failure::apps(Problem::Program(printed(20)), Words::EN)),
    });
    let (_, fault) = pages.error("1", "app:calc").unwrap();
    assert_eq!(fault.text, "The task did not finish.");
    assert_eq!(fault.details, printed(20));
    let news = pages.news();
    let [News::Failed { text, details, .. }] = news.as_slice() else {
        panic!()
    };
    assert_eq!(text, "The task did not finish.");
    assert_eq!(details.len(), 20);
}

#[test]
fn one_short_line_is_the_sentence_and_a_long_line_goes_behind_one() {
    let said = |lines: Vec<String>, words| {
        let failure = Failure::apps(Problem::Program(lines), words);
        (failure.message(words), failure.details().to_vec())
    };
    let short = vec!["gedit: cannot open display".to_owned()];
    assert_eq!(said(short.clone(), Words::EN), (short[0].clone(), vec![]));
    let long = vec!["x".repeat(201)];
    assert_eq!(
        said(long.clone(), Words::KO),
        ("작업을 마치지 못했습니다.".to_owned(), long)
    );
    let lack: Failure = Lack::NoAnswer("first\n\nsecond\n".into()).into();
    assert_eq!(lack.message(Words::EN), "The task did not finish.");
    assert_eq!(lack.details(), ["first", "second"]);
    let lack: Failure = Lack::NoAnswer("only this\n".into()).into();
    assert_eq!(lack.message(Words::EN), "only this");
    assert!(lack.details().is_empty());
}

#[test]
fn an_app_that_closed_or_refused_root_says_why_and_keeps_what_it_printed() {
    for (problem, sentence) in [
        (
            Problem::Ended(printed(3)),
            "The app closed right after it opened.",
        ),
        (
            Problem::Root(printed(1)),
            "This app does not run as the root user.",
        ),
    ] {
        let failure = Failure::apps(problem.clone(), Words::EN);
        assert_eq!(failure.message(Words::EN), sentence);
        assert_eq!(failure.details(), problem.details());
    }
}

#[test]
fn a_podbag_error_of_several_lines_is_one_sentence() {
    let lines = vec!["Error: pull".to_owned(), "manifest unknown".to_owned()];
    let failure = Failure::podbag(podbag::Error::Program(lines), Words::EN);
    assert_eq!(failure.message(Words::EN), "The task did not finish.");
    assert_eq!(failure.details(), ["Error: pull", "manifest unknown"]);
    let one = Failure::podbag(podbag::Error::Program(vec!["no space".into()]), Words::EN);
    assert_eq!(one.message(Words::EN), "no space");
}

#[test]
fn restarting_for_an_edit_gives_the_same_package_warning_as_stopping() {
    let mut s = Session::new(Arc::new(Mock::sample()), Jobs::Inline, Words::EN);
    let _ = s.refresh();
    let key = s.inside.plan("1", App::Update(None)).unwrap();
    s.inside.send = Some(Arc::new(|_| {}));
    assert!(s.inside.go(&key));
    let (_, text) = s.stop_question("1").unwrap();
    let mut draft = s.draft(s.vm("1").unwrap());
    draft.cpu = 2;
    let _ = s.save_edit(draft);
    let _ = s.restart_edit("1");
    let (number, _, warning) = s.stop_prompt().unwrap();
    assert_eq!(warning, text);
    let _ = s.answer_stop(number, false);
    assert!(s.pending_edit("1"));
}

#[test]
fn the_same_port_on_different_loopback_addresses_uses_separate_tunnels() {
    let mut pages = super::super::tests::sample();
    for name in ["127.0.0.1", "::1", "127.0.0.1"] {
        pages.address("1", name, 5173, true);
    }
    assert_eq!(pages.actions.forwards.len(), 2);
    pages.actions.disconnect("1");
    assert!(pages.actions.forwards.is_empty());
}

#[test]
fn refreshing_processes_hides_the_previous_list_until_the_new_reply() {
    use super::super::View;
    let mut pages = paused();
    let key = pages.read_processes("1", "web").unwrap();
    pages.finished(ResultOfAct {
        key,
        output: Ok(Output::Processes(vec!["PID 123".into()])),
    });
    assert_eq!(pages.processes("1", "web").known().unwrap(), &["PID 123"]);
    let key = pages.read_processes("1", "web").unwrap();
    assert!(matches!(pages.processes("1", "web"), View::Reading));
    pages.finished(ResultOfAct {
        key,
        output: Err(Lack::Busy.into()),
    });
    assert!(matches!(
        pages.processes("1", "web"),
        View::Lack(Lack::Busy)
    ));
    assert_eq!(
        pages.process_lines("1", "web"),
        [Lack::Busy.message(Words::EN)]
    );
    let key = pages.read_processes("1", "web").unwrap();
    assert!(matches!(pages.processes("1", "web"), View::Reading));
    pages.finished(ResultOfAct {
        key,
        output: Ok(Output::Processes(vec![])),
    });
    assert!(pages.processes("1", "web").known().unwrap().is_empty());
    assert_eq!(
        pages.process_lines("1", "web"),
        [Words::EN.t("containers.empty_processes")]
    );
}

#[test]
fn returning_to_a_pending_process_list_keeps_its_result_when_another_read_finishes() {
    let mut pages = paused();
    let web = pages.read_processes("1", "web").unwrap();
    let db = pages.read_processes("1", "db").unwrap();
    assert!(pages.read_processes("1", "web").is_none());
    pages.finished(ResultOfAct {
        key: web,
        output: Err(Lack::Busy.into()),
    });
    pages.finished(ResultOfAct {
        key: db,
        output: Ok(Output::Processes(vec!["PID 456".into()])),
    });
    assert_eq!(
        pages.process_lines("1", "web"),
        [Lack::Busy.message(Words::EN)]
    );
}
