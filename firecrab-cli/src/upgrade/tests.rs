use super::*;
use std::io::{Read, Write};

#[test]
fn current_means_the_oldest_component_and_newer_ones_never_go_back() {
    let parts = Versions {
        service: Some("0.5.10".into()),
        command: "0.5.2".into(),
        app: Some("0.5.3".into()),
    };
    assert_eq!(parts.current(true), Some("0.5.2"));
    assert!(!older(parts.service.as_deref(), "0.5.3"));
    assert!(!older(parts.app.as_deref(), "0.5.3"));
    assert!(older(Some(&parts.command), "0.5.3"));
    for text in [
        "",
        "v1.2",
        "1.2.3-rc",
        "1.2.3+0",
        "1.3.2;exit",
        "3.2.1\n",
        "1.02.4",
    ] {
        assert!(version(text).is_none());
    }
}

#[test]
fn one_lock_survives_a_dead_owner_and_excludes_a_second_update() {
    let root = tempfile::tempdir().unwrap();
    fs::write(root.path().join("lock"), "999999").unwrap();
    let guard = lock(root.path()).unwrap();
    assert!(lock(root.path()).is_err());
    drop(guard);
    assert!(lock(root.path()).is_ok());
}

#[test]
fn only_the_published_sizes_for_the_selected_files_count() {
    let meta: release::Payload = serde_json::from_value(json!({"tag_name":"v2.0.0",
        "assets":[{"name":"one","size":42},{"name":"two","size":9},{"name":"other","size":100}]}))
    .unwrap();
    let mut plan = Plan::default();
    plan.add(&meta, "one".into()).unwrap();
    plan.add(&meta, "two".into()).unwrap();
    assert_eq!(plan.total(), 51);
    assert!(plan.add(&meta, "missing".into()).is_err());
    assert_eq!(plan.report()["two"], 9);
}

#[test]
fn a_retry_reuses_only_complete_verified_files() {
    let root = tempfile::tempdir().unwrap();
    let target = root.path().join("one");
    let mut bytes = 0;
    let digest = hex::encode(sha2::Sha256::digest(b"abc"));
    for content in ["ab", "abc"] {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0; 2048];
            assert!(stream.read(&mut request).unwrap() > 0);
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\n{content}"
            )
            .unwrap();
        });
        let result = fetch::download(&url, &target, 3, &digest, &mut |n| {
            bytes = n;
            Ok(())
        });
        server.join().unwrap();
        assert_eq!(result.is_ok(), content == "abc");
        assert_eq!(target.exists(), content == "abc");
    }
    assert_eq!(bytes, 3);
    assert!(fetch::download("bad", &target, 3, &digest, &mut |_| Ok(())).is_ok());
    fs::write(&target, "xyz").unwrap();
    assert!(fetch::download("bad", &target, 3, &digest, &mut |_| Ok(())).is_err());
    assert!(!fetch::matches(&target, 3, &digest));
    assert!(fetch::space(1, 3).is_err());
}

