use std::sync::{Arc, atomic::Ordering, mpsc::channel};
use std::time::Duration;

use super::{EN, KO, form};
use firecrab_desktop::commands::{At, End, Exit, Form, News, Table, Value};
use firecrab_desktop::host::{Action, Host, Vm};
use firecrab_desktop::mock::Mock;
use firecrab_desktop::session::{Jobs, MenuChoice, Msg, Session};

fn threaded(mock: Arc<Mock>) -> (Session, std::sync::mpsc::Receiver<Msg>) {
    let (tx, rx) = channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |msg| {
            let _ = tx.send(msg);
        }),
        refresh: channel().0,
    };
    (Session::new(mock, jobs, EN), rx)
}

#[test]
fn the_tray_waits_for_confirmation_only_if_turning_off_can_lose_files() {
    for words in [KO, EN] {
        for orderly in [false, true] {
            let mock = Arc::new(Mock::basic());
            mock.state
                .lock()
                .unwrap()
                .as_mut()
                .unwrap()
                .abilities
                .orderly_stop = orderly;
            let mut session = Session::new(mock.clone(), Jobs::Inline, words);
            let _ = session.refresh();
            let _ = session.apply(Msg::Menu(MenuChoice::Stop("1".into())));
            assert!(session.stop_question("2").is_none());
            assert_eq!(
                session.take_stop_question(),
                (!orderly).then(|| "1".to_owned())
            );
            assert!(session.take_stop_question().is_none());
            if !orderly {
                assert!(mock.asked().is_empty());
                let (title, text) = session.stop_question("1").unwrap();
                assert_eq!(
                    title,
                    if words == super::KO {
                        "dev 샌드박스를 끌까요?"
                    } else {
                        "Turn off the sandbox dev?"
                    }
                );
                assert!(text.contains("sync"));
                let _ = session.act(Action::Stop("1".into()));
            }
            assert_eq!(mock.asked(), [Action::Stop("1".into())]);
            let catalog = mock.catalog().unwrap();
            for path in ["vm stop", "service stop", "service restart", "vm start"] {
                let f = Form::new(catalog.command(path).unwrap());
                assert_eq!(
                    f.warning(words).is_some_and(|text| text.contains("sync")),
                    !orderly && path == "vm stop"
                );
            }
        }
    }
}

#[test]
fn delete_warns_about_unsaved_folder_changes_only_for_connected_sandboxes() {
    for words in [KO, EN] {
        let mut session = Session::new(Arc::new(Mock::sample()), Jobs::Inline, words);
        let _ = session.refresh();
        let warning = if words == super::KO {
            "아직 복사되지 않은"
        } else {
            "not on this Mac yet"
        };
        assert!(session.delete_question("1", "dev").1.contains(warning));
        assert!(!session.delete_question("2", "legacy").1.contains(warning));
    }
}

#[test]
fn the_first_notice_explains_the_last_failed_startup_step_only_in_error() {
    let detail = "실".repeat(301);
    let mut row = serde_json::json!({
        "id":"1", "name":"dev", "state":"error", "template":"debian",
        "cpu":1, "ram":512, "diskGb":4, "lastStop":"forced", "env":{"TOKEN":"private"},
        "startupTimeline":[
            {"outcome":"failed","detail":"old reason"},
            {"outcome":"failed","detail":detail},
            {"outcome":"future","detail":"unrelated"},
            {}
        ]
    });
    let mut vm: Vm = serde_json::from_value(row.clone()).unwrap();
    assert!(!format!("{vm:?}").contains("private"));
    for words in [KO, EN] {
        let prefix = if words == super::KO {
            "켜지 못했습니다"
        } else {
            "It could not turn on"
        };
        let notices = words.notices(&vm);
        assert_eq!(notices.len(), 2);
        assert_eq!(notices[0], format!("dev · {prefix}: {}", "실".repeat(300)));
    }
    vm.state = firecrab_desktop::host::VmState::Running;
    assert_eq!(EN.notices(&vm).len(), 1);
    for detail in [serde_json::Value::Null, serde_json::json!("  ")] {
        row["startupTimeline"][1]["detail"] = detail;
        let vm = serde_json::from_value(row.clone()).unwrap();
        assert_eq!(EN.notices(&vm).len(), 1);
    }
}

