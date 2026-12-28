use super::*;
use crate::{host::Host, mock::Mock, session::Jobs, settings::Store, words::Words};
use std::sync::Arc;

fn setup(mock: &Mock, store: Store) -> Session {
    let mut s = Session::new(Arc::new(mock.clone()), Jobs::Inline, Words::EN);
    s.restore_selection(&store);
    let _ = s.refresh();
    s
}

#[test]
fn sockets_merge_dual_stack_and_discard_process_arguments_and_internal_servers() {
    let sample = r#"LISTEN 0 4096 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=6,fd=8))
LISTEN 0 4096 [::1]:3000 [::]:* users:(("node",pid=23,fd=9))
LISTEN 0 4096 127.0.0.1:80 0.0.0.0:* users:(("nginx",pid=2,fd=8))
LISTEN 0 4096 0.0.0.0:80 0.0.0.0:* users:(("nginx",pid=2,fd=8))
LISTEN 0 4096 *:9101 *:* users:(("firecrab-agent",pid=2,fd=8))
LISTEN 0 4096 *:5432 *:* users:(("postgres",pid=553,fd=3))
LISTEN 0 4096 127.0.0.1:9000 *:*
LISTEN 0 4096 *:21778 *:* users:(("docker-proxy",pid=2,fd=8))"#;
    let sockets = parse(sample);
    assert_eq!(
        sockets.keys().copied().collect::<Vec<_>>(),
        [80, 3000, 5432, 9000]
    );
    assert_eq!(sockets[&80].program, "nginx");
    assert_eq!(sockets[&80].local, None);
    assert_eq!(sockets[&3000].local, Some("::1"));
    assert_eq!(sockets[&9000].local, Some("127.0.0.1"));
}

#[test]
fn proc_only_offers_listeners_and_preserves_the_loopback_family() {
    let ports = parse(
        "0: 0100007F:1F90 00000000:0000 0A\n1: 00000000000000000000000001000000:0BB8 00000000:0000 0A\n2: 00000000:0001 00000000:0000 01",
    );
    assert_eq!(ports.len(), 2);
    assert_eq!(ports[&8080].local, Some("127.0.0.1"));
    assert_eq!(ports[&3000].local, Some("::1"));
}

#[test]
fn edit_and_remove_a_live_rule_without_power_actions() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let first = Rule::tcp(6060, 80);
    let next = Rule::tcp(6061, 81);
    for (old, new, want) in [
        (None, Some(first), Some(first)),
        (Some(first), Some(next), Some(next)),
        (Some(next), None, None),
    ] {
        let _ = s.publish("1", old, new);
        let state = mock.snapshot().unwrap();
        assert_eq!(
            state.vms[0].port_forwards,
            want.into_iter().collect::<Vec<_>>()
        );
        assert_eq!(state.vms[0].state, VmState::Running);
        assert!(mock.asked().is_empty());
    }
}

#[test]
fn a_failed_change_leaves_the_rule_and_a_message_in_its_row() {
    let mock = Mock::sample();
    let mut s = setup(&mock, Store::sample());
    let rule = Rule::tcp(6060, 80);
    let _ = s.publish("1", None, Some(rule));
    *mock.failure.lock().unwrap() = Some("denied".into());
    let _ = s.publish("1", Some(rule), None);
    let row = s.port_rows(s.vm("1").unwrap()).remove(0);
    assert_eq!(row.rule, Some(rule));
    assert_eq!(row.error.as_deref(), Some("denied"));
    assert!(!row.waiting);
}

#[test]
fn discovery_is_visible_only_every_five_seconds_and_ignores_persist_by_id() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:3000 *:*".into();
    let mut s = setup(&mock, Store::at(file.clone()));
    let now = Instant::now();
    assert!(s.port_rows(s.vm("1").unwrap()).is_empty());
    let _ = s.watch_ports("1", now);
    let rows = s.port_rows(s.vm("1").unwrap());
    assert!(!rows.is_empty() && rows.len() <= 3);
    let ignored = rows[0].guest;
    s.ignore_port("1", ignored);
    let _ = s.watch_ports("1", now + Duration::from_secs(4));
    assert_eq!(s.ports["1"].last, Some(now));
    let _ = s.watch_ports("1", now + Duration::from_secs(5));
    assert_ne!(s.ports["1"].last, Some(now));
    let mut s = setup(&mock, Store::at(file));
    for id in ["1", "3"] {
        let _ = s.watch_ports(id, now);
        assert_eq!(
            s.port_rows(s.vm(id).unwrap())
                .iter()
                .any(|row| row.guest == ignored),
            id == "3"
        );
    }
}