#[cfg(unix)]
#[test]
fn a_failed_service_cannot_replace_either_command() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    let paths = ["firecrab", "firecrab-micromanager-macos"];
    for name in paths {
        fs::write(bin.join(name), "old").unwrap();
        fs::write(dir.path().join(name), "new").unwrap();
    }
    let fake = dir.path().join("guest-firecrab");
    for code in [1, 0] {
        crate::test_program::write_program(&fake, format!("#!/bin/sh\nexit {code}\n"));
        let result =
            service(Command::new(&fake)).and_then(|_| command::replace(&bin, dir.path(), &paths));
        assert_eq!(result.is_ok(), code == 0);
        for name in paths {
            assert_eq!(
                fs::read_to_string(bin.join(name)).unwrap(),
                if code == 0 { "new" } else { "old" }
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn missing_second_file_leaves_the_first_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir(&bin).unwrap();
    fs::write(bin.join("firecrab"), "old").unwrap();
    fs::write(dir.path().join("firecrab"), "new").unwrap();
    assert!(command::replace(&bin, dir.path(), &["firecrab", "helper"]).is_err());
    assert_eq!(fs::read_to_string(bin.join("firecrab")).unwrap(), "old");
}

#[test]
fn only_small_verified_release_news_is_shown() {
    let file = br#"{"format":1,"versions":[]}"#;
    let sums = format!(
        "{}  ./whats-new.json",
        hex::encode(sha2::Sha256::digest(file))
    );
    assert!(verified_news(file, &sums).is_some());
    assert!(verified_news(b"{}", &sums).is_none());
    assert!(verified_news(file, "").is_none());
    assert!(verified_news(&vec![0; 3_000_001], &sums).is_none());
}

#[cfg(unix)]
#[test]
fn only_a_report_for_the_right_build_confirms_a_restart() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let fake = root.path().join("desktop");
    for code in [
        "exit 1",
        "printf 0.5.1 > \"$FIRECRAB_UPDATE_RECEIPT\"",
        "printf 0.5.3 > \"$FIRECRAB_UPDATE_RECEIPT\"",
    ] {
        crate::test_program::write_program(
            &fake,
            format!("#!/bin/sh\ncd \"$(dirname \"$0\")\" || exit 1\n{code}\n"),
        );
        assert_eq!(
            restart::verify_launch(&fake, "0.5.3", root.path(), Duration::from_secs(5), true)
                .is_ok(),
            code.contains("0.5.3")
        );
    }
    crate::test_program::write_program(&fake, "#!/bin/sh\nwhile true; do :; done\n");
    assert_eq!(
        restart::verify_launch(&fake, "0.5.3", root.path(), Duration::ZERO, true),
        Err("timeout")
    );
    assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
}

#[cfg(target_os = "macos")]
#[test]
fn release_metadata_selects_three_parts_and_fetches_only_signed_off_news() {
    let file = br#"{"format":1,"versions":[{"version":"0.5.3","date":"","features":[]}]}"#;
    if std::env::var_os("FIRECRAB_TEST_LOCAL_RELEASE").is_some() {
        let url = std::env::var("FIRECRAB_RELEASE_BASE").unwrap();
        assert!(url.starts_with("http://127.0.0.1:"));
        assert_eq!(
            std::env::var("FIRECRAB_RELEASE_API").unwrap(),
            format!("{url}/latest")
        );
        let (meta, base) = release::lookup().unwrap();
        let parts = Versions {
            app: Some("0.5.2".into()),
            service: Some("0.5.0".into()),
            command: "0.5.1".into(),
        };
        let plan = Plan::select(&meta, &parts, true, true).unwrap();
        assert_eq!(plan.total(), 59_000_000);
        assert!(plan.host.is_some() && plan.cli.is_some() && plan.app.is_some());
        let without_cli = Plan::select(&meta, &parts, false, true).unwrap();
        assert!(without_cli.cli.is_none());
        let data = news(&meta, &format!("{base}/download/{}", meta.tag_name)).unwrap();
        assert_eq!(data["versions"][0]["version"], "0.5.3");
        return;
    }
    let meta = json!({"tag_name":"v0.5.3","assets":[
        {"name":"install.sh","size":1000},
        {"name":format!("firecrab-host-{}-gnu.tar.gz",std::env::consts::ARCH),"size":19_999_000},
        {"name":"firecrab-cli-aarch64-macos.tar.gz","size":9_000_000},
        {"name":"firecrab-desktop-aarch64-macos.dmg","size":30_000_000},
        {"name":"whats-new.json","size":file.len()}]});
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let server = std::thread::spawn(move || {
        let sums = format!(
            "{}  ./whats-new.json\n",
            hex::encode(sha2::Sha256::digest(file))
        );
        let mut paths = Vec::new();
        for client in listener.incoming() {
            let mut stream = client.unwrap();
            let mut request = [0; 2048];
            let n = stream.read(&mut request).unwrap();
            if n == 0 {
                break;
            }
            let route = std::str::from_utf8(&request[..n])
                .unwrap()
                .split_whitespace()
                .nth(1)
                .unwrap();
            let data = match route {
                "/latest" => meta.to_string().into_bytes(),
                "/download/v0.5.3/SHA256SUMS" => sums.as_bytes().to_vec(),
                "/download/v0.5.3/whats-new.json" => file.to_vec(),
                _ => panic!("unexpected request"),
            };
            paths.push(route.to_string());
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                data.len()
            )
            .unwrap();
            stream.write_all(&data).unwrap();
        }
        paths.len()
    });
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "upgrade::tests::release_metadata_selects_three_parts_and_fetches_only_signed_off_news",
        ])
        .env("FIRECRAB_TEST_LOCAL_RELEASE", "1")
        .env("NO_PROXY", "127.0.0.1")
        .env("FIRECRAB_RELEASE_API", format!("{base}/latest"))
        .env("FIRECRAB_RELEASE_BASE", base)
        .status()
        .unwrap();
    drop(std::net::TcpStream::connect(addr));
    assert!(status.success());
    assert_eq!(server.join().unwrap(), 3);
}