#[test]
fn only_known_shutdown_and_network_problems_give_notices() {
    let mut vm: Vm = serde_json::from_str(r#"{"id":"1","name":"dev","state":"running","template":"debian","cpu":1,"ram":512,"diskGb":4,"lastStop":"forced","previousShutdown":"unclean","networkWarning":"dnsUnreachable"}"#).unwrap();
    for words in [KO, EN] {
        let notices = words.notices(&vm);
        assert_eq!(notices.len(), 3);
        assert!(notices[0].contains(if words == super::KO {
            "강제로"
        } else {
            "by force"
        }));
        assert!(notices[1].contains(if words == super::KO {
            "정상으로"
        } else {
            "cleanly"
        }));
        assert!(notices[2].contains(if words == super::KO {
            "인터넷"
        } else {
            "internet"
        }));
    }
    for (last, previous) in [("orderly", "clean"), ("later", "new")] {
        vm.last_stop = Some(last.into());
        vm.previous_shutdown = Some(previous.into());
        vm.network_warning = Some("unexpected".into());
        assert!(EN.notices(&vm).is_empty());
    }
    for (mock, count) in [(Mock::sample(), 0), (Mock::with_notice(), 1)] {
        let snapshot = mock.snapshot().unwrap();
        assert_eq!(
            snapshot.vms.iter().flat_map(|vm| EN.notices(vm)).count(),
            count
        );
    }
}

#[test]
fn an_old_lease_list_cannot_replace_the_one_for_the_chosen_pool() {
    let mock = Arc::new(Mock::sample());
    let (tx, rx) = channel();
    let mut session = Session::new(
        mock,
        Jobs::Threads {
            send: Arc::new(move |m| tx.send(m).unwrap()),
            refresh: channel().0,
        },
        EN,
    );
    session.open_form(form("pool release"));
    let old: Vec<_> = (0..3)
        .map(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap())
        .collect();
    session.set_field("<POOL>", "p1");
    let _ = session.apply(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    for msg in old {
        let _ = session.apply(msg);
    }
    let form = session.commands.form.as_ref().unwrap();
    assert_eq!(form.field("<LEASE>").unwrap().choices.len(), 1);
    assert!(!form.field("<POOL>").unwrap().loading);
}

#[test]
fn the_ninth_command_waits_for_room_and_quit_stops_every_worker() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (tx, rx) = channel();
    let mut session = Session::new(
        mock.clone(),
        Jobs::Threads {
            send: Arc::new(move |m| {
                let _ = tx.send(m);
            }),
            refresh: channel().0,
        },
        KO,
    );
    session.load_catalog();
    let _ = session.apply(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    for path in [
        "vm list",
        "vm stop",
        "image list",
        "volume list",
        "network list",
        "schedule list",
        "pool list",
        "host list",
        "vm start",
    ] {
        let mut f = form(path);
        if f.field("<VM>").is_some() {
            f.set("<VM>", "1");
        }
        session.run(f.line());
    }
    assert_eq!(session.commands.runs.len(), 8);
    assert_eq!(session.unfinished(), Some(KO.unfinished("끄기")));
    assert!(session.update_work().is_some());
    assert!(!session.commands.can_run("vm start"));
    session.stop("vm stop");
    while session.commands.run("vm stop").unwrap().running() {
        let _ = session.apply(rx.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    assert_eq!(
        session
            .commands
            .run("vm stop")
            .unwrap()
            .end
            .as_ref()
            .unwrap()
            .exit,
        Exit::Stopped
    );
    assert_eq!(session.unfinished(), None);
    assert!(session.update_work().is_none());
    assert!(session.commands.can_run("vm start"));
    drop(session);
    assert_eq!(mock.lines().len(), 8);
}

#[test]
fn a_change_refreshes_the_group_and_the_sandbox_snapshot() {
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, KO);
    session.load_catalog();
    let table = mock.table("vm list", &At::default()).unwrap();
    let cmd = session
        .commands
        .catalog()
        .unwrap()
        .command("vm stop")
        .unwrap();
    session.open_form(Form::with(cmd, &table.items[0]));
    let form = session.commands.form.as_mut().unwrap();
    assert!(form.check());
    let line = form.line();
    session.run(line);
    assert!(session.vm("1").unwrap().state.can_start());
    let table = session.commands.tables["vm list"].as_ref().unwrap();
    assert_eq!(table.get(&table.items[0], "STATE"), "stopped");
}

#[test]
fn changing_the_host_discards_old_rows_and_changes_the_destination() {
    let mock = Arc::new(Mock::sample());
    let (mut session, rx) = threaded(mock.clone());
    let receive = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
    session.load_catalog();
    let _ = session.apply(receive());
    session.load_table("network list", At::default());
    let _ = session.apply(receive());
    let office = Table::read("network list", "ID\tNAME\nn3\toffice-net", "").unwrap();
    mock.tables
        .lock()
        .unwrap()
        .insert("network list".into(), office);
    session.open_form(form("host use"));
    let _ = session.apply(receive());
    session.set_field("<NAME>", "office");
    let f = session.commands.form.as_mut().unwrap();
    assert!(f.check());
    assert_eq!(f.first()[0].kind, Value::Host);
    let line = f.line();
    session.run(line);
    while session.commands.run("host use").unwrap().running() {
        let _ = session.apply(receive());
    }
    assert!(!session.commands.tables.contains_key("network list"));
    for _ in 0..3 {
        let _ = session.apply(receive());
    }
    let table = session.commands.tables["network list"].as_ref().unwrap();
    assert_eq!(table.items.len(), 1);
    assert_eq!(table.items[0].choice.name, "office-net");
    let c = session.commands.catalog().unwrap();
    assert_eq!(
        c.elsewhere("vm list", &At::default()).unwrap().name,
        "office"
    );
}

#[test]
fn an_update_keeps_visible_rows_and_reloads_even_a_pending_list() {
    let mock = Arc::new(Mock::sample());
    let (mut session, rx) = threaded(mock.clone());
    let receive = || rx.recv_timeout(Duration::from_secs(2)).unwrap();
    session.load_catalog();
    let _ = session.apply(receive());
    session.load_table("network list", At::default());
    let _ = session.apply(receive());
    session.load_table("volume list", At::default());
    let stale = receive();
    for path in ["network list", "volume list"] {
        mock.tables
            .lock()
            .unwrap()
            .get_mut(path)
            .unwrap()
            .items
            .clear();
    }
    session.run(form("update").line());
    while session.commands.run("update").unwrap().running() {
        let _ = session.apply(receive());
    }
    assert_eq!(
        session.commands.tables["network list"]
            .as_ref()
            .unwrap()
            .items
            .len(),
        2
    );
    let _ = session.apply(stale);
    assert!(!session.commands.tables.contains_key("volume list"));
    for _ in 0..3 {
        let _ = session.apply(receive());
    }
    for path in ["network list", "volume list"] {
        assert!(
            session.commands.tables[path]
                .as_ref()
                .unwrap()
                .items
                .is_empty()
        );
    }
}

#[test]
fn typing_an_api_waits_for_a_pause_and_discards_the_old_choices() {
    let (mut session, rx) = threaded(Arc::new(Mock::sample()));
    session.open_form(form("vm stop"));
    let old: Vec<_> = (0..2)
        .map(|_| rx.recv_timeout(Duration::from_secs(2)).unwrap())
        .collect();
    let started = std::time::Instant::now();
    for api in ["h", "ht", "https://office"] {
        session.set_field("--api", api);
    }
    for msg in old {
        let _ = session.apply(msg);
    }
    let field = session
        .commands
        .form
        .as_ref()
        .unwrap()
        .field("<VM>")
        .unwrap();
    assert!(field.loading && field.choices.is_empty());
    let timer = rx.recv_timeout(Duration::from_secs(3)).unwrap();
    assert!(started.elapsed() >= Duration::from_millis(600));
    let _ = session.apply(timer);
    while session
        .commands
        .form
        .as_ref()
        .unwrap()
        .fields()
        .iter()
        .any(|f| f.loading)
    {
        let _ = session.apply(rx.recv_timeout(Duration::from_secs(3)).unwrap());
    }
    assert!(
        !session
            .commands
            .form
            .as_ref()
            .unwrap()
            .field("<VM>")
            .unwrap()
            .choices
            .is_empty()
    );
    assert!(rx.try_recv().is_err());
}

#[test]
fn shutdown_waits_for_all_commands_and_prevents_new_runs() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (mut session, rx) = threaded(mock);
    let handle = session.shutdown_handle();
    for path in ["vm list", "network list"] {
        session.run(form(path).line());
    }
    handle.shutdown();
    assert_eq!(rx.try_iter().count(), 2);
    assert!(session.commands.runs.values().all(|run| run.stopping()));
    session.shutdown();
    session.run(form("image list").line());
    assert!(session.commands.run("image list").is_none());
}

#[test]
fn discarding_an_unfinished_run_stops_the_worker() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let (mut session, rx) = threaded(mock.clone());
    session.run(form("vm list").line());
    session.commands.runs.remove("vm list");
    let ended = rx.recv_timeout(Duration::from_secs(2));
    mock.hold.store(false, Ordering::Release);
    let Msg::Commands(reply) = ended.unwrap() else {
        panic!()
    };
    assert!(matches!(
        *reply,
        firecrab_desktop::session::Reply::Ended(
            _,
            End {
                exit: Exit::Stopped,
                ..
            }
        )
    ));
}

#[test]
fn the_last_callback_can_release_its_own_session() {
    let mock = Arc::new(Mock::sample());
    mock.hold.store(true, Ordering::Release);
    let owner = Arc::new(std::sync::Mutex::new(None::<Session>));
    let last = owner.clone();
    let (tx, rx) = channel();
    let jobs = Jobs::Threads {
        send: Arc::new(move |_| {
            if let Some(session) = last.lock().unwrap().take() {
                let clean =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(session)))
                        .is_ok();
                tx.send(clean).unwrap();
            }
        }),
        refresh: channel().0,
    };
    let mut session = Session::new(mock.clone(), jobs, EN);
    session.run(form("vm list").line());
    *owner.lock().unwrap() = Some(session);
    mock.hold.store(false, Ordering::Release);
    assert!(rx.recv_timeout(Duration::from_secs(2)).unwrap());
}

