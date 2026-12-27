use super::*;
use std::os::unix::fs::PermissionsExt;

const HOST_KEY: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA+fixture/key= comment";
const OPERATOR_KEY: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\nfixture-only\n";

fn address() -> IpAddr {
    "192.0.2.10".parse().unwrap()
}

/// A Target whose ssh is a script that saves its arguments, then runs `body`.
fn fake(root: &Path, body: &str) -> Target {
    let program = root.join("ssh");
    fs::write(
        &program,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n{body}\n",
            quote(&root.join("arguments").to_string_lossy())
        ),
    )
    .unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700)).unwrap();
    Target::fixture(root.to_path_buf(), Uuid::new_v4(), address(), program)
}

fn args(target: &Target, link: Link) -> Vec<String> {
    target
        .ssh(link)
        .get_args()
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
}

/// A managed home where `Target::open` can build its proxies on this host. The
/// control socket check refuses a home under a symlink such as macOS's `/var`.
fn managed_home() -> (tempfile::TempDir, PathBuf) {
    let root = tempfile::tempdir().unwrap();
    let home = root.path().canonicalize().unwrap();
    fs::create_dir_all(home.join("runtime")).unwrap();
    fs::write(home.join("runtime/manager-ready"), "ip=192.0.2.1\n").unwrap();
    (root, home)
}