#[cfg(target_os = "macos")]
#[test]
fn a_restart_between_the_two_renames_restores_the_matching_helper() {
    for stop in 0..=2 {
        let root = tempfile::tempdir().unwrap();
        let bin = root.path();
        let stage = bin.join(".firecrab-abc123");
        fs::create_dir(&stage).unwrap();
        for name in ["firecrab", "firecrab-micromanager-macos"] {
            fs::write(bin.join(name), "old").unwrap();
            fs::hard_link(bin.join(name), stage.join(format!("{name}.old"))).unwrap();
            fs::write(stage.join(name), "new").unwrap();
        }
        command::mark_pair(bin, &stage).unwrap();
        for name in ["firecrab-micromanager-macos", "firecrab"]
            .iter()
            .take(stop)
        {
            fs::rename(stage.join(name), bin.join(name)).unwrap();
        }
        command::recover_pair(bin).unwrap();
        command::recover_pair(bin).unwrap();
        for name in ["firecrab", "firecrab-micromanager-macos"] {
            assert_eq!(
                fs::read_to_string(bin.join(name)).unwrap(),
                if stop == 2 { "new" } else { "old" }
            );
        }
        assert_eq!(fs::read_dir(bin).unwrap().count(), 2)
    }
}

#[cfg(target_os = "macos")]
#[test]
fn the_two_archive_members_and_the_binary_version_are_required() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let names = ["firecrab", "firecrab-micromanager-macos"];
    let file = dir.join("command.tar.gz");
    let command = dir.join(names[0]);
    crate::test_program::write_program(
        &command,
        "#!/bin/sh\n[ \"$1\" = --version ] && echo 'firecrab 0.5.3'\n",
    );
    for members in 1..=2 {
        fs::write(dir.join(names[1]), "helper").unwrap();
        let status = Command::new("/usr/bin/tar")
            .arg("-czf")
            .arg(&file)
            .arg("-C")
            .arg(dir)
            .args(&names[..members])
            .status()
            .unwrap();
        assert!(status.success());
        for version in ["0.5.2", "0.5.3"] {
            let stage = tempfile::tempdir_in(dir).unwrap();
            assert_eq!(
                command::prepare(&file, stage.path(), &names, version).is_ok(),
                version == "0.5.3" && members == 2
            );
        }
    }
}

#[test]
fn a_partial_or_damaged_download_cannot_reach_the_service() {
    let dir = tempfile::tempdir().unwrap();
    let name = "package";
    let sums = format!("{}  ./package", hex::encode(sha2::Sha256::digest(b"good")));
    let plan = Plan {
        files: vec![(name.into(), 4)],
        ..Default::default()
    };
    for data in [b"cut".as_slice(), b"fake", b"good"] {
        fs::write(dir.path().join(name), data).unwrap();
        assert_eq!(plan.check(dir.path(), &sums).is_ok(), data == b"good");
        assert_eq!(dir.path().join(name).is_file(), data == b"good")
    }
}

#[cfg(unix)]
#[test]
fn the_service_version_comes_from_the_installed_command_even_if_the_caller_is_newer() {
    let dir = tempfile::tempdir().unwrap();
    let exe = dir.path().join("firecrab");
    for (line, expect) in [
        ("firecrab 0.4.8", Some("0.4.8")),
        ("firecrab 0.5.3-rc", None),
        ("not a version", None),
    ] {
        crate::test_program::write_program(
            &exe,
            format!("#!/bin/sh\n[ \"$1\" = --version ] || exit 1\necho '{line}'\n"),
        );
        assert_eq!(
            read_service_version(Command::new(&exe).arg("--version")).as_deref(),
            expect
        );
    }
}

