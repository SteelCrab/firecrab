use super::*;
use std::fs;

#[test]
fn a_key_works_only_as_long_as_the_whole_public_file_matches() {
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().to_owned());
    let name = "my work %h 'key'";
    let path = files.generate(name).unwrap();
    assert_eq!(
        files.generate(name).unwrap().file_stem().unwrap(),
        format!("{name}-2").as_str()
    );
    let mut state = State::default();
    files.switch(&mut state, &path, true).unwrap();
    assert!(files.list(&state).unwrap().iter().any(|k| k.on));
    let config = fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(config.contains("my work %%h 'key'"));
    assert!(config.contains("StrictHostKeyChecking yes"));
    let public = fs::read_to_string(&path).unwrap();
    for invalid in [
        format!("no-pty {public}"),
        public.repeat(2),
        "-----BEGIN OPENSSH PRIVATE KEY-----\n".to_string(),
        "ssh-ed25519 AAAA\n".to_string(),
    ] {
        fs::write(&path, invalid).unwrap();
        assert!(read_public(&path).and_then(|s| local::inspect(&s)).is_err());
        assert!(files.active(&state, uuid::Uuid::nil()).is_empty());
    }
    fs::write(&path, public.replace("firecrab", "different")).unwrap();
    assert!(files.active(&state, uuid::Uuid::nil()).is_empty());
    assert!(
        files
            .list(&state)
            .unwrap()
            .iter()
            .any(|k| k.problem == Some("changed"))
    );
    fs::remove_file(&path).unwrap();
    files.switch(&mut state, &path, false).unwrap();
    assert!(!files.ssh.join("config").exists());
    assert!(!files.dir.join("config").exists());
}

#[test]
fn only_our_two_lines_come_and_go() {
    for original in [
        b"Match all\r\n  User you".as_slice(),
        b"Host *\n ProxyCommand other\n",
        b"# \xff",
    ] {
        let with = include(original, true);
        assert!(with.ends_with(original));
        assert_eq!(include(&with, true), with);
        assert_eq!(include(&with, false), original);
    }
    let own = b"# mine\nInclude \"~/.firecrab/ssh/config\"\nHost *\n";
    assert_eq!(include(own, true), own);
    assert_eq!(include(own, false), own);
}

#[cfg(unix)]
#[test]
fn switching_follows_dotfile_links_and_keeps_the_mode() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().to_owned());
    let path = files.generate("id").unwrap();
    let target = root.path().join("dotfile");
    let original = b"Match all\r\n  User you";
    fs::write(&target, original).unwrap();
    symlink(&target, files.ssh.join("config")).unwrap();
    let mut state = State::default();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(files.switch(&mut state, &path, true).is_err());
    assert!(files.active(&state, uuid::Uuid::nil()).is_empty());
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    files.switch(&mut state, &path, true).unwrap();
    assert!(
        fs::read_to_string(&target)
            .unwrap()
            .starts_with("# Firecrab\r\nInclude ~/.firecrab/ssh/config\r\n")
    );
    for (file, mode) in [
        (files.ssh.clone(), 0o700),
        (files.dir.join("keys.json"), 0o600),
        (target.clone(), 0o640),
    ] {
        assert_eq!(
            fs::metadata(file).unwrap().permissions().mode() & 0o777,
            mode
        );
    }
    files.switch(&mut state, &path, false).unwrap();
    assert_eq!(fs::read(target).unwrap(), original);
    assert!(files.ssh.join("config").is_symlink());
}

#[test]
fn names_cannot_add_an_option_or_write_another_folder() {
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().to_owned());
    for name in ["a\nHost *", "../bad", "/bad", "..", "", "a\rb", "a\0b"] {
        assert!(files.generate(name).is_err());
    }
}

#[cfg(unix)]
#[test]
fn openssh_understands_the_name_and_private_key_path_with_special_characters() {
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().to_owned());
    let mut state = State::default();
    let path = files.generate("not \"a\" %h 'folder'").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    fs::write(files.dir.join("config"), "old program\n").unwrap();
    files.repair(&state).unwrap();
    let out = std::process::Command::new("ssh")
        .args(["-G", "-F"])
        .arg(files.dir.join("config"))
        .arg("dev.firecrab")
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("not \"a\" %%h 'folder'"));
    assert!(text.contains("ssh-proxy %n %r"));
    assert!(text.contains("identitiesonly yes"));
    fs::remove_file(path.with_extension("")).unwrap();
    files.repair(&state).unwrap();
    assert!(
        fs::read_to_string(files.dir.join("config"))
            .unwrap()
            .contains("folder'.pub\"")
    );
}

#[test]
fn ssh_keygen_checks_the_algorithm_and_rsa_size() {
    let temp = tempfile::tempdir().unwrap();
    for (kind, bits, allowed) in [
        ("rsa", "1024", false),
        ("rsa", "2048", true),
        ("ecdsa", "256", true),
    ] {
        let path = temp.path().join(bits);
        let out = std::process::Command::new("ssh-keygen")
            .args([
                "-q", "-t", kind, "-b", bits, "-C", "example", "-N", "", "-f",
            ])
            .arg(&path)
            .output()
            .unwrap();
        assert!(out.status.success());
        assert_eq!(
            local::inspect(&read_public(&path.with_extension("pub")).unwrap()).is_ok(),
            allowed
        );
    }
}

