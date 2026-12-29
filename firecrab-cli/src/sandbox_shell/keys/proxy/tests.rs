use super::*;

fn fixture(home: &Path) -> Context {
    Context {
        api: Service {
            client: ApiClient::new("http://127.0.0.1:0".into()),
            pause: Duration::ZERO,
            patience: Duration::ZERO,
        },
        home: home.into(),
        plain_api: None,
        controller_id: String::new(),
        memory_mib: None,
        mac_user: Some("guest".into()),
        ask: Box::new(|_, _| panic!()),
        pick: Box::new(|_| panic!()),
        say: Box::new(|_| {}),
        poll: Duration::ZERO,
        limit: Duration::ZERO,
        notice: Duration::ZERO,
        install: Duration::from_secs(10),
        ssh: None,
    }
}

fn vm() -> ShellAccessVm {
    ShellAccessVm {
        id: Uuid::new_v4(),
        name: "dev".into(),
        owner: None,
        state: VmState::Running,
    }
}

#[cfg(target_os = "macos")]
#[test]
fn turning_off_a_key_does_not_wait_for_a_controller_wake() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir(tmp.path().join("runtime")).unwrap();
    fs::write(tmp.path().join("runtime/controlled"), "").unwrap();
    // There is no controller port. A quick lookup still probes the guest directly.
    assert!(matches!(target(&fixture(tmp.path()), &vm()), Err(MISSING)));
}

#[test]
fn an_account_installation_in_flight_cannot_restore_a_key_that_was_turned_off() {
    use std::sync::mpsc;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let files = Files::new(root.into());
    let mut state = State::default();
    let key = files.generate("work").unwrap();
    files.switch(&mut state, &key, true).unwrap();
    let vm = vm();
    let ssh = root.join("ssh");
    crate::test_program::write_program(
        &ssh,
        r#"#!/bin/sh
case "$*" in
  *"sh -se") if grep -q 'ssh-ed25519 '; then exit 9; fi
             touch "$0.revoked" ;;
  *) cat >/dev/null
     touch "$0.waiting"
     while [ ! -f "$0.release" ]; do sleep 0.02; done
     echo "ready guest" ;;
esac"#,
    );
    let target = Target::fixture(root.into(), vm.id, "127.0.0.1".parse().unwrap(), ssh);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            let _guard = files.lock_vm(vm.id).unwrap();
            prepare(&files, &fixture(root), &vm, "dev", "guest", &target)
        });
        let deadline = Instant::now() + Duration::from_secs(5);
        while !root.join("ssh.waiting").is_file() {
            assert!(
                Instant::now() < deadline,
                "the account script never started"
            );
            std::thread::yield_now();
        }
        let (send, recv) = mpsc::channel();
        let current = &files;
        scope.spawn(move || {
            let list = apply(current, Action::List, |_| Err(SERVICE)).unwrap();
            assert!(list.keys[0].on);
            let off = apply(
                current,
                Action::Off {
                    sandbox: vec![],
                    key: "work".into(),
                },
                |_| Err(SERVICE),
            )
            .unwrap();
            let _ = send.send(off.pending);
        });
        let answer = recv.recv_timeout(Duration::from_secs(1));
        fs::write(root.join("ssh.release"), "").unwrap();
        assert_eq!(answer.unwrap(), ["dev"]);
        assert_eq!(worker.join().unwrap(), Err(DISABLED));
    });
    assert!(root.join("ssh.revoked").is_file());
    assert!(!files.dir.exists());
}

#[test]
fn disabling_and_reenabling_a_scoped_key_offline_keeps_its_host_name() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let vm = vm();
    let mut state = State::default();
    files.generate("laptop").unwrap();
    files
        .change(
            &mut state,
            "laptop",
            catalog::Edit::On(Some(vec![vm.id])),
            std::slice::from_ref(&vm),
        )
        .unwrap();
    state.granted.insert(vm.id);
    files
        .change(&mut state, "laptop", catalog::Edit::Off(vec![]), &[])
        .unwrap();
    let target = Target::fixture(
        temp.path().into(),
        vm.id,
        "127.0.0.1".parse().unwrap(),
        temp.path().join("unused"),
    );
    assert!(!synchronize(&files, &target, &vm, Some(vec![]), Instant::now()).unwrap());
    let mut saved = files.state().unwrap();
    assert!(!saved.granted.contains(&vm.id));
    files
        .change(&mut saved, "laptop", catalog::Edit::On(None), &[])
        .unwrap();
    assert!(
        fs::read_to_string(files.dir.join("config"))
            .unwrap()
            .contains("Host dev.firecrab")
    );
}
