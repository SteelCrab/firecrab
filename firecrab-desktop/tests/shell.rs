use firecrab_desktop::guest::access::Access;
use firecrab_desktop::guest::shell::*;
use std::time::Duration;

fn vm() -> Place {
    Place {
        on: true,
        ..Place::default()
    }
}

#[test]
fn only_plain_http_on_the_computer_can_supply_credentials() {
    let dir = tempfile::tempdir().unwrap();
    for bad in [
        "http://127.0.0.1@10.0.0.1",
        "https://127.0.0.1",
        "http://localhost.evil",
        "http://10.0.0.2:5523",
        "http://localhost:1/api",
        "http://127.0.0.1:0",
    ] {
        assert!(matches!(Access::at(dir.path(), bad), Err(Lack::Elsewhere)));
    }
    for good in [
        "http://localhost:5523/",
        "http://127.0.0.1:5523",
        "http://[::1]:5523",
    ] {
        assert!(Access::at(dir.path(), good).is_ok());
    }
}

#[test]
fn off_and_invalid_targets_make_no_connections() {
    let dir = tempfile::tempdir().unwrap();
    let access = Access::at(dir.path(), "http://127.0.0.1:1").unwrap();
    assert!(matches!(
        access.command(&Place::default(), &[], false),
        Err(Lack::Off)
    ));
    let mut vm = vm();
    vm.id = "../escape".into();
    vm.address = "127.0.0.1".into();
    assert!(matches!(
        access.command(&vm, &[], false),
        Err(Lack::Invalid)
    ));
    vm.id = "dev".into();
    vm.address.clear();
    access.started(&vm, Duration::from_secs(1));
    assert!(matches!(
        access.command(&vm, &[], false),
        Err(Lack::Starting)
    ));
    access.started(&vm, Duration::from_secs(121));
    assert!(matches!(
        access.command(&vm, &[], false),
        Err(Lack::Starting)
    ));
    access.started(&vm, Duration::from_secs(300));
    assert!(matches!(
        access.command(&vm, &[], false),
        Err(Lack::Invalid)
    ));
}

#[test]
fn quotes_and_newlines_reach_a_shell_once() {
    let value = "a'; echo wrong; 'b\n$(false)";
    let script = format!(
        "set -- {}\nprintf %s \"$1\"\nprintf %s \"$LC_ALL\" >&2\n",
        quote(value)
    );
    let out = Local::default()
        .run(&vm(), &script, &[], Limit::READ)
        .unwrap();
    assert_eq!(out.out, value.as_bytes());
    assert_eq!(out.err, b"C");
}

#[test]
fn a_bad_mark_cannot_finish_a_section_or_hide_a_failure() {
    let word = nonce().unwrap();
    let text = format!(
        "{word} BEGIN a\nbogus END a 0\n{word} END a 7\n{word} BEGIN b\nok\n{word} END b 0\n"
    );
    let parts = sections(&text, &word).unwrap();
    assert_eq!(parts[0].code, 7);
    assert_eq!(parts[0].body, "bogus END a 0");
    assert_eq!(parts[1].body, "ok");
    assert!(sections(&format!("{word} BEGIN a\nbroken"), &word).is_err());
    assert!(sections(&text.repeat(2), &word).is_err());
}

#[test]
fn endless_and_oversized_reads_end_without_waiting_for_their_output() {
    let small = Limit {
        bytes: 16,
        time: Duration::from_millis(150),
        ..Limit::READ
    };
    assert!(matches!(
        Local::default().run(&vm(), "while :; do :; done\n", &[], small),
        Err(Lack::Timeout)
    ));
    assert!(matches!(
        Local::default().run(
            &vm(),
            "printf '123456789'\nprintf '123456789' >&2\n",
            &[],
            Limit {
                bytes: 16,
                ..Limit::READ
            }
        ),
        Err(Lack::TooLarge)
    ));
}

#[test]
fn a_long_log_is_cleaned_and_a_follow_can_be_stopped() {
    let stop = Stop::default();
    let script = format!(
        "printf '\\033<hello>\\377{}\\n'\nwhile :; do :; done\n",
        "가".repeat(10000)
    );
    let end = Local::default().follow(&vm(), &script, &[], &stop, &mut |line| {
        assert_eq!(line.text.chars().count(), 200);
        assert!(!line.text.contains(['<', '>', '\x1b']));
        assert!(line.text.contains('�'));
        stop.ask();
    });
    assert_eq!(end, End::Stopped);
}

#[cfg(unix)]
#[test]
fn a_session_can_finish_while_a_connection_still_holds_the_pipe() {
    let dir = tempfile::tempdir().unwrap();
    let sh = Local::new(dir.path());
    let output = sh.run(
        &vm(),
        "(while [ ! -e release ]; do sleep 0.02; done; touch closed) &\necho finished\n",
        &[],
        Limit {
            time: Duration::from_secs(2),
            ..Limit::READ
        },
    );
    std::fs::write(dir.path().join("release"), []).unwrap();
    let result = sh.run(
        &vm(),
        "while [ ! -e closed ]; do sleep 0.02; done\n",
        &[],
        Limit::READ,
    );
    assert!(result.is_ok());
    assert_eq!(output.unwrap().out, b"finished\n");
}
