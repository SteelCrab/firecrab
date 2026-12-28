use super::*;

#[test]
fn a_tight_sandbox_can_still_set_up_the_screen() {
    let state = Shared::default();
    let proof = "a".repeat(64);
    let need = outcome(&format!("packages 1234567 76000001 1 {proof}"), &state).unwrap();
    assert!(matches!(
        need,
        Need::Tight(Sizes {
            download: 1234567,
            disk: 76000001
        })
    ));
    let ko = need.message(Words::KO).unwrap();
    let en = need.message(Words::EN).unwrap();
    assert!(ko.contains("2MB") && ko.contains("77MB") && ko.contains("느릴"));
    assert!(en.contains("2 MB") && en.contains("77 MB") && en.contains("slow"));
    assert!(matches!(outcome("memory", &state), Ok(Need::Memory)));
    assert!(matches!(
        outcome("disk 6000000 123", &state),
        Ok(Need::Space { .. })
    ));
    assert!(outcome("packages 1 2 0 invalid", &state).is_err());
    assert!(outcome("packages 18446744073709551616 2 0 invalid", &state).is_err());
}

#[cfg(unix)]
mod shell {
    use super::*;
    use std::{fs, process::Command};

    #[test]
    fn the_shared_job_has_a_complete_script_and_a_guard_before_the_first_change() {
        for family in ["ubuntu", "apt", "apk", "dnf", "dnf5", "pacman", "zypper"] {
            let body = job("screen-example", family, "ko", "scan", "none");
            assert!(!body.contains("@run@") && !body.contains("@ledger@"));
            assert!(body.contains("setsid sh") && body.contains("firecrab_init_restore || rc=1"));
            let syntax = Command::new("sh")
                .args(["-n", "-c", &elevated(&body)])
                .status()
                .unwrap();
            assert!(syntax.success());
            let inner = body
                .split_once("<<'FIRECRAB_TASK'\n")
                .unwrap()
                .1
                .split_once("\nFIRECRAB_TASK")
                .unwrap()
                .0;
            assert!(
                Command::new("sh")
                    .args(["-n", "-c", inner])
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }

    #[test]
    fn each_package_manager_can_pause_resume_and_remove_only_its_own_packages() {
        for (family, browser, font) in [
            ("apt", "firefox-esr", "fonts-nanum"),
            ("ubuntu", "firefox/mozilla", "fonts-nanum"),
            ("dnf", "firefox", "naver-nanum-gothic-fonts"),
            ("dnf5", "firefox", "naver-nanum-gothic-fonts"),
            ("apk", "firefox", "font-noto-cjk"),
            ("pacman", "firefox", "noto-fonts-cjk"),
            ("zypper", "MozillaFirefox", "nanum-fonts"),
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().canonicalize().unwrap();
            for name in [
                "apt-get",
                "apt-cache",
                "dpkg-divert",
                "dpkg-query",
                "dpkg",
                "rpm",
                "dnf",
                "dnf5",
                "zypper",
                "apk",
                "pacman",
                "df",
                "fc-cache",
            ] {
                let file = root.join(name);
                crate::program::write_program(&file, include_str!("fake.sh"));
            }
            let guard = INIT
                .replace("/etc/firecrab/busybox", "/bin/sh")
                .replace("/usr/sbin/init", "$root/alternate")
                .replace("/sbin/init", "$root/init");
            let code = SETUP
                .replace("@ledger@", LEDGER)
                .replace("/etc/apt/preferences.d/firecrab-screen", "$root/pin")
                .replace("/etc/apt/keyrings", "$root/keys")
                .replace("/run/fc-screen", "$root/runtime")
                .replace("/usr/local/lib/firecrab", "$root/lib")
                .replace("/proc/[0-9]*/exe", "$root/proc/*/exe")
                .replace("/proc/sys/kernel/random/boot_id", "$root/boot")
                .replace("/etc/apk/world", "$root/installed")
                .replace("/proc/meminfo", "\"$root/memory\"")
                .replace("/etc/apt/sources.list.d", "$root/sources")
                .replace("/etc/apt/sources.list", "$root/list")
                .replace("$root/pacman/preview", "$root/db/preview")
                .replace("/var/lib/fc-screen", "$root/home")
                .replace("/var/lib/pacman/local", "$root/local");
            let script = format!("{guard}\n{code}\n{}", include_str!("steps.sh"));
            let status = Command::new("sh")
                .args(["-c", &script, "sh", family, browser, font])
                .env("root", &root)
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                status.status.success(),
                "{family} {:?} {} {}",
                status.status.code(),
                String::from_utf8_lossy(&status.stderr),
                fs::read_to_string(root.join("actions")).unwrap_or_default()
            );
        }
    }
}

#[cfg(unix)]
#[test]
fn completion_during_a_status_check_is_not_a_disconnect() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(root.path().join("jobs/one")).unwrap();
    let body = format!(
        "alive() {{ echo 'ready 0' > outcome; echo 0 > result; return 1; }}\n{}",
        STATUS.replace("@id@", "one").replace("@stop@", "no")
    );
    let output = std::process::Command::new("sh")
        .args(["-c", &body])
        .env("root", root.path())
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"ready 0\n");
}

