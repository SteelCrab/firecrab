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

#[test]
fn the_ssh_wrapper_can_run_the_account_script_on_older_bash() {
    let tmp = tempfile::tempdir().unwrap();
    let script = account_script(&fixture(tmp.path()));
    // Parse the whole body but leave before touching the host.
    let guest = format!("echo \"ready $2\"\nexit 0\n{}", account::SCRIPT);
    let script = script.replace(account::SCRIPT, &guest);
    assert!(script.contains(&guest));
    for shell in ["/bin/sh", "/bin/bash"] {
        if !Path::new(shell).exists() {
            continue;
        }
        let result = std::process::Command::new(shell)
            .args(["-c", &script])
            .output()
            .unwrap();
        assert!(result.status.success(), "{shell}");
        assert_eq!(result.stdout, b"ready guest\n");
    }
}

fn login(user: &str, body: &str) -> (Result<()>, String, Option<String>) {
    use std::cell::RefCell;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let files = Files::new(root.into());
    let vm = vm();
    let key = files.generate("work").unwrap();
    let mut state = State::default();
    files.switch(&mut state, &key, true).unwrap();
    state.granted.insert(vm.id);
    state.names.insert(vm.id, vm.name.clone());
    files.save(&state).unwrap();
    let public = read_public(&key).unwrap();
    fs::write(root.join("known_hosts"), format!("127.0.0.1 {public}")).unwrap();
    let ssh = root.join("ssh");
    crate::test_program::write_program(&ssh, format!("#!/bin/sh\nscript=$(cat)\n{body}\n"));
    let target = Target::fixture(root.into(), vm.id, "127.0.0.1".parse().unwrap(), ssh);
    let mut context = fixture(root);
    let messages = std::rc::Rc::new(RefCell::new(Vec::new()));
    let lines = messages.clone();
    let flag = root.join("ssh.noticed");
    context.say = Box::new(move |line| {
        if line.contains("Preparing SSH access") {
            fs::write(&flag, "").unwrap();
        }
        lines.borrow_mut().push(line.to_owned());
    });
    let result = prepare(&files, &context, &vm, "dev", user, &target);
    let message = messages.borrow().join("\n");
    let account = files.state().unwrap().accounts.by_id.get(&vm.id).cloned();
    (result, message, account)
}

#[test]
fn root_authorizes_keys_without_running_any_account_script_or_changing_the_default() {
    let (result, message, account) = login(
        "root",
        r#"
case "$script" in
  *useradd*|*shell-account*) exit 32 ;;
  *"BEGIN Firecrab SSH keys"*) exit 0 ;;
  *) exit 1 ;;
esac"#,
    );
    assert_eq!(result, Ok(()));
    assert!(message.contains("root") && !message.contains("Preparing SSH access"));
    assert_eq!(account, None);
}

#[test]
fn an_already_granted_guest_announces_setup_before_the_first_install_only() {
    for missing in [true, false] {
        let script = format!(
            r#"
case "$*" in
  *" -- check "*) echo {} ;;
  *" -- create "*) test -f "$0.noticed" || exit 32; echo "ready guest" ;;
  *) case "$script" in *useradd*) exit 32;; *"BEGIN Firecrab SSH keys"*) exit 0;; *) exit 1;; esac ;;
esac"#,
            if missing { "missing" } else { "ready guest" }
        );
        let (result, message, _) = login("guest", &script);
        assert_eq!(result, Ok(()));
        assert_eq!(
            message.matches("Preparing SSH access").count(),
            usize::from(missing)
        );
    }
}

#[test]
fn only_an_unsupported_reply_remembers_root_for_the_next_connection() {
    let (result, message, account) = login(
        "guest",
        r#"
case "$*" in
  *" -- check "*) echo unsupported ;;
  *) exit 36 ;;
esac"#,
    );
    assert_eq!(result, Err(LOGIN));
    assert!(message.contains("ssh root@dev.firecrab"));
    assert_eq!(account.as_deref(), Some("root"));
}

#[test]
fn a_regular_login_reports_the_account_failure_and_never_authorizes_root_instead() {
    for (answer, stderr, reason) in [
        ("outdated", "", "restart"),
        ("no-name", "", "name"),
        ("stopping", "", "stopping"),
        ("no-packages", "offline", "offline"),
        ("no-packages", "first\\nmirror failed", "mirror failed"),
    ] {
        let script = format!(
            r#"
case "$script" in *"BEGIN Firecrab SSH keys"*) exit 32;; esac
case "$*" in *" -- check "*) echo missing; exit 0;; esac
printf '%s\n' '{answer}'
printf '{stderr}\n' >&2"#
        );
        let (result, report, account) = login("guest", &script);
        let message = format!("{report}\n{}", result.unwrap_err().1).to_ascii_lowercase();
        assert!(message.contains(reason), "{answer}: {message}");
        assert_eq!(account, None);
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