#[test]
fn a_host_is_an_unambiguous_local_sandbox_name_or_id() {
    use firecrab_api_types::{ShellAccessVm, VmOwner, VmState};
    let mut vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "Dev".into(),
        state: VmState::Running,
        owner: None,
    };
    let mut other = vm.clone();
    other.id = uuid::Uuid::new_v4();
    other.name = "dev".into();
    assert!(proxy::find(&[vm.clone(), other.clone()], "DEV").is_err());
    other.owner = Some(VmOwner::Queue);
    assert!(proxy::find(&[other.clone()], &other.id.to_string()).is_err());
    assert_eq!(proxy::find(&[vm.clone(), other], "dev").unwrap().id, vm.id);
    vm.name = "renamed".into();
    assert!(proxy::find(&[vm.clone()], "dev").is_err());
    assert_eq!(
        proxy::find(&[vm.clone()], &vm.id.to_string()).unwrap().name,
        "renamed"
    );
    assert_eq!(proxy::host("Dev.FIRECRAB").unwrap(), "dev");
    for name in [
        "dev",
        "a.firecrab.evil",
        "-v.firecrab",
        "a b.firecrab",
        "a\nb.firecrab",
    ] {
        assert!(proxy::host(name).is_err());
    }
}

#[test]
fn a_new_host_key_replaces_only_the_old_line_for_that_name() {
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().to_owned());
    let a = files.generate("first").unwrap();
    let b = files.generate("second").unwrap();
    let a = read_public(&a).unwrap();
    let b = read_public(&b).unwrap();
    local::mkdir(&files.dir).unwrap();
    proxy::pin(&files, "dev", &a).unwrap();
    proxy::pin(&files, "new-dev", &a).unwrap();
    proxy::pin(&files, "dev", &b).unwrap();
    let text = fs::read_to_string(files.dir.join("known_hosts")).unwrap();
    assert_eq!(text.lines().count(), 2);
    assert!(text.contains(&format!(
        "dev.firecrab {}",
        b.split_once(" firecrab").unwrap().0
    )));
    assert!(text.contains(&format!(
        "new-dev.firecrab {}",
        a.split_once(" firecrab").unwrap().0
    )));
    assert!(proxy::pin(&files, "dev", "bad key").is_err());
}

#[cfg(unix)]
#[test]
fn revoking_a_key_restores_the_service_line() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("authorized_keys");
    fs::write(&path, "operator\n").unwrap();
    let files = Files::new(root.path().to_owned());
    let key = read_public(&files.generate("id").unwrap()).unwrap();
    let run = |keys: &[String]| {
        let script = proxy::authorized(keys)
            .replace("/etc/firecrab/ssh/authorized_keys", path.to_str().unwrap())
            .replace("chown 0:0", "true");
        assert!(
            std::process::Command::new("/bin/sh")
                .args(["-ec", &script])
                .status()
                .unwrap()
                .success()
        );
        fs::read_to_string(&path).unwrap()
    };
    let with = run(std::slice::from_ref(&key));
    assert!(with.starts_with("operator\n#"));
    assert!(with.contains(key.split_whitespace().nth(1).unwrap()));
    assert_eq!(with, run(&[key]));
    assert_eq!(run(&[]), "operator\n");
}

#[cfg(unix)]
#[test]
fn only_github_can_confirm_a_user_or_a_deploy_key_and_only_with_exit_one() {
    let root = tempfile::tempdir().unwrap();
    crate::test_program::write_program(
        root.path().join("ssh"),
        "#!/bin/sh\nprintf '%s\\n' \"$ANSWER\" >&2\nexit \"$CODE\"\n",
    );
    for (line, code, result) in [
        (
            "Hi test-user! You've successfully authenticated, but GitHub does not provide shell access.",
            "1",
            "connected test-user",
        ),
        (
            "Hi user/repo! You've successfully authenticated, but GitHub does not provide shell access.",
            "1",
            "connected user/repo",
        ),
        ("Hi user/repo!", "0", "network"),
        ("Hi echo $USER!", "1", "network"),
        (
            "git@github.com: Permission denied (publickey).",
            "255",
            "denied",
        ),
        ("Host key verification failed.", "255", "hostkey"),
        (
            "WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED!",
            "255",
            "hostkey",
        ),
        ("Too many authentication failures", "255", "auth"),
        (
            "ssh: Could not resolve hostname github.com",
            "255",
            "network",
        ),
    ] {
        let output = std::process::Command::new("/bin/sh")
            .args(["-c", github::CHECK, "sh", "/test/config", "/test/key"])
            .env("PATH", format!("{}:/usr/bin:/bin", root.path().display()))
            .env("ANSWER", line)
            .env("CODE", code)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), result);
        assert!(output.stderr.is_empty());
    }
}

#[test]
fn the_three_github_fingerprints_match_the_published_keys() {
    let pins = include_str!("github_hosts");
    let expected = [
        "+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU",
        "p2QAMXNIC1TJYWeIOttrVc98/R1BUFWu3/LiyKgUfQM",
        "uNiVztksCsDhcc0u9e8BujQXVUpKZIDTMczCvj3tD2s",
    ];
    assert_eq!(pins.lines().count(), 3);
    for (line, wanted) in pins.lines().zip(expected) {
        let public = line.strip_prefix("github.com ").unwrap();
        assert_eq!(
            local::inspect(public).unwrap().2,
            format!("SHA256:{wanted}")
        );
    }
}