#[cfg(unix)]
#[path = "review.rs"]
mod review;

#[test]
fn setup_advice_does_not_claim_a_size_before_the_preview() {
    for words in [Words::EN, Words::KO] {
        let shared = Shared::default();
        let need = outcome("packages", &shared).unwrap();
        assert!(!need.message(words).unwrap().contains("MB"));
        assert!(matches!(outcome("repair", &shared), Ok(Need::Repair)));
        assert!(matches!(
            outcome("unsupported init", &shared),
            Ok(Need::Init)
        ));
    }
}

#[test]
fn a_package_error_cannot_overwrite_the_surrounding_text() {
    assert_eq!(
        diagnostic("error\nfailed\u{202e}\r\n<x>").as_deref(),
        Some("failed‹x›")
    );
}

#[test]
fn the_screen_lists_only_the_scanned_packages_and_keeps_its_disk_reserve() {
    let state = Shared::default();
    let proof = "a".repeat(64);
    let need=outcome(&format!("packages 90000000 397000000 0 {proof}\nitems 1000000000 90000000 397000000\nsway\nfirefox"),&state).unwrap();
    assert!(matches!(need, Need::Packages(_)));
    let review = state
        .lock()
        .review
        .as_ref()
        .unwrap()
        .question("dev", Words::EN);
    assert_eq!(review.extra, ["sway", "firefox"]);
    assert!(review.short.is_none());
    let small = Shared::default();
    outcome(
        "disk 397000000 840000000\nitems 840000000 90000000 397000000\nsway",
        &small,
    )
    .unwrap();
    assert!(
        small
            .lock()
            .review
            .as_ref()
            .unwrap()
            .question("dev", Words::EN)
            .short
            .unwrap()
            .contains("57 MB")
    );
    assert!(outcome("disk 1 0\nitems 0 0 1\nbad name", &Shared::default()).is_err());
}

#[test]
fn the_screen_install_question_discloses_the_mozilla_source_with_the_packages() {
    let mut screens = super::super::Screens::sample();
    screens.view("1");
    let shared = &screens.sandboxes.get("1").unwrap().shared;
    let proof = "b".repeat(64);
    let answer = format!(
        "packages 90000000 397000000 0 {proof} mozilla\nitems 1000000000 90000000 397000000\nfirefox"
    );
    outcome(&answer, shared).unwrap();
    let review = screens.review("1", "dev").unwrap();
    assert_eq!(review.extra, ["firefox"]);
    assert_eq!(
        review.summary.lines().last(),
        Some(Words::EN.t("screen.mozilla"))
    );
}

#[cfg(all(unix, fc_screen))]
fn running_helper() -> impl Host {
    use crate::ai::{Preset, Rights};
    use std::process::{Child, Command, Stdio};
    struct Running;
    impl Host for Running {
        fn open(&self, _: &str, line: &str) -> io::Result<Child> {
            let reply = if line.starts_with("uname -m") {
                use sha2::{Digest, Sha256};
                let bytes = include_bytes!(env!("FC_SCREEN_AARCH64"));
                format!("aarch64\n{:x}", Sha256::digest(bytes))
            } else if line.contains("setsid sh") {
                "started".into()
            } else if line.contains("if working; then exit 0") {
                "ubuntu".into()
            } else if line.contains("cat outcome") {
                "removed 2".into()
            } else if line.contains("fc-screen check") {
                r#"{"running":true}"#.into()
            } else if line.contains("screen_probe") {
                "ready 0".into()
            } else {
                return Err(bad());
            };
            Command::new("sh")
                .args(["-c", "echo \"$1\"", "sh", &reply])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            Preset::All.rights()
        }
        fn save_rights(&self, _: &str, _: Rights) {}
    }
    Running
}

#[cfg(all(unix, fc_screen))]
#[test]
fn a_running_helper_is_recognized_without_starting_a_new_desktop() {
    let mut screens = crate::ai::screen::Screens::with_pending_check("dev");
    let shared = screens.sandboxes["dev"].shared.clone();
    assert!(
        !run(
            &running_helper(),
            "dev",
            &shared,
            Words::EN,
            Task::Check,
            None
        )
        .unwrap()
    );
    assert!(!matches!(screens.view("dev"), View::Off));
}

