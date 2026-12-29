//! Exercise the real askpass helper twice on the same input pipe.
#![cfg(unix)]

use std::io::{Read, Write};
use std::process::{Command, Stdio};

#[test]
fn a_passphrase_on_standard_input_creates_an_encrypted_key_and_leaves_it_off() {
    let home = tempfile::tempdir().unwrap();
    let manager = home.path().join("manager");
    let runtime = manager.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("resource-controller-id.json"), "{").unwrap();
    let (mut reader, mut writer) = std::io::pipe().unwrap();
    let answer = zeroize::Zeroizing::new(uuid::Uuid::new_v4().to_string());
    writeln!(writer, "{}", answer.as_str()).unwrap();
    writeln!(writer, "unread").unwrap();
    drop(writer);
    let child = Command::new(env!("CARGO_BIN_EXE_firecrab"))
        .args([
            "ssh-key",
            "new",
            "Work laptop",
            "--passphrase-stdin",
            "--json",
        ])
        .env("HOME", home.path())
        .env("CFFIXED_USER_HOME", home.path())
        .env("FIRECRAB_MICROMANAGER_HOME", manager)
        .env_remove("SSH_AUTH_SOCK")
        .stdin(reader.try_clone().unwrap())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.wait_with_output().unwrap();
    let mut rest = String::new();
    reader.read_to_string(&mut rest).unwrap();
    assert!(
        rest == "unread\n",
        "the CLI buffered input past the passphrase"
    );
    assert!(out.status.success());
    for stream in [&out.stdout, &out.stderr] {
        assert!(!String::from_utf8_lossy(stream).contains(answer.as_str()));
    }
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["keys"][0]["on"], false);
    assert_eq!(data["keys"][0]["name"], "Work laptop");
    let private = home.path().join(".ssh/Work-laptop");
    assert!(private.is_file());
    assert!(
        !Command::new("ssh-keygen")
            .args(["-y", "-P", "", "-f"])
            .arg(private)
            .stdin(Stdio::null())
            .output()
            .unwrap()
            .status
            .success()
    );
}

#[test]
fn the_default_name_skips_existing_labels_but_an_explicit_duplicate_fails() {
    let home = tempfile::tempdir().unwrap();
    let manager = home.path().join("manager");
    let runtime = manager.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    std::fs::write(runtime.join("resource-controller-id.json"), "{").unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_firecrab"))
            .args(["ssh-key", "--json"])
            .args(args)
            .env("HOME", home.path())
            .env("CFFIXED_USER_HOME", home.path())
            .env("FIRECRAB_MICROMANAGER_HOME", &manager)
            .env_remove("SSH_AUTH_SOCK")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap()
    };
    let first = run(&["new"]);
    assert_eq!(first["keys"][0]["name"], "firecrab");
    assert_eq!(run(&["new", "firecrab"])["error"], "duplicate");
    let next = run(&["new"]);
    assert!(
        next["keys"]
            .as_array()
            .is_some_and(|keys| keys.iter().any(|k| k["name"] == "firecrab-2"))
    );
    let path = home.path().join(".ssh/firecrab");
    let data = run(&["add", path.to_str().unwrap()]);
    assert_eq!(data["id"], first["id"]);
    assert_eq!(data["already_listed"], true);
}