#[test]
fn disabling_an_unknown_key_leaves_an_existing_include_and_settings_alone() {
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().into());
    let public = files.generate("id").unwrap();
    let original = b"# Firecrab\nInclude ~/.firecrab/ssh/config\nHost *\n  User me";
    fs::write(files.ssh.join("config"), original).unwrap();
    let mut state = State::default();
    files.switch(&mut state, &public, false).unwrap();
    assert_eq!(fs::read(files.ssh.join("config")).unwrap(), original);
    files.switch(&mut state, &public, true).unwrap();
    files.switch(&mut state, &public, false).unwrap();
    assert_eq!(fs::read(files.ssh.join("config")).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn a_first_include_wins_over_the_users_catch_all_without_changing_other_hosts() {
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().into());
    let path = files.generate("id").unwrap();
    let mut state = State::default();
    let original = "Host *\r\n  User other\r\n  ProxyCommand special";
    let config = files.ssh.join("config");
    fs::write(&config, original).unwrap();
    files.switch(&mut state, &path, true).unwrap();
    let test = root.path().join("absolute");
    let effective = fs::read_to_string(&config).unwrap().replace(
        "~/.firecrab/ssh/config",
        &format!("\"{}\"", files.dir.join("config").display()),
    );
    fs::write(&test, effective).unwrap();
    for (host, proxy) in [
        ("dev.firecrab", "ssh-proxy %n %r"),
        ("outside", "proxycommand special"),
    ] {
        let reply = std::process::Command::new("ssh")
            .args(["-G", "-F"])
            .arg(&test)
            .arg(host)
            .output()
            .unwrap();
        assert!(reply.status.success());
        assert!(String::from_utf8(reply.stdout).unwrap().contains(proxy));
    }
    files.switch(&mut state, &path, false).unwrap();
    assert_eq!(fs::read_to_string(config).unwrap(), original);
}

#[cfg(unix)]
#[test]
fn only_the_recorded_github_pair_moves_to_the_new_home_and_it_moves_once() {
    use crate::micromanager::guest_ssh::quote;
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let base = root.to_str().unwrap();
    for folder in ["pins", "admin", "home"] {
        fs::create_dir(root.join(folder)).unwrap();
    }
    fs::write(
        root.join("passwd"),
        format!("dev:x:1001:1001::{base}/home:/bin/bash\nroot:x:0:0::{base}/admin:/bin/sh\n"),
    )
    .unwrap();
    let script = include_str!("github.sh")
        .replace("/etc/firecrab/busybox", "toolbox")
        .replace("/etc/passwd", &format!("{base}/passwd"))
        .replace("/etc/firecrab/ssh", &format!("{base}/pins"))
        .replace("/etc/ssh/ssh_config.d", &format!("{base}/conf"))
        .replace("/root/.ssh", &format!("{base}/admin/.ssh"))
        .replace("@hosts@", &quote(include_str!("github_hosts")))
        .replace("@check@", "false");
    let run = |action: &str| {
        let fake = r#"answer='ready dev'
[ "$1" != new ] || answer=unsupported
# Minimal Rocky images have cmp only in the toolbox.
if [ "$1" = migrate ]; then
    cmp() { return 127; }
    toolbox() { command "$@"; }
fi
id() { echo 1001; }
chown() { :; }
ssh() { return 1; }
setpriv() { shift 3; [ "$5" != ssh ] || return 1; "$@"; }"#;
        std::process::Command::new("sh")
            .args(["-c", &format!("{fake}\n{script}"), "sh", action, "box"])
            .output()
            .unwrap()
    };
    assert!(run("new").status.success());
    let src = root.join("admin/.ssh/firecrab_github");
    let dst = root.join("home/.ssh/firecrab_github");
    let saved = fs::read(&src).unwrap();
    fs::write(&src, "other").unwrap();
    assert!(run("migrate").status.success());
    assert!(!dst.exists());
    fs::write(&src, &saved).unwrap();
    let reply = run("migrate");
    assert!(reply.status.success() && reply.stdout.is_empty());
    assert!(fs::read(&dst).unwrap() == saved);
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let config = root.join("home/.ssh/config");
    let settings = fs::read_to_string(&config).unwrap();
    assert!(settings.contains("IdentityFile ~/.ssh/firecrab_github"));
    assert!(run("migrate").status.success());
    assert_eq!(fs::read_to_string(config).unwrap(), settings);
    fs::write(&dst, "mine").unwrap();
    assert!(run("migrate").status.success());
    assert!(fs::read(dst).unwrap() == b"mine");
    assert!(fs::read(src).unwrap() == saved);
}

#[cfg(unix)]
#[test]
fn github_removal_keeps_unrelated_settings_and_refuses_a_replaced_pair() {
    use crate::micromanager::guest_ssh::quote;
    for system in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().to_str().unwrap();
        let ssh = root.path().join(".ssh");
        fs::create_dir(&ssh).unwrap();
        fs::create_dir(root.path().join("pins")).unwrap();
        let config = ssh.join("config");
        let original = if system {
            b"# Firecrab GitHub key\nHost git.local\n  User own".as_slice()
        } else {
            b"Host other\r\n  User me".as_slice()
        };
        fs::write(&config, original).unwrap();
        let script = include_str!("github.sh")
            .replace("/etc/firecrab/ssh", &format!("{path}/pins"))
            .replace("/etc/ssh/ssh_config.d", &format!("{path}/conf"))
            .replace("/root/.ssh", &format!("{path}/.ssh"))
            .replace("account=$home/.ssh", &format!("account={path}/.ssh"))
            .replace("@hosts@", &quote(include_str!("github_hosts")))
            .replace("@check@", "false");
        let run = |action: &str, replace: &str| {
            let response = if system {
                "echo 'identityfile ~/.ssh/firecrab_github'"
            } else {
                "return 1"
            };
            let script =
                format!("answer=unsupported\nchown() {{ :; }}\nssh() {{ {response}; }}\n{script}");
            std::process::Command::new("sh")
                .args([
                    "-c", &script, "sh", action, "testbox", "ed25519", "Work", "false", replace,
                ])
                .output()
                .unwrap()
                .status
                .code()
        };
        assert_eq!(run("new", "false"), Some(0));
        if system {
            assert_eq!(fs::read(&config).unwrap(), original);
        }
        let pub_file = ssh.join("firecrab_github.pub");
        let public = fs::read(&pub_file).unwrap();
        assert_eq!(run("new", "false"), Some(0));
        assert_eq!(fs::read(&pub_file).unwrap(), public);
        fs::write(&pub_file, b"changed\n").unwrap();
        assert_eq!(run("new", "false"), Some(34));
        assert_ne!(run("remove", "false"), Some(0));
        assert!(ssh.join("firecrab_github").is_file());
        fs::write(&pub_file, public).unwrap();
        assert_eq!(run("remove", "false"), Some(0));
        assert_eq!(fs::read(&config).unwrap(), original);
        assert_eq!(fs::read_dir(&ssh).unwrap().count(), 1);
        assert_eq!(fs::read_dir(root.path().join("pins")).unwrap().count(), 0);
        assert_eq!(run("new", "true"), Some(0));
        assert_eq!(run("remove", "false"), Some(0));
    }
}

