use super::*;
use std::os::unix::fs::FileTypeExt;
use std::sync::OnceLock;
use std::time::SystemTime;

impl Access {
    pub(super) fn restart(&self, vm: &Place, ssh: Command) {
        let boot = SystemTime::now();
        if !valid_id(&vm.id) {
            return;
        }
        let dir = self.root.join(&vm.id);
        let mut pending = self.restarting.lock().unwrap_or_else(|e| e.into_inner());
        pending.retain(|_, done| done.get().is_none());
        if pending.contains_key(&vm.id) {
            return;
        }
        let done = Arc::new(OnceLock::new());
        pending.insert(vm.id.clone(), done.clone());
        std::thread::spawn(move || {
            close(&dir, ssh, boot);
            let _ = done.set(());
        });
    }

    pub(super) fn wait_for_master(&self, vm: &Place) {
        let done = self
            .restarting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&vm.id)
            .cloned();
        if let Some(done) = done {
            done.wait();
        }
    }
}

fn close(dir: &Path, ssh: Command, boot: SystemTime) {
    if !dir.is_dir() || private_dir(dir).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let deadline = Instant::now() + Duration::from_secs(2);
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let old_socket = || {
            entry.metadata().is_ok_and(|m| {
                m.file_type().is_socket() && m.modified().is_ok_and(|time| time <= boot)
            })
        };
        if !name
            .strip_prefix("c-")
            .is_some_and(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            || !old_socket()
        {
            continue;
        }
        let time = deadline.saturating_duration_since(Instant::now());
        if !time.is_zero() {
            let mut cmd = Command::new(ssh.get_program());
            cmd.args(ssh.get_args()).current_dir(dir).args([
                "-F",
                "none",
                "-S",
                &format!("./{name}"),
                "-O",
                "exit",
                "localhost",
            ]);
            let _ = collect(
                &mut cmd,
                "",
                Limit {
                    time,
                    bytes: 4096,
                    ..Limit::READ
                },
                true,
            );
        }
        if old_socket() {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
#[test]
fn a_newer_master_survives_delayed_cleanup() {
    use std::os::unix::net::UnixListener;
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("c-0123456789abcdef0123456789abcdef");
    let _listener = UnixListener::bind(dir.path().join("s")).unwrap();
    fs::rename(dir.path().join("s"), &socket).unwrap();
    close(
        dir.path(),
        Command::new(dir.path().join("missing")),
        std::time::UNIX_EPOCH,
    );
    assert!(socket.exists());
}