#[test]
fn desktop_path_alone_is_an_explicit_request_but_a_plain_check_never_probes_the_app() {
    use clap::Parser;
    let plain = crate::Cli::try_parse_from(["firecrab", "update", "--check", "--json"]).unwrap();
    let crate::Command::Update { desktop, app, .. } = plain.command else {
        panic!()
    };
    assert!(!desktop.includes_app(app));
    let explicit = crate::Cli::try_parse_from([
        "firecrab",
        "update",
        "--check",
        "--desktop-path",
        "/tmp/firecrab-desktop",
    ])
    .unwrap();
    let crate::Command::Update { desktop, app, .. } = explicit.command else {
        panic!()
    };
    assert!(desktop.includes_app(app));
}

#[test]
fn unmanaged_commands_never_advertise_a_release() {
    let mut parts = Versions {
        service: Some("0.5.3".into()),
        command: "0.5.2".into(),
        app: Some("0.5.3".into()),
    };
    assert_eq!(parts.current(false), Some("0.5.3"));
    parts.service = None;
    parts.app = None;
    assert_eq!(parts.current(false), None);
    assert_eq!(parts.current(true), Some("0.5.2"));
}

#[cfg(target_os = "macos")]
#[test]
fn absent_service_and_unmanaged_app_leave_the_command_actionable_then_only_the_service_remains() {
    let meta: release::Payload = serde_json::from_value(json!({"tag_name":"v0.5.3","assets":[
        {"name":"firecrab-cli-aarch64-macos.tar.gz","size":5},
        {"name":"firecrab-host-aarch64-gnu.tar.gz","size":6},
        {"name":"firecrab-host-x86_64-gnu.tar.gz","size":6},
        {"name":"install.sh","size":2}]}))
    .unwrap();
    let mut parts = Versions {
        service: None,
        command: "0.5.2".into(),
        app: Some("0.5.1".into()),
    };
    let plan = Plan::select(&meta, &parts, true, false).unwrap();
    assert_eq!(plan.total(), 5);
    assert!(plan.host.is_none() && plan.app.is_none());
    assert!(parts.app_download(false, "0.5.3"));
    parts.app = Some("0.5.3".into());
    parts.command = "0.5.3".into();
    assert!(!parts.app_download(false, "0.5.3"));
    assert_eq!(parts.current(true), Some("0.5.3"));
    parts.service = Some("0.5.2".into());
    assert_eq!(parts.current(true), Some("0.5.2"));
    let plan = Plan::select(&meta, &parts, true, true).unwrap();
    assert!(plan.host.is_some() && plan.app.is_none() && plan.cli.is_none());
    assert_eq!(plan.total(), 8);
}

#[cfg(unix)]
#[test]
fn a_late_app_without_rollback_keeps_running() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let exe = root.path().join("desktop");
    let marker = root.path().join("still-running");
    crate::test_program::write_program(
        &exe,
        format!("#!/bin/sh\nsleep 0.15\ntouch '{}'\n", marker.display()),
    );
    assert_eq!(
        restart::verify_launch(&exe, "0.5.3", root.path(), Duration::ZERO, false),
        Err("timeout")
    );
    for _ in 0..100 {
        if marker.exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("a slow application was killed");
}

