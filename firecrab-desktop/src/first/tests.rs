use super::*;

#[test]
fn the_bundled_installers_match_the_release_scripts() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for name in ["install-cli.sh", "install-cli.ps1"] {
        let original = root.join(name);
        if original.is_file() {
            assert_eq!(
                fs::read(original).unwrap(),
                fs::read(Path::new("assets/install").join(name)).unwrap()
            );
        }
    }
}

#[test]
fn the_command_folder_under_home_starts_with_a_tilde() {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap();
    let bin = Path::new(".local").join("bin");
    let mut plan = Plan::sample();
    plan.cli = PathBuf::from(home).join(&bin).join("firecrab");
    let folder = Path::new("~").join(bin);
    for w in [Words::EN, Words::KO] {
        let view = plan.view(w, &State::default());
        let expected = w.fill("setup.github", &[("folder", &folder.to_string_lossy())]);
        assert!(view.rows[1].text == expected.replace("· ", "·\u{a0}"));
    }
}

#[test]
fn only_missing_steps_are_offered() {
    let mut p = Plan::sample();
    assert_eq!(p.lines().len(), 2);
    p.version = Some("firecrab 0.5".into());
    assert_eq!(p.lines().len(), 1);
    assert!(p.lines()[0].contains("service install"));
    p.installed = true;
    assert!(p.lines().is_empty());
    assert!(p.view(Words::EN, &State::default()).button.is_none());
}

#[test]
fn an_unsupported_host_never_offers_to_download() {
    let mut p = Plan::sample();
    p.blocked = Some("setup.nested");
    let view = p.view(Words::EN, &State::default());
    assert_eq!(view.button, Some("Try again"));
    assert!(view.plain && view.commands.is_empty());
    assert_eq!(view.rows[0].state, "failed");
}

#[test]
fn two_faces_cannot_install_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let one = lock(dir.path(), Words::EN).unwrap();
    assert!(lock(dir.path(), Words::EN).is_err());
    drop(one);
    assert!(lock(dir.path(), Words::EN).is_ok());
}

#[test]
fn a_failed_check_offers_only_a_known_terminal_command() {
    let report = r#"{"ready":false,"checks":[{"id":"wsl_version","status":"fail","detail":"No WSL","fix":"Run wsl --update"}]}"#;
    let issue = diagnosis(report, Words::EN).unwrap_err();
    assert_eq!(issue.fix, Some("wsl --update"));
    assert!(
        diagnosis(&report.replace("wsl --update", "other"), Words::EN)
            .unwrap_err()
            .fix
            .is_none()
    );
    assert!(diagnosis(r#"{"ready":true,"checks":[]}"#, Words::EN).is_ok());
}

#[cfg(unix)]
fn fake(dir: &Path, body: &str) -> Plan {
    use std::os::unix::fs::PermissionsExt;
    let mut p = Plan::sample();
    p.dir = dir.join("stage");
    p.cli = dir.join("firecrab");
    fs::write(&p.cli, format!("#!/bin/sh\n{body}\n")).unwrap();
    fs::set_permissions(&p.cli, fs::Permissions::from_mode(0o700)).unwrap();
    p
}

#[cfg(unix)]
#[test]
fn a_failed_download_or_checksum_is_masked_even_in_details() {
    let dir = tempfile::tempdir().unwrap();
    for message in ["download failed", "SHA256 mismatch"] {
        let p = fake(
            dir.path(),
            &format!("echo '{message}'\necho 'token=discardme' >&2\nexit 1"),
        );
        let job = Job::new(p, Words::EN, Stop::default(), |_| {});
        let issue = job.command(Command::new(&job.plan.cli), 1).unwrap_err();
        assert!(issue.details.contains(message));
        assert!(!issue.details.contains("discardme") && !issue.message.contains("discardme"));
    }
}

#[cfg(unix)]
#[test]
fn a_stopped_run_can_start_again_with_the_existing_command() {
    let dir = tempfile::tempdir().unwrap();
    let p = fake(dir.path(), "echo 'download complete'");
    let stop = Stop::default();
    stop.ask();
    let job = Job::new(p.clone(), Words::EN, stop, |_| {});
    assert!(job.command(Command::new(&p.cli), 2).is_err());
    let job = Job::new(p.clone(), Words::EN, Stop::default(), |_| {});
    assert!(job.command(Command::new(&p.cli), 2).is_ok());
}

#[cfg(unix)]
#[test]
fn a_command_too_old_for_json_gives_a_useful_error() {
    let dir = tempfile::tempdir().unwrap();
    let p = fake(dir.path(), "echo 'unknown option --json'\nexit 2");
    let job = Job::new(p, Words::EN, Stop::default(), |_| {});
    assert!(job.doctor().unwrap_err().details.contains("unknown option"));
}

#[cfg(unix)]
#[test]
fn checking_the_existing_command_precedes_install_and_a_retry_resumes() {
    use std::cell::RefCell;
    let dir = tempfile::tempdir().unwrap();
    let p = fake(
        dir.path(),
        r#"case "$2" in
 doctor) echo '{"ready":true,"checks":[]}' ;;
 install) echo '[DOWNLOAD] Debian' ;;
 *) exit 2 ;;
esac"#,
    );
    let stop = Stop::default();
    let job = Job::new(p.clone(), Words::EN, stop.clone(), |event| {
        if matches!(event, Event::Step(2, _)) {
            stop.ask();
        }
    });
    assert!(job.install_service().is_err());
    let steps = RefCell::new(Vec::new());
    let retry = Job::new(p, Words::EN, Stop::default(), |event| {
        if let Event::Step(_, line) = event {
            steps.borrow_mut().push(line)
        }
    });
    retry.install_service().unwrap();
    assert_eq!(
        steps.borrow().as_slice(),
        [
            "Checking this computer",
            "Installing the service",
            "Downloading Debian"
        ]
    );
}