#[cfg(unix)]
#[test]
fn a_public_key_in_a_dotfiles_folder_can_be_enabled_through_its_link() {
    use std::os::unix::fs::symlink;
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let path = files.generate("work").unwrap();
    let target = home.path().join("dotfiles.pub");
    fs::rename(&path, &target).unwrap();
    symlink(&target, &path).unwrap();
    let mut state = State::default();
    files.switch(&mut state, &path, true).unwrap();
    assert!(files.list(&state).unwrap()[0].on);
    fs::remove_file(&path).unwrap();
    symlink(home.path(), &path).unwrap();
    assert!(read_public(&path).is_err());
    assert!(files.active(&state, uuid::Uuid::nil()).is_empty());
}

#[test]
fn json_results_and_wait_notices_use_separate_streams() {
    const CHILD: &str = "FIRECRAB_TEST_SSH_JSON_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let args = Args {
            json: true,
            action: Action::Off {
                sandbox: vec![],
                key: "../bad".into(),
            },
        };
        run(args, None, None);
        super::super::show("Still waiting for sample.");
        return;
    }
    let home = tempfile::tempdir().unwrap();
    let reply = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "sandbox_shell::keys::tests::json_results_and_wait_notices_use_separate_streams",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .output()
        .unwrap();
    assert!(reply.status.success());
    let out = String::from_utf8(reply.stdout).unwrap();
    assert!(
        out.lines()
            .any(|l| serde_json::from_str::<serde_json::Value>(l).is_ok())
    );
    assert!(!out.contains("Still waiting"));
    assert!(
        String::from_utf8(reply.stderr)
            .unwrap()
            .contains("Still waiting")
    );
}

#[test]
fn an_offline_service_cannot_leave_a_local_key_enabled() {
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let mut state = State::default();
    let path = files.generate("work").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    let id = uuid::Uuid::new_v4();
    state.granted.insert(id);
    state.names.insert(id, "dev".into());
    files.save(&state).unwrap();
    let view = apply(
        &files,
        Action::Off {
            sandbox: vec![],
            key: "work".into(),
        },
        |_| {
            // The local choice must already be durable before looking up a guest.
            assert!(files.state().unwrap().keys.is_empty());
            Err(proxy::SERVICE)
        },
    )
    .unwrap();
    assert_eq!(view.pending, ["dev"]);
    assert!(!view.keys[0].on);
    assert!(files.state().unwrap().granted.contains(&id));
    for p in ["keys.json", "known_hosts", "config"] {
        assert!(!files.dir.join(p).exists());
    }
    assert!(!files.ssh.join("config").exists());
}

#[test]
fn a_busy_guest_does_not_block_another_guest_or_listing_and_disabling() {
    use std::sync::mpsc;
    use std::time::Duration;
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let mut state = State::default();
    let path = files.generate("work").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    let busy = uuid::Uuid::new_v4();
    let guard = files.lock_vm(busy).unwrap();
    assert!(files.try_lock_vm(busy).unwrap().is_none());
    let (send, recv) = mpsc::channel();
    let root = home.path().to_owned();
    let worker = std::thread::spawn(move || {
        let files = Files::new(root);
        let other = files.lock_vm(uuid::Uuid::new_v4()).unwrap();
        let view = apply(&files, Action::List, |_| Err(proxy::SERVICE)).unwrap();
        assert!(view.keys[0].on);
        let view = apply(
            &files,
            Action::Off {
                sandbox: vec![],
                key: "work".into(),
            },
            |_| Err(proxy::SERVICE),
        )
        .unwrap();
        assert!(!view.keys[0].on);
        drop(other);
        let _ = send.send(());
    });
    let fast = recv.recv_timeout(Duration::from_secs(1));
    drop(guard);
    worker.join().unwrap();
    fast.unwrap();
    assert!(!files.dir.exists());
}

#[test]
fn repairing_the_ssh_config_retries_a_login_that_used_to_need_root() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let mut state = State::default();
    let key = files.generate("work").unwrap();
    files.switch(&mut state, &key, true).unwrap();
    let vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "dev".into(),
        state: VmState::Running,
        owner: None,
    };
    state.names.insert(vm.id, vm.name.clone());
    state.accounts.by_id.insert(vm.id, "root".into());
    files.save(&state).unwrap();
    // Repair also runs when the service is asleep, without an inventory.
    files.repair(&state).unwrap();
    let config = fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(!config.contains("Host dev.firecrab\n  User root"));
    files
        .inventory(&mut state, std::slice::from_ref(&vm))
        .unwrap();
    let config = fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(!config.contains("Host dev.firecrab\n  User root"));
    assert!(files.state().unwrap().accounts.by_id.is_empty());

    // An unsupported reply from the new command is a confirmed exception.
    state.record(&vm, "root".into(), "guest");
    files.save(&state).unwrap();
    let mut state = files.state().unwrap();
    files
        .inventory(&mut state, std::slice::from_ref(&vm))
        .unwrap();
    let config = fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(config.contains("Host dev.firecrab\n  User root"));
    assert_eq!(state.accounts.by_id.get(&vm.id).unwrap(), "root");
    state.record(&vm, "guest".into(), "guest");
    files.save(&state).unwrap();
    assert!(!files.state().unwrap().accounts.by_id.contains_key(&vm.id));
    assert!(
        !fs::read_to_string(files.dir.join("config"))
            .unwrap()
            .contains("Host dev.firecrab\n  User root")
    );
}