#[cfg(all(unix, fc_screen))]
#[test]
fn removing_the_screen_immediately_offers_a_new_size_check() {
    let mut screens = crate::ai::screen::Screens::with_pending_check("dev");
    let shared = screens.sandboxes["dev"].shared.clone();
    shared.lock().installed = true;
    assert!(
        !run(
            &running_helper(),
            "dev",
            &shared,
            Words::EN,
            Task::Remove,
            None
        )
        .unwrap()
    );
    assert!(!screens.installed("dev"));
    assert_eq!(
        screens.kept("dev", Words::EN),
        Some(Words::EN.count("screen.kept", 2))
    );
    assert!(matches!(
        screens.view("dev"),
        View::Missing(Need::Packages(_))
    ));
    assert!(!screens.has_preview("dev"));
}

#[test]
fn the_question_explains_a_shortage_caused_by_reserved_space() {
    for (free, reserve) in [(840000000, true), (300000000, false), (900000000, false)] {
        let view = Review::read(&format!("items {free} 90000000 397000000\nsway")).unwrap();
        assert_eq!(
            view.question("dev", Words::EN)
                .summary
                .contains("500 MB stays free"),
            reserve
        );
        assert_eq!(
            view.question("dev", Words::KO)
                .summary
                .contains("500 MB는 비워 둠"),
            reserve
        );
    }
}

#[test]
fn an_edited_source_names_the_file_before_the_install_question() {
    let state = Shared::default();
    let file = "/etc/apt/sources.list.d/firecrab-browser.sources";
    let need = outcome(&format!("changed {file}"), &state).unwrap();
    for words in [Words::EN, Words::KO] {
        assert!(need.message(words).unwrap().contains(file));
    }
    assert!(outcome("changed /other", &state).is_err());
}

#[test]
fn a_receipt_without_the_helper_still_offers_removal() {
    let mut screens = super::super::Screens::sample();
    screens.view("dev");
    let shared = &screens.sandboxes["dev"].shared;
    shared.set(View::Failed("screen.failed"));
    assert!(!screens.installed("dev"));
    assert_eq!(with_receipts("receipts\nstep fonts", shared), "step fonts");
    assert_eq!(with_receipts("error", shared), "error");
    assert!(!screens.installed("dev"));
    assert_eq!(with_receipts("receipts\nerror", shared), "error");
    assert!(screens.installed("dev"));
}

#[cfg(all(unix, fc_screen))]
#[test]
fn only_a_previously_approved_helper_updates_without_a_package_question() {
    use crate::ai::{Preset, Rights};
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, Ordering};

    struct Upgrade {
        probe: &'static str,
        status: &'static str,
        copied: AtomicBool,
    }
    impl Host for Upgrade {
        fn open(&self, _: &str, line: &str) -> io::Result<Child> {
            let reply = if line.starts_with("uname -m") {
                format!("aarch64\n{}  fc-screen", "0".repeat(64))
            } else if line.contains("fc-screen check") {
                self.status.into()
            } else if line.contains("screen_probe") {
                self.probe.into()
            } else if line.contains("echo installed") {
                self.copied.store(true, Ordering::Relaxed);
                "installed".into()
            } else if line.contains("/dev/shm") {
                String::new()
            } else {
                return Err(bad());
            };
            Command::new("sh")
                .args(["-c", "cat >/dev/null; echo \"$1\"", "sh", &reply])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
        }
        fn on(&self, _: &str) -> bool {
            true
        }
        fn rights(&self, _: &str) -> Rights {
            Preset::All.rights()
        }
        fn save_rights(&self, _: &str, _: Rights) {}
    }

    for (probe, status, ready, copied) in [
        ("receipts\nready 0", "{}", true, true),
        (
            "receipts\nready 0",
            r#"{"running":true,"version":"0.1.0","server":{"holder":"nobody","mine":false}}"#,
            true,
            true,
        ),
        ("receipts\npackages", "{}", false, false),
        ("ready 0", "{}", false, false),
        (
            "receipts\nready 0",
            r#"{"running":true,"version":"0.1.0","server":{"holder":"person","mine":true}}"#,
            true,
            false,
        ),
        (
            "receipts\nready 0",
            r#"{"running":true,"server":{"holder":"agent"}}"#,
            true,
            false,
        ),
    ] {
        let host = Upgrade {
            probe,
            status,
            copied: AtomicBool::new(false),
        };
        let shared = Shared::default();
        assert!(!run(&host, "dev", &shared, Words::EN, Task::Check, None).unwrap());
        assert_eq!(matches!(shared.lock().view, View::Off), ready);
        assert!(!host.copied.load(Ordering::Relaxed));
        assert_eq!(
            run(&host, "dev", &shared, Words::EN, Task::Start, None).unwrap(),
            ready
        );
        assert_eq!(host.copied.load(Ordering::Relaxed), copied);
    }
}
