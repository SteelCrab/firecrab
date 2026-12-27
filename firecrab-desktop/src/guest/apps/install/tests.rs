use super::*;
use crate::guest::apps::{Changes, Package};

fn package(name: &str) -> Package {
    Package {
        name: name.into(),
        version: "1".into(),
        bytes: None,
    }
}

#[test]
fn the_question_names_the_selected_program_and_never_folds_a_removal() {
    let plan = Plan {
        act: Act::Shelf {
            key: "calculator".into(),
            language: "ko".into(),
        },
        changes: Changes {
            packages: vec![package("gnome-calculator"), package("libmath")],
            goes: vec![package("old")],
            download: Some(90_000_000),
            disk: Some(397_000_000),
        },
        free: Some(11_000_000_000),
    };
    let shown = plan.question("dev", None, Words::KO).unwrap();
    assert_eq!(shown.title, "dev에 계산기를 설치할까요?");
    assert_eq!(
        shown.summary,
        "내려받기 90 MB · 디스크 397 MB 사용 · 여유 11 GB"
    );
    assert_eq!(shown.extra, ["libmath 1"]);
    assert_eq!(shown.gone, ["old 1"]);
    assert_eq!(shown.button, "설치");
    let en = plan.question("dev", None, Words::EN).unwrap();
    assert!(en.title.contains("Calculator") && !en.title.contains("calculator"));
    assert!(en.short.is_none());
}

#[test]
fn updates_and_removals_use_the_desktop_name_and_the_right_button() {
    for (act, label) in [
        (Act::Update(Some("calc".into())), "Update"),
        (Act::Remove("calc".into()), "Remove"),
    ] {
        let p = Plan {
            act,
            changes: Changes::default(),
            free: None,
        };
        let view = p.question("lab", Some("Calculator"), Words::EN).unwrap();
        assert!(view.title.contains("Calculator") && view.title.contains("lab"));
        assert_eq!(view.button, label);
    }
}