#[test]
fn a_table_keeps_spaces_unknown_columns_missing_cells_and_warnings() {
    let table=Table::read("volume list","ID\tNAME\tSIZE_GIB\tSTATE\tVM\tOTHER\nv1\tmy files\t20\tAttAChed\t1\textra\nv2\tx\t8\tavailable\t-","warning: low space\n").unwrap();
    assert_eq!(table.warning, "warning: low space");
    assert!(table.columns[0].key);
    assert!(table.columns[5].less);
    assert_eq!(table.columns[5].title(KO), "OTHER");
    let snapshot = Mock::sample().snapshot().unwrap();
    assert_eq!(
        table.row(&table.items[0], KO, &snapshot.vms),
        ["v1", "my files", "20 GB", "붙어 있음", "dev", "extra"]
    );
    assert_eq!(
        table.row(&table.items[1], EN, &[]),
        ["v2", "x", "8 GB", "Available", "", ""]
    );
}

#[test]
fn a_row_starts_a_form_with_the_id_even_when_names_repeat() {
    let mock = Mock::sample();
    let c = mock.catalog().unwrap();
    let table = mock.table("volume list", &At::default()).unwrap();
    let row = &table.items[1];
    let menu = c.group("volume").unwrap().menu(row);
    assert_eq!(menu.last().unwrap().path, "volume delete");
    let mut f = Form::with(c.command("volume attach").unwrap(), row);
    assert_eq!(f.first()[0].shown(), "cache (8 GB)");
    f.set("--vm", "1");
    f.set("--mount-path", "/data");
    assert!(!f.check());
    f.set_choices(Value::Vm, mock.choices_of(Value::Vm, &f.at(), &f));
    assert!(f.check());
    assert_eq!(
        f.line().args,
        [
            "volume",
            "attach",
            "--vm",
            "1",
            "--mount-path",
            "/data",
            "v2"
        ]
    );
    f.set("--host", "office");
    assert_eq!(f.value("--vm"), "");
    assert_eq!(f.value("<TARGET>"), "");
    f.set_choices(Value::Vm, Err("offline".into()));
    f.set("--vm", "typed");
    assert_eq!(f.field("--vm").unwrap().error.as_deref(), Some("offline"));
}