#[test]
fn connecting_skips_a_busy_number_and_a_closed_relay_is_not_ready() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    assert_ne!(free_port(port, &HashSet::new()), Some(port));
    let serve = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0; 128];
        let _ = stream.read(&mut buf);
        stream
            .write_all(b"HTTP/1.0 204 No Content\r\n\r\n")
            .unwrap();
        let (stream, _) = listener.accept().unwrap();
        drop(stream);
    });
    assert_eq!(probe(port), Some(true));
    assert_eq!(probe(port), None);
    serve.join().unwrap();
}

#[test]
fn ignoring_a_listener_clears_its_failed_connection() {
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:3000 *:*".into();
    let mut s = setup(&mock, Store::sample());
    let _ = s.watch_ports("1", Instant::now());
    *mock.failure.lock().unwrap() = Some("denied".into());
    let _ = s.publish("1", None, Some(Rule::tcp(3000, 3000)));
    assert!(s.port_rows(s.vm("1").unwrap())[0].error.is_some());
    s.ignore_port("1", 3000);
    assert!(s.port_rows(s.vm("1").unwrap()).is_empty());
}

#[test]
fn the_next_suggestion_still_has_a_free_number_after_many_ignored_servers() {
    let mut mock = Mock::sample();
    mock.listeners = (31000..31034)
        .map(|n| format!("LISTEN 0 1 *:{n} *:*\n"))
        .collect();
    let mut s = setup(&mock, Store::sample());
    let now = Instant::now();
    let _ = s.watch_ports("1", now);
    for port in 31000..31033 {
        s.ignore_port("1", port);
    }
    let _ = s.watch_ports("1", now + Duration::from_secs(5));
    let rows = s.port_rows(s.vm("1").unwrap());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].free, Some(31033));
}

#[test]
fn a_timeout_goes_away_when_a_scan_finds_the_published_port_or_the_vm_stops() {
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:80 *:*".into();
    let rule = Rule::tcp(8080, 80);
    mock.state.lock().unwrap().as_mut().unwrap().vms[0]
        .port_forwards
        .push(rule);
    let mut s = setup(&mock, Store::sample());
    for off in [false, true] {
        let _ = s.ports_read(Reply::Checked("1".into(), rule, None));
        assert!(s.port_rows(s.vm("1").unwrap())[0].error.is_some());
        if off {
            mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = VmState::Stopped;
            let _ = s.refresh();
        } else {
            let _ = s.watch_ports("1", Instant::now());
            assert!(s.port_rows(s.vm("1").unwrap())[0].http);
        }
        assert!(s.port_rows(s.vm("1").unwrap())[0].error.is_none());
    }
}

#[test]
fn dismissing_a_failed_manual_rule_does_not_hide_a_later_server() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let mut mock = Mock::sample();
    let mut s = setup(&mock, Store::at(file.clone()));
    *mock.failure.lock().unwrap() = Some("denied".into());
    let _ = s.publish("1", None, Some(Rule::tcp(5432, 5432)));
    s.ignore_port("1", 5432);
    assert!(s.port_rows(s.vm("1").unwrap()).is_empty());
    mock.listeners = "LISTEN 0 1 *:5432 *:*".into();
    let mut s = setup(&mock, Store::at(file));
    let _ = s.watch_ports("1", Instant::now());
    assert!(
        s.port_rows(s.vm("1").unwrap())
            .iter()
            .any(|r| r.guest == 5432)
    );
}

#[test]
fn scans_reuse_positive_and_negative_http_results_until_the_rule_or_boot_changes() {
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:80 *:*".into();
    let web = Rule::tcp(8080, 80);
    let db = Rule::tcp(5432, 5432);
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].port_forwards = vec![web, db];
    let mut s = setup(&mock, Store::sample());
    // Give the initial connection checks answers opposite to the next scan's fixtures.
    let _ = s.ports_read(Reply::Checked("1".into(), web, Some(false)));
    let _ = s.ports_read(Reply::Checked("1".into(), db, Some(true)));
    let now = Instant::now();
    let answers = |s: &Session| {
        s.port_rows(s.vm("1").unwrap())
            .into_iter()
            .filter(|r| r.rule.is_some())
            .map(|r| r.http)
            .collect::<Vec<_>>()
    };
    for i in 0..3 {
        let _ = s.watch_ports("1", now + Duration::from_secs(5 * i));
        assert_eq!(answers(&s), [false, true]);
    }
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].port_forwards[0].guest = 3000;
    let _ = s.refresh();
    let _ = s.watch_ports("1", now + Duration::from_secs(20));
    assert_eq!(answers(&s), [true, true]);
    for state in [VmState::Stopped, VmState::Running] {
        mock.state.lock().unwrap().as_mut().unwrap().vms[0].state = state;
        let _ = s.refresh();
    }
    let _ = s.watch_ports("1", now + Duration::from_secs(30));
    assert_eq!(answers(&s), [true, false]);
}