#[test]
fn renaming_a_sandbox_moves_only_its_own_login_and_reusing_the_name_drops_it() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let mut state = State::default();
    let path = files.generate("work").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    let id = uuid::Uuid::new_v4();
    state.names.insert(id, "Dev".into());
    state.accounts.by_id.insert(id, "guest".into());
    files.save(&state).unwrap();
    let config = || fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(config().contains("Host dev.firecrab\n  User guest"));
    let public = read_public(&path).unwrap();
    proxy::pin(&files, "dev", &public).unwrap();
    proxy::pin(&files, &id.to_string(), &public).unwrap();
    let pins = || fs::read_to_string(files.dir.join("known_hosts")).unwrap();
    files.refresh(id, "Renamed").unwrap();
    assert!(!pins().contains("dev.firecrab"));
    assert!(pins().contains(&id.to_string()));
    assert!(!config().contains("Host dev.firecrab"));
    assert!(config().contains("Host renamed.firecrab\n  User guest"));
    let mut state = files.state().unwrap();
    let vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "renamed".into(),
        state: VmState::Running,
        owner: None,
    };
    assert!(state.stale_login(&vm, "guest"));
    files.inventory(&mut state, &[vm]).unwrap();
    assert!(!config().contains("User guest\nHost"));
    assert!(files.state().unwrap().accounts.by_id.is_empty());
    assert!(!pins().contains(&id.to_string()));
}

#[cfg(unix)]
#[test]
fn a_login_can_use_an_existing_guest_account_and_explains_a_missing_one() {
    for (login, code) in [("ubuntu", 0), ("postgres", 0), ("root", 0), ("unknown", 36)] {
        let check = proxy::login_script(login);
        let result = std::process::Command::new("sh").args(["-c",&format!(
            "id() {{ case $3 in ubuntu|postgres|root) return 0;; *) return 1;; esac; }}\n{check}"
        )]).output().unwrap();
        assert_eq!(result.status.code(), Some(code), "{login}");
        assert!(result.stdout.is_empty());
    }
}

#[test]
fn a_failed_flush_leaves_the_original_in_place_and_success_syncs_the_parent() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("config");
    fs::write(&file, "before").unwrap();
    let fail = local::replace_with(&file, b"after", None, |_| {
        Err(std::io::Error::other("flush"))
    });
    assert!(fail.is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), "before");
    let mut calls = vec![];
    local::replace_with(&file, b"after", None, |f| {
        let dir = f.metadata()?.is_dir();
        assert_eq!(
            fs::read_to_string(&file)?,
            if dir { "after" } else { "before" }
        );
        calls.push(dir);
        f.sync_all()
    })
    .unwrap();
    #[cfg(unix)]
    assert_eq!(calls, [false, true]);
    #[cfg(windows)]
    assert_eq!(calls, [false]);
}

#[test]
fn a_legacy_name_override_is_not_used_for_a_replacement_sandbox() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let root = tempfile::tempdir().unwrap();
    let files = Files::new(root.path().into());
    let public = files.generate("work").unwrap();
    files.switch(&mut State::default(), &public, true).unwrap();
    let path = files.dir.join("keys.json");
    let old_id = uuid::Uuid::new_v4();
    let mut saved: serde_json::Value = local::read_json(&path).unwrap();
    saved.as_object_mut().unwrap().remove("names");
    saved["accounts"] = json!({"dev":"root", (old_id.to_string()): "root"});
    local::save_json(&path, &saved).unwrap();
    let vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "dev".into(),
        state: VmState::Running,
        owner: None,
    };
    let mut state = files.state().unwrap();
    assert_eq!(state.accounts.by_id.len(), 1);
    assert!(state.stale_login(&vm, "root"));
    let mut other = vm.clone();
    other.name = "unrelated".into();
    assert!(!state.stale_login(&other, "root"));
    other.id = old_id;
    other.name = "dev".into();
    assert!(!state.stale_login(&other, "root"));
    files
        .inventory(&mut state, std::slice::from_ref(&vm))
        .unwrap();
    assert!(!files.state().unwrap().stale_login(&vm, "root"));
}

#[test]
fn the_first_change_migrates_a_legacy_key_and_keeps_existing_connections() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let path = files.generate("laptop").unwrap();
    let line = read_public(&path).unwrap();
    let id = uuid::Uuid::new_v4();
    let data = json!({"keys":{(path.to_str().unwrap()):line},"created_config":true,"added_include":true,
        "granted":[id],"accounts":{(id.to_string()):"guest"},"names":{(id.to_string()):"dev"}});
    local::mkdir(&files.dir).unwrap();
    let saved = files.dir.join("keys.json");
    local::save_json(&saved, &data).unwrap();
    let state = files.state().unwrap();
    let list = files.list(&state).unwrap();
    assert!(list[0].on);
    assert_eq!(local::read_json::<serde_json::Value>(&saved).unwrap(), data);
    files.save(&state).unwrap();
    let v: serde_json::Value = local::read_json(&saved).unwrap();
    assert_eq!(v["version"], 2);
    assert!(v["keys"].is_array());
    assert_eq!(v["keys"][0]["public"], line);
    assert_eq!(v["keys"][0]["on"], true);
    assert_eq!(v["keys"][0]["sandboxes"], json!(null));
    assert_eq!(v["granted"], data["granted"]);
    assert_eq!(v["accounts"], data["accounts"]);
    assert_eq!(v["names"], data["names"]);
    let mut wrong = data;
    wrong["version"] = json!(2);
    let mut incomplete = v;
    incomplete["keys"][0]
        .as_object_mut()
        .unwrap()
        .remove("sandboxes");
    for bad in ["{".to_string(), wrong.to_string(), incomplete.to_string()] {
        fs::write(&saved, bad).unwrap();
        assert!(files.state().is_err());
    }
}

