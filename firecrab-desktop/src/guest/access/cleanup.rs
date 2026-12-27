use super::*;
use std::os::unix::net::UnixListener;

#[test]
fn a_restart_closes_and_removes_only_the_old_master_socket() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("one");
    fs::create_dir(&path).unwrap();
    let socket = "c-0123456789abcdef0123456789abcdef";
    let other = path.join("other");
    let _listener = UnixListener::bind(dir.path().join("s")).unwrap();
    fs::rename(dir.path().join("s"), path.join(socket)).unwrap();
    fs::write(&other, "keep").unwrap();
    let access = Access::at(dir.path(), "http://127.0.0.1:5523").unwrap();
    let vm = Place {
        id: "one".into(),
        on: true,
        ..Place::default()
    };
    let mut ssh = Command::new("sh");
    ssh.args(["-c", r#"printf '%s\n' "$@" > arguments"#, "ssh"]);
    access.restart(&vm, ssh);
    access.wait_for_master(&vm);
    assert!(!path.join(socket).exists());
    assert!(other.exists());
    let argv = fs::read_to_string(path.join("arguments")).unwrap();
    assert!(argv.contains("-O\nexit\n"));
    assert!(argv.contains(&format!("./{socket}\n")));
}

#[test]
fn signal_cleanup_ends_every_open_forward() {
    const CHILD: &str = "FC_TEST_CLOSE_FORWARDS";
    if std::env::var_os(CHILD).is_none() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "guest::access::cleanup::signal_cleanup_ends_every_open_forward",
            ])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let forwards: Vec<_> = (0..2)
        .map(|_| {
            let mut cmd = Command::new("sh");
            cmd.args(["-c", "echo ready; read -r wait"]);
            open_forward(
                cmd,
                port_for([0], |_| true).unwrap(),
                Instant::now() + Limit::READ.time,
                "ready",
            )
            .unwrap()
        })
        .collect();
    assert!(forwards.iter().all(Forward::alive));
    end_all_forwards();
    assert!(forwards.iter().all(|f| !f.alive()));
}