#[cfg(unix)]
#[test]
fn a_doctor_failure_does_not_continue_to_the_installer() {
    let dir = tempfile::tempdir().unwrap();
    let p = fake(
        dir.path(),
        r#"echo '{"ready":false,"checks":[{"id":"nested_virtualization","status":"fail","detail":"Unavailable","fix":"Use a supported computer."}]}'
exit 1"#,
    );
    let job = Job::new(p, Words::EN, Stop::default(), |event| {
        assert!(!matches!(event, Event::Step(2, _)));
    });
    let issue = job.install_service().unwrap_err();
    assert_eq!(issue.message, "Unavailable Use a supported computer.");
    assert_eq!(issue.row, 0);
}

#[test]
fn the_linux_service_requires_both_units_and_accepts_the_legacy_helper() {
    let root = tempfile::tempdir().unwrap();
    let units = root.path();
    assert!(!check::units_installed(units));
    fs::write(units.join("firecrab-api.service"), "").unwrap();
    assert!(!check::units_installed(units));
    fs::write(units.join("firecrab-net-helper.service"), "").unwrap();
    assert!(check::units_installed(units));
}

#[test]
fn known_wsl_fixes_are_localized_and_their_commands_are_in_the_preview() {
    for (command, row, label) in [
        (
            "wsl --install --no-distribution",
            "이 컴퓨터에 WSL이 없습니다.",
            "WSL 설치",
        ),
        ("wsl --update", "WSL 버전이 오래되었습니다.", "WSL 업데이트"),
    ] {
        let text = serde_json::json!({"ready":false,"checks":[{"id":"wsl_version","status":"fail","detail":"Check WSL","fix":command}]});
        let mut state = State::default();
        state.issue = diagnosis(&text.to_string(), Words::EN).err();
        let mut plan = Plan::sample();
        plan.version = Some("0.4.4".into());
        let v = plan.view(Words::KO, &state);
        assert_eq!(v.rows[0].text, row);
        assert_eq!(v.rows[1].text, "0.4.4");
        assert_eq!(v.fix, Some(label));
        assert_eq!(v.button, Some("다시 시도"));
        assert!(v.plain);
        assert!(v.commands.starts_with(command));
        assert!(v.commands.contains("firecrab"));
    }
}

#[test]
fn setup_shows_the_reason_above_powershell_diagnostics() {
    let issue = Issue::new(
        1,
        "Could not reach the server\nAt setup.ps1:21 char:1\n+ Invoke-WebRequest\n   ~~~~\n    + CategoryInfo : Network\n    + FullyQualifiedErrorId : WebException\n   ",
    );
    assert_eq!(issue.message, "Could not reach the server");
    assert!(issue.details.contains("WebException"));
}

#[test]
fn the_windows_installer_reports_one_reason_without_progress() {
    let script = include_str!("../../assets/install/install-cli.ps1");
    assert!(script.contains("$ProgressPreference = \"SilentlyContinue\""));
    assert!(script.contains("catch {"));
    let reason = script.rsplit_once("catch {").unwrap().1;
    assert!(!reason.contains("[Console]::Error.WriteLine"));
    assert!(reason.contains("[Text.Encoding]::UTF8.GetBytes("));
    assert!(reason.contains("[Console]::OpenStandardError()"));
    assert!(reason.contains(".Write(") && reason.contains(".Flush()"));
    assert!(script.contains("exit 1"));
}

#[cfg(unix)]
#[test]
fn a_policy_blocking_setup_is_explained_in_the_selected_language() {
    let dir = tempfile::tempdir().unwrap();
    let p = fake(
        dir.path(),
        "echo '    + FullyQualifiedErrorId : UnauthorizedAccess'\nexit 1",
    );
    for (words, reason) in [
        (
            Words::EN,
            "A policy of this computer does not allow the setup script.",
        ),
        (Words::KO, "이 컴퓨터의 정책이 설치 스크립트를 막았습니다."),
    ] {
        let job = Job::new(p.clone(), words, Stop::default(), |_| {});
        let issue = job.command(Command::new(&p.cli), 1).unwrap_err();
        assert_eq!(issue.message, reason);
        assert!(issue.details.contains("UnauthorizedAccess"));
    }
}

#[test]
fn the_linux_setup_copy_stays_in_the_app_folder() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(
        check::install_folder(temp.path(), true).as_deref(),
        Some(temp.path())
    );
}