#[test]
fn choices_follow_the_pool_and_the_target_computer() {
    let mock = Mock::sample();
    let mut f = form("pool release");
    let choices = |f: &Form, kind| mock.choices_of(kind, &f.at(), f).unwrap();
    assert!(choices(&f, Value::Lease).is_empty());
    f.set("<POOL>", "p1");
    assert_eq!(choices(&f, Value::Lease)[0].value, "l1");
    let f = form("pool create");
    assert_eq!(choices(&f, Value::Image).len(), 3);
    assert_eq!(
        choices(&f, Value::Network)[0].shown(),
        "sandbox (172.31.240.0/24)"
    );
    let mut c = mock.catalog().unwrap();
    let hosts = Table::read(
        "host list",
        "NAME\tURL\tCURRENT\noffice\thttps://office\t*",
        "",
    )
    .unwrap();
    c.destinations(None, &hosts);
    assert_eq!(c.elsewhere("vm list", &f.at()).unwrap().name, "office");
    c.destinations(Some("https://env".into()), &hosts);
    assert_eq!(
        c.elsewhere("vm list", &f.at()).unwrap().detail,
        "https://env"
    );
    assert!(c.elsewhere("service status", &f.at()).is_none());
    assert!(c.find(EN, "  ").is_empty());
    assert_eq!(c.find(EN, "이미지 INSPECT")[0].path, "image inspect");
    assert_eq!(c.find(KO, "delete volume")[0].path, "volume delete");
}

