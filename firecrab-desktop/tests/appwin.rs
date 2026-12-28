#![cfg(feature = "window")]

use std::process::{Command, Stdio};

use fc_wire::{Failure, Report};

fn process() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_firecrab-desktop"));
    command
        .arg("--app-window")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

#[test]
fn bad_window_arguments_reach_neither_the_settings_nor_the_normal_command_line() {
    let output = process().arg("{invalid}").output().unwrap();
    assert!(output.stdout.is_empty());
    let reports = String::from_utf8(output.stderr).unwrap();
    assert!(!reports.contains("{invalid}"));
    assert!(matches!(
        Report::parse(&reports),
        Some(Report::Failed {
            why: Failure::Broken
        })
    ));
}

#[cfg(all(target_os = "macos", debug_assertions))]
#[test]
#[ignore = "opens one inactive preview window on a Mac desktop"]
fn the_first_window_keeps_its_size_even_at_the_maximum() {
    use fc_wire::{Args, Guest, Host, Size, VERSION};
    let args = Args {
        sandbox: "Example".into(),
        app: "Test".into(),
        key: "firecrab-test".into(),
        lang: "en".into(),
        terminal: false,
        icon: None,
        size: None,
    };
    let mut child = process()
        .arg(serde_json::to_string(&args).unwrap())
        .env("FC_WINDOW_PREVIEW", "1")
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    let mut guest = child.stdin.take().unwrap();
    for packet in [
        Guest::Hello { version: VERSION },
        Guest::Window {
            id: 4,
            title: "Test".into(),
            app: String::new(),
            parent: None,
            frame: false,
            min: Size::default(),
            max: Size { w: 512, h: 320 },
        },
        Guest::Show {
            id: 4,
            seq: 1,
            pw: 512,
            ph: 320,
            w: 512,
            h: 320,
        },
        Guest::Field {
            on: true,
            id: 4,
            rect: fc_wire::Rect {
                x: 16,
                y: 48,
                w: 1,
                h: 22,
            },
            secret: false,
        },
        Guest::Cursor {
            shape: "text".into(),
        },
        Guest::Field {
            on: true,
            id: 4,
            rect: Default::default(),
            secret: true,
        },
        Guest::Field {
            on: false,
            id: 4,
            rect: Default::default(),
            secret: false,
        },
        Guest::Gone { id: 4 },
        Guest::Ended {
            code: Some(0),
            lines: vec![],
        },
    ] {
        packet.write(&mut guest).unwrap();
    }
    drop(guest);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let mut input = &output.stdout[..];
    let mut seen = false;
    while !input.is_empty() {
        match Host::read(&mut input).unwrap() {
            Host::State { active, .. } => assert!(!active),
            Host::Seen { id: 4, seq: 1 } => seen = true,
            _ => {}
        }
    }
    assert!(seen);
    let text = String::from_utf8(output.stderr).unwrap();
    let reports: Vec<_> = text.lines().filter_map(Report::parse).collect();
    assert!(reports.contains(&Report::Shown));
    assert!(reports.contains(&Report::Size { w: 512, h: 320 }));
    assert!(matches!(
        reports.last(),
        Some(Report::Ended { code: Some(0), .. })
    ));
}