#[cfg(unix)]
#[test]
fn an_expired_close_does_not_swap_and_a_late_exit_reopens_the_original() {
    use std::time::Duration;
    let root = tempfile::tempdir().unwrap();
    let app = root.path().join("desktop");
    let marker = root.path().join("restored");
    crate::test_program::write_program(
        &app,
        format!(
            "#!/bin/sh\nprintf %s \"$FIRECRAB_UPDATE_FAILED\" > '{}'\n",
            marker.display()
        ),
    );
    let mut calls = 0;
    assert_eq!(
        restart::wait_until_closed(&app, Duration::ZERO, |_| {
            calls += 1;
            calls < 3
        }),
        Err("close")
    );
    for _ in 0..100 {
        if fs::read_to_string(&marker)
            .as_deref()
            .is_ok_and(|s| s == "close")
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("closed app was left closed");
}

#[cfg(windows)]
#[test]
fn cleanup_accepts_a_new_file_but_not_a_system_file() {
    let file = tempfile::NamedTempFile::new().unwrap();
    assert!(cleanup::ours(file.path()));
    let system = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
        .join("System32")
        .join("kernel32.dll");
    assert!(system.is_file());
    assert!(!cleanup::ours(&system));
}

#[test]
fn cleanup_keeps_current_newer_unrelated_and_active_files() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for name in [
        "v0.5.0", "v0.5.1", "v0.5.2", "v0.5.3", "v0.5.4", "v0.5.bad", "other",
    ] {
        fs::create_dir(root.join(name)).unwrap();
    }
    let running = lock(&root.join("v0.5.1")).unwrap();
    fs::write(root.join("v0.5.2/notes"), "mine").unwrap();
    for name in [
        "v0.5.3/.tmpabcD39",
        "v0.5.3/.tmp-other",
        "v0.5.3/firecrab-cli-aarch64-macos.tar.gz",
        "c857aa74-f4b2-4b86-96bb-9ae2f6a2d083",
        "window.lock",
    ] {
        fs::write(root.join(name), "").unwrap();
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(root.join("other"), root.join("v0.4.0")).unwrap();
    cleanup::attempts(root, "v0.5.3");
    assert!(!root.join("v0.5.0").exists());
    assert!(!root.join("v0.5.3/.tmpabcD39").exists());
    assert!(!root.join("c857aa74-f4b2-4b86-96bb-9ae2f6a2d083").exists());
    for name in [
        "v0.5.1",
        "v0.5.2/notes",
        "v0.5.3/.tmp-other",
        "v0.5.3/firecrab-cli-aarch64-macos.tar.gz",
        "window.lock",
        "v0.5.4",
        "v0.5.bad",
        "other",
    ] {
        assert!(root.join(name).exists(), "{name}");
    }
    #[cfg(unix)]
    assert!(root.join("v0.4.0").is_symlink());
    drop(running);
    cleanup::attempts(root, "v0.5.3");
    assert!(!root.join("v0.5.1").exists());
}

#[test]
fn a_stale_close_signal_can_be_replaced_and_a_pending_quit_can_be_revoked() {
    let root = tempfile::tempdir().unwrap();
    let marker = root.path().join("close-77");
    fs::write(&marker, "").unwrap();
    restart::request_close(&marker).unwrap();
    assert!(marker.exists());
    assert!(restart::withdraw(&marker));
    assert!(!marker.exists());
    assert!(!restart::withdraw(&marker));
    fs::write(&marker, "unrelated").unwrap();
    assert_eq!(restart::request_close(&marker), Err("close"));
    assert_eq!(fs::read_to_string(&marker).unwrap(), "unrelated");
}

#[test]
fn an_active_bootstrap_folder_and_unrecognized_names_survive_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let stage = root.path().join("bootstrap-89ab123456789abc");
    fs::create_dir(&stage).unwrap();
    let guard = lock(&stage).unwrap();
    let cli = stage.join("firecrab");
    fs::write(&cli, "new").unwrap();
    let other = root.path().join("v0.5.1");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("private"), "mine").unwrap();
    cleanup::attempts(root.path(), "v0.5.3");
    assert!(cli.exists());
    assert!(other.join("private").exists());
    drop(guard);
    cleanup::attempts(root.path(), "v0.5.3");
    assert!(!stage.exists());
    assert!(other.join("private").exists());
}

#[test]
fn service_wait_observes_all_power_holders_cancellation_and_the_deadline() {
    use std::time::Duration;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("power.lock");
    let holder = || {
        let f = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        f.lock_shared().unwrap();
        f
    };
    let (a, b) = (holder(), holder());
    let limit = Duration::from_secs(2);
    let mut n = 0;
    let result = wait_for_power(dir.path(), limit, || {
        n += 1;
        match n {
            1 => a.unlock().map_err(|_| "unlock"),
            2 => Err("cancelled"),
            _ => panic!("cancel must end wait"),
        }
    });
    assert_eq!(result, Err("cancelled"));
    wait_for_power(dir.path(), Duration::ZERO, || Ok(())).unwrap();
    b.unlock().unwrap();
    let mut calls = 0;
    wait_for_power(dir.path(), limit, || {
        calls += 1;
        Ok(())
    })
    .unwrap();
    assert_eq!(calls, 1);
}