#[test]
fn one_session_keeps_the_last_output_and_tells_the_face_when_it_ends() {
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, EN);
    session.load_catalog();
    let mut f = form("image inspect");
    f.set("<REFERENCE>", "debian:13");
    session.run(f.line());
    let run = session.commands.run("image inspect").unwrap();
    assert!(
        run.output
            .text
            .starts_with("OCI IMAGE debian-13\n  registry:        docker.io")
    );
    assert_eq!(run.end.as_ref().unwrap().exit, Exit::Code(0));
    assert_eq!(mock.lines(), [f.line()]);
    let [News::Ended { text, .. }] = &session.commands.news()[..] else {
        panic!()
    };
    assert_eq!(text, "Look up an image: done.");
    *mock.failure.lock().unwrap() = Some("disk full".into());
    *mock.exit_code.lock().unwrap() = Some(7);
    session.run(f.line());
    let run = session.commands.run("image inspect").unwrap();
    assert_eq!(run.output.text, "disk full");
    assert_eq!(EN.ended(run.end.as_ref().unwrap()), "Failed. Exit code 7");
    let end = End {
        exit: Exit::Code(0),
        elapsed: Duration::from_millis(1200),
    };
    assert_eq!(KO.ended(&end), "끝났습니다. 1.2초 걸렸습니다.");
    assert_eq!(EN.ended(&end), "Done in 1.2 s.");
}

#[test]
fn group_pages_warn_about_the_saved_host_before_opening_a_command() {
    let mut c = Mock::sample().catalog().unwrap();
    c.destinations(Some("https://remote".to_string()), &Table::default());
    assert_eq!(
        c.elsewhere("sandbox", &At::default()).unwrap().detail,
        "https://remote"
    );
    assert!(c.elsewhere("service", &At::default()).is_none());
}

#[test]
fn the_sample_changes_the_rows_just_as_it_reports() {
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, EN);
    session.load_catalog();
    let folders = mock.table("folder list", &At::default()).unwrap();
    session.run(Form::with(&form("folder remove").command, &folders.items[0]).line());
    assert_eq!(
        session.commands.tables["folder list"]
            .as_ref()
            .unwrap()
            .items
            .len(),
        1
    );
    let mut create = form("network create");
    create.set("--subnet", "172.31.1.0/24");
    for name in ["one", "two"] {
        create.set("[NAME]", name);
        session.run(create.line());
    }
    let table = session.commands.tables["network list"].as_ref().unwrap();
    assert_ne!(table.items[2].choice.value, table.items[3].choice.value);
    assert_eq!(table.items[2].choice.name, "one");
}

#[test]
fn creating_a_pool_and_a_schedule_changes_their_lists() {
    let mock = Arc::new(Mock::sample());
    let mut session = Session::new(mock.clone(), Jobs::Inline, EN);
    session.load_catalog();
    for (path, fields, table) in [
        (
            "pool create",
            vec![
                ("--name", "more"),
                ("--template", "ubuntu-26.04"),
                ("--network", "n1"),
                ("--min-ready", "1"),
                ("--max-size", "3"),
            ],
            "pool list",
        ),
        (
            "schedule create",
            vec![
                ("--name", "night"),
                ("--vm", "1"),
                ("--action", "stop"),
                ("--at", "2026-12-28T00:00:00Z"),
            ],
            "schedule list",
        ),
    ] {
        session.open_form(form(path));
        for (name, value) in fields {
            session.set_field(name, value);
        }
        let f = session.commands.form.as_mut().unwrap();
        assert!(f.check());
        let line = f.line();
        session.run(line);
        assert_eq!(
            session.commands.tables[table].as_ref().unwrap().items.len(),
            2
        );
    }
}