#[test]
fn limited_keys_keep_their_scope_when_disabled_or_when_a_guest_disappears() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let dev = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "Dev".into(),
        state: VmState::Running,
        owner: None,
    };
    let web = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "web-test".into(),
        ..dev.clone()
    };
    let vms = [dev.clone(), web.clone()];
    let path = files.generate("work").unwrap();
    let mut state = State::default();
    files
        .change(
            &mut state,
            "work",
            catalog::Edit::On(Some(vec![dev.id])),
            &vms,
        )
        .unwrap();
    assert!(files.active(&state, web.id).is_empty());
    assert_eq!(files.active(&state, dev.id).len(), 1);
    let cfg = fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(cfg.contains("Host dev.firecrab"));
    assert!(cfg.contains(&dev.id.to_string()));
    assert!(!cfg.contains("web-test"));
    assert!(cfg.contains("IdentityFile none"));
    files.switch(&mut state, &path, false).unwrap();
    files.switch(&mut state, &path, true).unwrap();
    assert!(files.active(&state, web.id).is_empty());
    files.inventory(&mut state, &[web]).unwrap();
    assert_eq!(state.keys[0].sandboxes, Some(vec![]));
    assert!(!state.keys[0].on);
    assert!(!files.ssh.join("config").exists());
    assert!(files.switch(&mut state, &path, true).is_err());
}

#[test]
fn labels_are_unique_and_hiding_a_local_key_preserves_the_file() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let path = files.generate("work").unwrap();
    files.generate("other").unwrap();
    let mut state = State::default();
    assert!(files.list(&state).unwrap().iter().all(|k| !k.on));
    for bad in ["OTHER", "", "bad\nname", "\u{1b}bad", &"x".repeat(61)] {
        assert!(
            files
                .change(&mut state, "work", catalog::Edit::Rename(bad), &[])
                .is_err()
        );
    }
    let label = "-내 💻 \"%' ";
    files
        .change(&mut state, "work", catalog::Edit::Rename(label), &[])
        .unwrap();
    files
        .change(&mut state, label.trim(), catalog::Edit::Remove, &[])
        .unwrap();
    assert!(path.is_file() && path.with_extension("").is_file());
    assert_eq!(files.list(&state).unwrap().len(), 1);
    assert!(state.keys.iter().any(|k| k.hidden && !k.on));
}

#[test]
fn imports_are_off_and_derived_public_files_belong_to_the_list() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let public = files.generate("personal").unwrap();
    let private = public.with_extension("");
    let mut state = State::default();
    let line = read_public(&public).unwrap();
    fs::remove_file(&public).unwrap();
    let (id, _) = files
        .import(
            &mut state,
            private.to_str().unwrap(),
            Some("Personal key"),
            None,
        )
        .unwrap();
    let copy = files.dir.join("keys").join(format!("{id}.pub"));
    assert!(copy.is_file());
    assert_eq!(files.list(&state).unwrap()[0].file, "personal");
    assert_eq!(state.keys[0].identity.as_ref(), Some(&private));
    assert!(!state.keys[0].on);
    assert!(!files.ssh.join("config").exists());
    files
        .change(&mut state, "Personal key", catalog::Edit::Remove, &[])
        .unwrap();
    assert!(!copy.exists() && private.exists());
    let (id, _) = files
        .import(&mut state, "-", Some("Token"), Some(&line))
        .unwrap();
    assert!(state.keys[0].identity.is_none());
    assert!(files.list(&state).unwrap()[0].file.is_empty());
    assert!(!state.keys[0].on);
    fs::write(&state.keys[0].file, "bad").unwrap();
    assert_eq!(files.list(&state).unwrap()[0].problem, Some("changed"));
    files
        .change(&mut state, &id.to_string(), catalog::Edit::Remove, &[])
        .unwrap();
    assert!(
        files
            .import(
                &mut state,
                "-",
                Some("Bad"),
                Some(&format!("{line}\n{line}"))
            )
            .is_err()
    );
}

#[test]
fn importing_a_hidden_public_file_shows_it_with_the_proposed_name() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let file = files.generate("work").unwrap();
    let mut state = State::default();
    files
        .change(&mut state, "work", catalog::Edit::Remove, &[])
        .unwrap();
    assert!(files.list(&state).unwrap().is_empty());
    files
        .import(&mut state, file.to_str().unwrap(), None, None)
        .unwrap();
    let keys = files.list(&state).unwrap();
    assert_eq!(keys.len(), 1);
    assert!(!keys[0].on);
    assert!(file.exists());
}