#[test]
#[cfg(unix)]
fn only_numbers_leave_the_package_log() {
    let lines = include_str!("apt.txt");
    for (input, expected) in [
        (
            lines.lines().take(2).collect::<Vec<_>>().join("\n"),
            "274500 0 0 0",
        ),
        (lines.to_string(), "274500 2 2 0"),
        (
            include_str!("../../../../tests/data/apk2.txt").to_string(),
            "0 0 1 2",
        ),
        (
            include_str!("../../../../tests/data/apk3.txt").to_string(),
            "0 0 1 2",
        ),
        (
            "  Installing : draw-1.0 1/3\ninstalling draw...\n(1/1) Installing: draw-1".into(),
            "0 0 3 0",
        ),
        ("Removing draw (1) ...\n".into(), "0 0 0 1"),
        ("removing draw...\n:: Running post-transaction hooks...\n(1/2) Updating icon theme caches...\n(2/2) Installing custom icons...\n".into(),"0 0 0 1"),
        (
            "[ 1/11] Installing draw-1.0\n( 2/11) Installing: libdraw-1.0".into(),
            "0 0 2 0",
        ),
        (
            include_str!("../../../../tests/data/dnf4.txt").to_owned(),
            "0 0 0 0",
        ),
        (
            include_str!("../../../../tests/data/dnf5.txt").to_owned(),
            "0 0 0 0",
        ),
        (
            include_str!("../../../../tests/data/pacman.txt").to_owned(),
            "0 0 0 0",
        ),
        (
            include_str!("../../../../tests/data/zypper.txt").to_owned(),
            "0 0 0 0",
        ),
    ] {
        use std::{
            io::Write,
            process::{Command, Stdio},
        };
        let mut child = Command::new("awk")
            .arg(include_str!("progress.awk"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        assert_eq!(String::from_utf8(out.stdout).unwrap().trim(), expected);
    }
}

#[test]
fn removing_a_program_never_says_installing_after_a_hook() {
    let p = Plan {
        act: Act::Remove("draw".into()),
        changes: Changes {
            goes: vec![package("draw")],
            ..Changes::default()
        },
        free: None,
    };
    let t = Tracker::for_plan(&p, || {}).unwrap();
    t.record("0 0 1 1").unwrap();
    assert_eq!(t.line(Words::KO).text, "제거하는 중 1 / 1");
}

#[test]
fn progress_uses_each_approved_total_and_never_invents_one() {
    let mut p = Plan {
        act: Act::Install("draw".into()),
        changes: Changes {
            download: Some(90_000_000),
            packages: vec![package("draw"); 95],
            ..Changes::default()
        },
        free: None,
    };
    let t = Tracker::for_plan(&p, || {}).unwrap();
    t.record("45000000 0 0 0").unwrap();
    assert_eq!(t.line(Words::KO).text, "내려받는 중 45 / 90 MB");
    assert_eq!(t.line(Words::KO).fraction, Some(0.5));
    t.record("90000000 47 40 0").unwrap();
    assert_eq!(t.line(Words::KO).text, "설치하는 중 40 / 95");
    p.changes.download = None;
    let t = Tracker::for_plan(&p, || {}).unwrap();
    t.record("40000000 0 0 0").unwrap();
    assert!(t.line(Words::EN).fraction.is_none());
    assert!(t.record("40 unexpected").is_err());
}

#[test]
fn a_small_download_keeps_the_same_total_as_the_question() {
    let plan = Plan {
        act: Act::Install("galculator".into()),
        changes: Changes {
            download: Some(5_219_100),
            ..Default::default()
        },
        free: None,
    };
    let tracker = Tracker::for_plan(&plan, || {}).unwrap();
    assert!(
        plan.question("dev", None, Words::EN)
            .unwrap()
            .summary
            .contains("5.2 MB")
    );
    tracker.record("1200000 0 0 0").unwrap();
    assert_eq!(tracker.line(Words::EN).text, "Downloading 1.2 / 5.2 MB");
}

#[test]
fn closing_unpinning_and_repairing_do_not_start_an_install_counter() {
    for act in [
        Act::Close("a".into()),
        Act::Launcher {
            id: "a".into(),
            put: false,
        },
        Act::Repair,
    ] {
        let plan = Plan {
            act,
            changes: Changes::default(),
            free: None,
        };
        assert!(Tracker::for_plan(&plan, || {}).is_none());
    }
}

#[test]
fn updating_a_group_and_preparing_windows_do_not_count_libraries_as_programs() {
    let mut p = Plan {
        act: Act::Update(None),
        changes: Changes {
            packages: vec![package("lib"); 3],
            ..Default::default()
        },
        free: None,
    };
    for (w, title, more, button) in [
        (
            Words::EN,
            "Apply 3 updates in dev?",
            "3 more items get updated",
            "Update",
        ),
        (
            Words::KO,
            "dev에 업데이트 3개를 적용할까요?",
            "함께 업데이트되는 항목 3개",
            "업데이트",
        ),
    ] {
        let q = p.question("dev", None, w).unwrap();
        assert_eq!(q.title, title);
        assert_eq!(q.more, more);
        assert_eq!(q.button, button);
    }
    p.act = Act::PrepareWindows;
    assert_eq!(
        p.question("dev", None, Words::KO).unwrap().title,
        "dev에 창을 보여 주는 구성 요소를 설치할까요?"
    );
    assert_eq!(
        p.question("dev", None, Words::EN).unwrap().title,
        "Install the parts that show windows in dev?"
    );
}

#[test]
fn the_install_question_and_progress_use_the_same_units_as_the_rest_of_the_app() {
    for w in [Words::EN, Words::KO] {
        for n in [1, 1000, 1000000, 1500000000] {
            let (key, scale) = unit(n);
            assert_eq!(size(w, n), w.amount(key, &amount(n, scale)));
        }
    }
}