/// `Target::open` on macOS makes the control socket folder outside the home.
fn forget(home: &Path) {
    #[cfg(target_os = "macos")]
    if let Some(directory) = super::super::macos::ssh::control_directory(
        &home.join("runtime"),
        &super::super::runtime::Ssh::default(),
    ) {
        let _ = fs::remove_dir(directory);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = home;
}

#[test]
fn the_exit_code_and_both_outputs_come_back() {
    let root = tempfile::tempdir().unwrap();
    let target = fake(root.path(), "echo out; echo err >&2; exit 7");
    let o = target
        .run("root", "true", None, Duration::from_secs(5), 65536)
        .unwrap();
    assert_eq!(
        (o.code, &o.stdout[..], &o.stderr[..]),
        (Some(7), &b"out\n"[..], &b"err\n"[..])
    );
    let arguments = fs::read_to_string(root.path().join("arguments")).unwrap();
    assert!(
        arguments.ends_with("ClearAllForwardings=yes\nroot@192.0.2.10\ntrue\n"),
        "{arguments}"
    );
}

#[test]
fn input_reaches_the_remote_command_and_output_is_kept_to_its_capacity() {
    let root = tempfile::tempdir().unwrap();
    let target = fake(root.path(), "cat");
    let o = target
        .run(
            "root",
            "cat",
            Some(b"0123456789"),
            Duration::from_secs(5),
            4,
        )
        .unwrap();
    assert_eq!((o.code, &o.stdout[..]), (Some(0), &b"0123"[..]));
}

#[test]
fn a_command_that_runs_too_long_is_ended() {
    let root = tempfile::tempdir().unwrap();
    let target = fake(root.path(), "exec sleep 30");
    let started = Instant::now();
    let error = target
        .run("root", "true", None, Duration::from_millis(100), 65536)
        .err()
        .expect("the command must not finish");
    assert!(started.elapsed() < Duration::from_secs(3));
    assert!(error.to_string().contains("timed out"), "{error}");
}

#[test]
fn a_session_waits_longer_for_a_sleeping_link_than_a_job() {
    let root = tempfile::tempdir().unwrap();
    let target = fake(root.path(), "");
    let job = args(&target, Link::Job);
    let session = args(&target, Link::Session);
    assert!(job.contains(&"ServerAliveInterval=5".into()));
    assert!(job.contains(&"ServerAliveCountMax=2".into()));
    assert!(job.contains(&"-T".into()));
    assert!(
        session.contains(&"ServerAliveInterval=15".into())
            && session.contains(&"ServerAliveCountMax=4".into())
    );
    assert!(!session.contains(&"-T".into()));
    assert_eq!(target.login("dev"), "dev@192.0.2.10");
}

#[test]
fn keys_are_private_files_and_the_host_key_is_pinned() {
    let (_root, home) = managed_home();
    let id = Uuid::new_v4();
    let target = Target::open(&home, id, address(), HOST_KEY, OPERATOR_KEY);
    forget(&home);
    let target = target.unwrap();
    let directory = home.join("runtime/agents/microvms").join(id.to_string());
    assert_eq!(target.directory, directory);
    for (name, content) in [
        ("operator-key", OPERATOR_KEY.to_owned()),
        (
            "known_hosts",
            format!("firecrab-microvm-{id} ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIA+fixture/key=\n"),
        ),
    ] {
        let path = directory.join(name);
        assert_eq!(fs::read_to_string(&path).unwrap(), content);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    for link in [Link::Job, Link::Session] {
        let args = args(&target, link);
        for required in [
            "StrictHostKeyChecking=yes",
            "IdentitiesOnly=yes",
            "IdentityAgent=none",
            "ForwardAgent=no",
        ] {
            assert!(args.contains(&required.into()), "{required}");
        }
        assert_eq!(args[..2], ["-F", "none"]);
        assert!(args.contains(&format!("HostKeyAlias=firecrab-microvm-{id}")));
        assert!(args.contains(&format!(
            "UserKnownHostsFile=\"{}\"",
            directory.join("known_hosts").display()
        )));
        assert_eq!(
            args[args.len() - 2..],
            [
                "-i".to_owned(),
                directory.join("operator-key").display().to_string()
            ]
        );
    }
}

#[test]
fn anything_but_an_ed25519_host_key_and_an_openssh_private_key_is_refused() {
    let large = format!("{OPERATOR_KEY}{}", "a".repeat(16384));
    for (host_key, operator_key, expected) in [
        (
            "ssh-rsa AAAAB3NzaC1yc2E=",
            OPERATOR_KEY,
            "pinned SSH host key",
        ),
        ("ssh-ed25519", OPERATOR_KEY, "pinned SSH host key"),
        ("ssh-ed25519 AAAA;rm", OPERATOR_KEY, "pinned SSH host key"),
        ("", OPERATOR_KEY, "pinned SSH host key"),
        (
            HOST_KEY,
            "-----BEGIN RSA PRIVATE KEY-----\n",
            "Invalid MicroVM operator key",
        ),
        (HOST_KEY, &large, "Invalid MicroVM operator key"),
    ] {
        let (_root, home) = managed_home();
        let id = Uuid::new_v4();
        let error = Target::open(&home, id, address(), host_key, operator_key)
            .err()
            .expect(host_key)
            .to_string();
        forget(&home);
        assert!(error.contains(expected), "{host_key}: {error}");
        let directory = home.join("runtime/agents/microvms").join(id.to_string());
        assert!(!directory.join("operator-key").exists());
        assert!(!directory.join("known_hosts").exists());
    }
}

#[test]
fn ssh_files_are_private_and_symlinks_cannot_overwrite_other_files() {
    use std::os::unix::fs::symlink;
    let root = tempfile::tempdir().unwrap();
    let key = root.path().join("key");
    private_write(&key, b"private-key").unwrap();
    fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
    private_write(&key, b"private-key").unwrap();
    assert_eq!(
        fs::metadata(&key).unwrap().permissions().mode() & 0o777,
        0o600
    );
    private_write(&key, b"replacement-key").unwrap();
    assert_eq!(fs::read(&key).unwrap(), b"replacement-key");
    let alias = root.path().join("symlink-key");
    symlink(&key, &alias).unwrap();
    assert!(private_write(&alias, b"overwritten").is_err());
    assert_eq!(fs::read(&key).unwrap(), b"replacement-key");
}

#[test]
fn quoted_text_arrives_unchanged() {
    for value in [
        "it's", "a  b", "$HOME", "*", "", "one\ntwo", "한글", "'\\''",
    ] {
        let output = Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("printf %s {}", quote(value)))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(String::from_utf8(output.stdout).unwrap(), value);
    }
}

#[cfg(target_os = "macos")]
#[test]
fn a_session_does_not_share_the_api_tunnel() {
    let (_root, home) = managed_home();
    let target = Target::open(&home, Uuid::new_v4(), address(), HOST_KEY, OPERATOR_KEY);
    forget(&home);
    let target = target.unwrap();
    let proxy = |link| {
        let args = args(&target, link);
        args.iter()
            .find_map(|a| a.strip_prefix("ProxyCommand="))
            .unwrap()
            .to_owned()
    };
    assert!(proxy(Link::Job).contains("ControlMaster=auto"));
    assert!(proxy(Link::Session).contains("ControlPath=none"));
    assert!(!proxy(Link::Session).contains("ControlMaster=auto"));
}