#[cfg(unix)]
#[test]
fn importing_a_private_file_refuses_open_permissions_and_large_or_special_files() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let key = files.generate("work").unwrap().with_extension("");
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    let mut state = State::default();
    let mut import = |file: &Path| files.import(&mut state, file.to_str().unwrap(), None, None);
    assert_eq!(import(&key).unwrap_err().0, "permissions");
    assert!(import(&files.ssh).is_err());
    assert!(import(Path::new("/dev/null")).is_err());
    fs::set_permissions(&key, fs::Permissions::from_mode(0o600)).unwrap();
    fs::File::options()
        .write(true)
        .open(&key)
        .unwrap()
        .set_len(1024 * 1024)
        .unwrap();
    assert!(import(&key).is_err());
    assert_eq!(import(&key.with_extension("ppk")).unwrap_err().0, "putty");
}

#[test]
fn the_helper_reads_only_one_answer_from_its_pipe() {
    let mut answers = std::io::Cursor::new(b"one\ntwo\n");
    assert_eq!(&**secret::read(&mut answers).unwrap(), b"one");
    assert_eq!(&**secret::read(&mut answers).unwrap(), b"two");
    assert!(secret::read(&mut answers).is_err());
}

#[test]
fn github_accepts_real_private_keys_and_rejects_text_and_public_files() {
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().to_owned());
    let key = files.generate("personal").unwrap();
    assert!(github::private(&key).is_err());
    let private = key.with_extension("");
    assert!(!github::private(&private).unwrap().encrypted);
    fs::write(&private, "hello").unwrap();
    assert!(github::private(&private).is_err());
}

#[test]
fn github_keeps_the_account_separate_from_the_key_label() {
    let mut key: github::Key = serde_json::from_value(
        json!({"public":"example","name":"user","result":"connected","checked":1}),
    )
    .unwrap();
    assert!(key.status().contains("user"));
    key.label = Some("New key".into());
    key.encrypted = true;
    assert!(key.status().contains("passphrase"));
    assert_eq!(serde_json::to_value(&key).unwrap()["name"], "user");
}

#[test]
fn a_stopped_sandbox_is_pending_until_the_key_is_removed_or_the_sandbox_is_deleted() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "dev".into(),
        state: VmState::Stopped,
        owner: None,
    };
    let mut state = State::default();
    let path = files.generate("laptop").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    state.granted.insert(vm.id);
    state.names.insert(vm.id, vm.name.clone());
    files.save(&state).unwrap();
    files
        .inventory(&mut state, std::slice::from_ref(&vm))
        .unwrap();
    assert!(state.granted.contains(&vm.id));
    files.switch(&mut state, &path, false).unwrap();
    assert!(state.granted.contains(&vm.id));
    files.inventory(&mut state, &[]).unwrap();
    assert!(state.granted.is_empty());
}

#[test]
fn a_file_suggests_a_name_without_adding_it_or_using_an_email_address() {
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let path = files
        .create(&State::default(), "Work desk", secret::Kind::Ed25519, &[])
        .unwrap();
    let file = path.to_str().unwrap();
    assert_eq!(files.suggest(file).unwrap(), "Work desk");
    let public = read_public(&path).unwrap();
    fs::write(&path, public.replace("Work desk", "dev@example.org")).unwrap();
    assert_eq!(files.suggest(file).unwrap(), "Work-desk");
    assert!(!files.dir.exists());
}

#[test]
fn a_key_file_has_only_one_scope_even_in_a_damaged_list() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let path = files.generate("work").unwrap();
    let mut key = catalog::Entry::from_file(path.clone(), read_public(&path).unwrap());
    key.on = true;
    key.sandboxes = Some(vec![uuid::Uuid::new_v4()]);
    let mut second = key.clone();
    second.id = uuid::Uuid::new_v4();
    second.sandboxes = None;
    local::mkdir(&files.dir).unwrap();
    local::save_json(
        &files.dir.join("keys.json"),
        &json!({"version":2,"keys":[key,second],"created_config":false}),
    )
    .unwrap();
    assert!(files.state().is_err());
}

#[test]
fn an_empty_selector_does_not_match_a_pasted_key() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let line = read_public(&files.generate("work").unwrap()).unwrap();
    let mut state = State::default();
    files
        .import(&mut state, "-", Some("Token"), Some(&line))
        .unwrap();
    assert!(files.matching(&state, "").unwrap().is_empty());
}

#[test]
fn creating_a_key_skips_a_file_still_reserved_by_a_missing_key() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let path = files.generate("work").unwrap();
    let mut state = State::default();
    files
        .change(&mut state, "work", catalog::Edit::Rename("Old"), &[])
        .unwrap();
    fs::remove_file(&path).unwrap();
    fs::remove_file(path.with_extension("")).unwrap();
    let result = apply(
        &files,
        Action::New {
            name: Some("work".into()),
            options: Default::default(),
        },
        |_| Err(proxy::SERVICE),
    );
    let view = result.unwrap();
    assert_eq!(view.keys.len(), 2);
    assert!(view.keys.iter().any(|k| k.file == "work-2" && !k.on));
}

#[test]
fn a_damaged_legacy_document_is_rejected_without_indexing_a_non_object() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    local::mkdir(&files.dir).unwrap();
    for bad in ["[]", "1", "null", "{}", "{"] {
        fs::write(files.dir.join("keys.json"), bad).unwrap();
        assert!(files.state().is_err());
    }
}

#[test]
fn a_legacy_file_name_is_resolved_inside_the_ssh_folder_before_migration() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let public = files.generate("desk").unwrap();
    let line = read_public(&public).unwrap();
    local::mkdir(&files.dir).unwrap();
    let saved = files.dir.join("keys.json");
    let data = json!({"keys":{"desk.pub":line},"created_config":false});
    local::save_json(&saved, &data).unwrap();
    let state = files.state().unwrap();
    assert_eq!(state.keys[0].file, public);
    assert_eq!(local::read_json::<serde_json::Value>(&saved).unwrap(), data);
    files.save(&state).unwrap();
    let migrated = files.state().unwrap();
    assert!(migrated.keys[0].valid());
    assert!(migrated.keys[0].file.is_absolute());
}

