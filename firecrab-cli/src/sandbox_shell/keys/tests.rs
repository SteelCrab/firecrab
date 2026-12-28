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
        assert!(files.active(&state).is_empty());
    }
    fs::write(&path, public.replace("firecrab", "different")).unwrap();
    assert!(files.active(&state).is_empty());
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
    assert!(files.active(&state).is_empty());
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
        let run = |action: &str| {
            let response = if system {
                "echo 'identityfile ~/.ssh/firecrab_github'"
            } else {
                "return 1"
            };
            let script =
                format!("answer=unsupported\nchown() {{ :; }}\nssh() {{ {response}; }}\n{script}");
            std::process::Command::new("sh")
                .args(["-c", &script, "sh", action, "testbox"])
                .output()
                .unwrap()
                .status
                .code()
        };
        assert_eq!(run("new"), Some(0));
        if system {
            assert_eq!(fs::read(&config).unwrap(), original);
        }
        let pub_file = ssh.join("firecrab_github.pub");
        let public = fs::read(&pub_file).unwrap();
        assert_eq!(run("new"), Some(0));
        assert_eq!(fs::read(&pub_file).unwrap(), public);
        fs::write(&pub_file, b"changed\n").unwrap();
        assert_eq!(run("new"), Some(34));
        assert_ne!(run("remove"), Some(0));
        assert!(ssh.join("firecrab_github").is_file());
        fs::write(&pub_file, public).unwrap();
        assert_eq!(run("remove"), Some(0));
        assert_eq!(fs::read(&config).unwrap(), original);
        assert_eq!(fs::read_dir(&ssh).unwrap().count(), 1);
        assert_eq!(fs::read_dir(root.path().join("pins")).unwrap().count(), 0);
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
    assert!(files.active(&state).is_empty());
}

#[test]
fn json_results_and_wait_notices_use_separate_streams() {
    const CHILD: &str = "FIRECRAB_TEST_SSH_JSON_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let args = Args {
            json: true,
            action: Action::Off {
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
    let view = apply(&files, Action::Off { key: "work".into() }, |_| {
        // The local choice must already be durable before looking up a guest.
        assert!(files.state().unwrap().keys.is_empty());
        Err(proxy::SERVICE)
    })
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
        let view = apply(&files, Action::Off { key: "work".into() }, |_| {
            Err(proxy::SERVICE)
        })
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
fn renaming_a_sandbox_moves_only_its_own_login_and_reusing_the_name_drops_it() {
    use firecrab_api_types::{ShellAccessVm, VmState};
    let home = tempfile::tempdir().unwrap();
    let files = Files::new(home.path().into());
    let mut state = State::default();
    let path = files.generate("work").unwrap();
    files.switch(&mut state, &path, true).unwrap();
    let id = uuid::Uuid::new_v4();
    state.names.insert(id, "Dev".into());
    state.accounts.by_id.insert(id, "root".into());
    files.save(&state).unwrap();
    let config = || fs::read_to_string(files.dir.join("config")).unwrap();
    assert!(config().contains("Host dev.firecrab\n  User root"));
    let public = read_public(&path).unwrap();
    proxy::pin(&files, "dev", &public).unwrap();
    proxy::pin(&files, &id.to_string(), &public).unwrap();
    let pins = || fs::read_to_string(files.dir.join("known_hosts")).unwrap();
    files.refresh(id, "Renamed").unwrap();
    assert!(!pins().contains("dev.firecrab"));
    assert!(pins().contains(&id.to_string()));
    assert!(!config().contains("Host dev.firecrab"));
    assert!(config().contains("Host renamed.firecrab\n  User root"));
    let mut state = files.state().unwrap();
    let vm = ShellAccessVm {
        id: uuid::Uuid::new_v4(),
        name: "renamed".into(),
        state: VmState::Running,
        owner: None,
    };
    assert!(state.stale_login(&vm, "root"));
    files.inventory(&mut state, &[vm]).unwrap();
    assert!(!config().contains("User root\nHost"));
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
