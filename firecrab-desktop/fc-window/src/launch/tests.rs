use super::*;

#[test]
fn runtime_files_created_by_toolkits_do_not_leave_a_session_behind() {
    let path = std::env::temp_dir().join(format!("fc-window-{}-runtime", std::process::id()));
    fs::create_dir(&path).unwrap();
    fs::create_dir(path.join("dconf")).unwrap();
    fs::write(path.join("dconf/user"), b"").unwrap();
    drop(Runtime(path.clone()));
    let removed = !path.exists();
    if !removed {
        fs::remove_dir_all(path).unwrap();
    }
    assert!(removed);
}

#[test]
fn twenty_lines_of_control_characters_fit_in_ended() {
    let mut lines = Lines::default();
    for _ in 0..20 {
        lines.append(&[1; 800]);
        lines.append(b"\n");
    }
    Guest::Ended {
        code: None,
        lines: lines.last.into(),
    }
    .write(io::sink())
    .unwrap();
}

#[test]
fn an_unbroken_line_does_not_hide_the_next_error() {
    let mut lines = Lines::default();
    lines.append(&[b'\n'; 25]);
    for _ in 0..100 {
        lines.append("그림".repeat(100).as_bytes());
    }
    lines.append(b"\nlast\n");
    assert_eq!(lines.last.len(), 20);
    assert_eq!(lines.last[18], "그림".repeat(400));
    assert_eq!(lines.last[19], "last");
}

#[test]
fn an_account_can_remove_its_session_after_an_upgrade() {
    let base = std::env::temp_dir().join(format!("fc-window-{}-upgrade", std::process::id()));
    let _cleanup = Runtime(base.clone());
    fs::create_dir(&base).unwrap();
    let path = base.join("apps");
    fs::DirBuilder::new().mode(0o711).create(&path).unwrap();
    fs::create_dir(path.join("running")).unwrap();
    sessions(&path).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, 0o1733);
    assert!(path.join("running").is_dir());
    let link = base.join("link");
    std::os::unix::fs::symlink(&path, &link).unwrap();
    assert!(sessions(&link).is_err());
}