#[test]
fn importing_a_visible_key_again_keeps_its_name_scope_and_access() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let file = files.generate("work").unwrap();
    let mut state = State::default();
    let dev = uuid::Uuid::new_v4();
    files
        .change(&mut state, "work", catalog::Edit::Rename("Laptop"), &[])
        .unwrap();
    files
        .change(&mut state, "work", catalog::Edit::On(Some(vec![dev])), &[])
        .unwrap();
    state.granted.insert(dev);
    files.save(&state).unwrap();
    let before = fs::read(files.dir.join("keys.json")).unwrap();
    for path in [file.with_extension(""), file] {
        let view = apply(
            &files,
            Action::Add {
                file: path.to_str().unwrap().to_owned(),
                name: Some("Replacement".into()),
                suggest: false,
            },
            |_| Err(proxy::SERVICE),
        )
        .unwrap();
        assert_eq!(view.id, Some(state.keys[0].id));
        assert!(view.keys[0].on && view.pending.is_empty());
        assert_eq!(view.keys[0].name, "Laptop");
        assert_eq!(view.keys[0].sandboxes, Some(vec![dev]));
        assert!(fs::read(files.dir.join("keys.json")).unwrap() == before);
    }
}

#[test]
fn hiding_a_key_applies_only_to_that_key_at_that_path() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let file = files.generate("work").unwrap();
    let mut state = State::default();
    files
        .change(&mut state, "work", catalog::Edit::Rename("Original"), &[])
        .unwrap();
    files
        .change(&mut state, "work", catalog::Edit::Remove, &[])
        .unwrap();
    assert!(files.list(&state).unwrap().is_empty());
    fs::remove_file(&file).unwrap();
    fs::remove_file(file.with_extension("")).unwrap();
    assert!(files.list(&state).unwrap().is_empty());
    files.generate("work").unwrap();
    let list = files.list(&state).unwrap();
    assert_eq!(list.len(), 1);
    assert!(!list[0].on && list[0].problem.is_none());
    assert_eq!(list[0].name, "work");
    files
        .change(&mut state, "work", catalog::Edit::On(None), &[])
        .unwrap();
    assert_eq!(files.active(&state, uuid::Uuid::nil()).len(), 1);
}

#[test]
fn file_names_are_portable_and_never_take_over_ssh_settings() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let state = State::default();
    for (label, file) in [
        ("work/github", "work-github"),
        (r#"a:b?c*d\e|f"g<h>i"#, "a-b-c-d-e-f-g-h-i"),
        ("known_hosts", "known_hosts-2"),
        ("AUTHORIZED_KEYS", "AUTHORIZED_KEYS-2"),
        ("config", "config-2"),
        ("con", "con-2"),
        ("test.pub", "test.pub-2"),
    ] {
        let path = files
            .create(&state, label, secret::Kind::Ed25519, &[])
            .unwrap();
        assert_eq!(path, files.ssh.join(format!("{file}.pub")));
        assert!(read_public(&path).unwrap().ends_with(label));
    }
}

#[cfg(unix)]
#[test]
fn openssh_permission_errors_are_distinct_from_a_missing_public_key() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let key = files.generate("work").unwrap().with_extension("");
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(import::derive(&key).unwrap_err().0, "permissions");
    let invalid = temp.path().join("bad permissions");
    fs::write(&invalid, "invalid").unwrap();
    fs::set_permissions(&invalid, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(import::derive(&invalid).unwrap_err().0, "no_public");
}

#[test]
fn an_automatically_listed_public_key_is_not_renamed_when_imported() {
    let temp = tempfile::tempdir().unwrap();
    let files = Files::new(temp.path().into());
    let path = files.generate("work").unwrap();
    let mut state = State::default();
    files
        .import(&mut state, path.to_str().unwrap(), Some("Different"), None)
        .unwrap();
    assert!(state.keys.is_empty());
    assert_eq!(files.list(&state).unwrap()[0].name, "work");
}

#[cfg(unix)]
#[test]
fn the_guest_remembers_an_imported_key_until_removal() {
    use crate::micromanager::guest_ssh::quote;
    let tmp = tempfile::tempdir().unwrap();
    let files = Files::new(tmp.path().into());
    let file = files.generate("work").unwrap();
    let path = tmp.path().to_str().unwrap();
    fs::create_dir(tmp.path().join("pins")).unwrap();
    let script = include_str!("github.sh")
        .replace("/etc/firecrab/ssh", &format!("{path}/pins"))
        .replace("/etc/ssh/ssh_config.d", &format!("{path}/conf"))
        .replace("/root/.ssh", &format!("{path}/.ssh"))
        .replace("account=$home/.ssh", &format!("account={path}/.ssh"))
        .replace("@hosts@", &quote(include_str!("github_hosts")))
        .replace("@check@", "false");
    let script = format!(
        "answer=unsupported\nchown() {{ :; }}\nssh() {{ echo 'identityfile ~/.ssh/firecrab_github'; }}\n{script}"
    );
    let line = read_public(&file).unwrap();
    let public = line
        .split_whitespace()
        .take(2)
        .collect::<Vec<_>>()
        .join(" ");
    for action in ["import", "show", "remove"] {
        let output = std::process::Command::new("sh")
            .args([
                "-c", &script, "sh", action, "dev", "ed25519", "Office", "false", "false", &public,
            ])
            .stdin(fs::File::open(file.with_extension("")).unwrap())
            .output()
            .unwrap();
        assert!(output.status.success());
        assert!(output.stdout.ends_with(b"imported\n"), "{action}");
    }
}