#[test]
fn sample_downloads_show_progress_and_preserve_the_command_layout() {
    use firecrab_desktop::commands::Stop;
    let mock = Mock::sample();
    let mut import = form("image import");
    import.set("<REFERENCE>", "alpine:3.24.1");
    let mut parts = Vec::new();
    let end = mock.run(&import.line(), &Stop::default(), &mut |part| {
        parts.push(part.text)
    });
    assert!(end.exit.success());
    assert_eq!(parts.len(), 3);
    assert!(parts[0].contains("Pulling"));
    assert!(parts[1].contains("Unpacking"));
    assert_eq!(parts[2].lines().last(), Some("    Installed"));
    for (path, field, value, separator) in [
        ("pool acquire", "<POOL>", "p1", "\n  state:"),
        ("host show", "[NAME]", "office", "\thttps://"),
    ] {
        let mut f = form(path);
        f.set(field, value);
        mock.run(&f.line(), &Stop::default(), &mut |part| {
            assert!(part.text.contains(separator))
        });
    }
}

#[test]
fn sample_json_keeps_ids_numbers_and_the_named_hosts() {
    use firecrab_desktop::commands::Stop;
    let mock = Mock::sample();
    let read = |path| {
        let mut f = form(path);
        f.flag("--json", true);
        let mut output = String::new();
        mock.run(&f.line(), &Stop::default(), &mut |part| output = part.text);
        serde_json::from_str::<serde_json::Value>(&output).unwrap()
    };
    assert_eq!(read("vm list")[0]["ram"], 4096);
    assert_eq!(read("volume list")[0]["attachedVmId"], "1");
    assert_eq!(
        read("host list")["hosts"]["office"]["url"],
        "https://office.example.com:5523"
    );
}

#[test]
fn image_pages_share_the_sidebar_title_and_only_hosts_explain_the_local_default() {
    let catalog = Mock::sample().catalog().unwrap();
    let host = catalog.group("host").unwrap();
    let images = catalog.group("image").unwrap();
    for words in [KO, EN] {
        assert_eq!(words.of(images.name), words.t("sidebar.linux_images"));
        assert_eq!(host.empty(words), words.t("command.none_yet.host"));
        assert_eq!(images.empty(words), words.t("command.none_yet"));
    }
}

#[test]
fn stopping_an_old_mac_service_also_warns_about_unsaved_files() {
    let mock = Mock::sample();
    mock.state
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .abilities
        .orderly_stop = false;
    let catalog = mock.catalog().unwrap();
    for path in ["vm stop", "service stop", "service restart"] {
        let f = Form::new(catalog.command(path).unwrap());
        assert!(f.warning(EN).unwrap().contains("sync"));
    }
}

#[cfg(unix)]
#[test]
fn a_command_terminal_counts_once_at_quit_and_keeps_its_screen_out_of_the_transcript() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("firecrab");
    super::program::write_program(
        &file,
        r#"#!/bin/sh
[ -t 0 ] && [ "$*" = 'shell dev' ] && [ "$PWD" = "$HOME" ] || exit 9
echo ready
read -r line
exit 3
"#,
    );
    let mut mock = Mock::sample();
    mock.program = Some(file);
    let mock = Arc::new(mock);
    let (mut session, messages) = threaded(mock.clone());
    let mut f = form("shell");
    f.set("[NAME]", "dev");
    session.run(f.line());
    let key = session.commands.run("shell").unwrap().terminal.unwrap();
    assert_eq!(session.unfinished(), Some(EN.count("term.quit", 1)));
    assert!(!session.commands.can_run("shell"));
    session.terminals.paste(key, "answer\n");
    while session.commands.run("shell").unwrap().running() {
        let _ = session.apply(messages.recv_timeout(Duration::from_secs(10)).unwrap());
    }
    let run = session.commands.run("shell").unwrap();
    assert_eq!(run.end.as_ref().unwrap().exit, Exit::Code(3));
    assert!(run.output.text.is_empty());
    assert!(session.terminals.frame(key, 0).is_some());
    assert!(session.unfinished().is_none());
    assert_eq!(mock.outside.load(Ordering::Relaxed), 0);
}