#[test]
fn a_relay_closing_on_head_is_not_ready_and_does_not_get_repeated_requests() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let rule = Rule::tcp(listener.local_addr().unwrap().port(), 5432);
    let mock = Mock::sample();
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].port_forwards = vec![rule];
    let mut s = setup(&mock, Store::sample());
    let _ = s.ports_read(Reply::Checked("1".into(), rule, None));
    let served = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut head = [0; 4];
        stream.read_exact(&mut head).unwrap();
        assert_eq!(&head, b"HEAD");
        listener
    });
    let http = scan::scan_http(&[rule], false, &HashMap::new());
    let listener = served.join().unwrap();
    let http = scan::scan_http(&[rule], false, &http);
    listener.set_nonblocking(true).unwrap();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    let now = Instant::now();
    s.ports.get_mut("1").unwrap().last = Some(now);
    let _ = s.ports_read(Reply::Found(
        "1".into(),
        now,
        Some(Scan {
            http,
            ..Default::default()
        }),
    ));
    assert!(s.port_rows(s.vm("1").unwrap())[0].error.is_some());
}

#[test]
fn a_restart_that_finishes_between_snapshots_discards_the_probe_result() {
    let mut mock = Mock::sample();
    mock.listeners = "LISTEN 0 1 *:80 *:*".into();
    let rule = Rule::tcp(8080, 80);
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].port_forwards = vec![rule];
    let mut s = setup(&mock, Store::sample());
    let _ = s.ports_read(Reply::Checked("1".into(), rule, Some(false)));
    let mut draft = s.draft(s.vm("1").unwrap());
    draft.cpu = 2;
    let _ = s.save_edit(draft);
    let _ = s.restart_edit("1");
    let _ = s.watch_ports("1", Instant::now());
    assert!(s.port_rows(s.vm("1").unwrap())[0].http);
}

#[test]
fn a_published_port_uses_the_running_container_on_the_guest_side() {
    use crate::nav::Tab;
    use crate::session::inside::{Look, What};

    let mut mock = Mock::sample();
    mock.listeners = [8080, 80, 5432, 9090]
        .map(|port| format!(r#"LISTEN 0 10 *:{port} *:* users:(("podbag-shim",pid=9,fd=6))"#))
        .join("\n");
    mock.state.lock().unwrap().as_mut().unwrap().vms[0].port_forwards = vec![
        Rule::tcp(8888, 8080),
        Rule::tcp(8080, 80),
        Rule::tcp(9999, 5432),
        Rule {
            host: 8081,
            guest: 8080,
            protocol: Protocol::Udp,
        },
    ];
    let mut s = setup(&mock, Store::sample());
    let now = Instant::now();
    let _ = s.watch_ports("1", now);
    let rows = s.port_rows(s.vm("1").unwrap());
    assert!(
        rows.iter()
            .all(|r| r.program.is_empty() && r.logo.is_none())
    );
    s.inside.frame(
        now,
        &[Look {
            vm: "1",
            what: What::Podbag(Tab::Containers),
        }],
    );
    let rows = s.port_rows(s.vm("1").unwrap());
    assert_eq!(rows[0].program, "web");
    let mark = rows[0].container.as_ref().unwrap();
    assert_eq!(mark.key, "container:1/web");
    assert_eq!(mark.default.value(), "logo:nginx");
    let json = serde_json::to_value(&rows).unwrap();
    assert_eq!(json[0]["container"][1], "logo:nginx");
    assert!(!json.to_string().contains("podbag-shim"));
    assert!(rows[1].program.is_empty());
    assert_eq!(rows[2].program, "db");
    assert_eq!(
        rows[2].container.as_ref().unwrap().default.value(),
        "logo:postgres"
    );
    assert!(rows[3].program.is_empty());
    assert!(
        rows.iter()
            .any(|r| r.guest == 9090 && r.found && r.program.is_empty())
    );
}
