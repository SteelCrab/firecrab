use std::io::Write;
use std::process::{Command, Stdio};

use firecrab_desktop::words::Words;

#[test]
fn a_sample_session_only_uses_its_own_files_and_commands() {
    for words in [Words::EN, Words::KO] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_firecrab-ui"))
            .args([
                "--sample-shell",
                "dev",
                "debian-13",
                "--lang",
                words.lang.tag(),
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut input = child.stdin.take().unwrap();
        input.write_all(b"help\nls\npwd\ncd /etc\ncat /etc/os-release\ncd\nuname -a\nwhoami\nhostname\ndate\nfree -h\ndf -h\nps\necho $(uname)\nclear\nsh -c exit\nexit\nignored\n").unwrap();
        drop(input);
        let result = child.wait_with_output().unwrap();
        assert!(result.status.success());
        let text = String::from_utf8(result.stdout).unwrap();
        assert_eq!(text.lines().next(), Some(words.t("mock.welcome")));
        for part in [
            "dev@dev:~$ /home/dev",
            "dev@dev:/etc$ PRETTY_NAME=\"Debian 13\"",
            "Linux dev",
            "Mem:",
            "/dev/vda",
            "tty1",
            "$(uname)",
            "sh: command not found",
        ] {
            assert!(text.contains(part), "{part}");
        }
        assert!(!text.contains("ignored"));
    }
}

#[test]
fn a_sample_shell_leaves_the_sample_sandbox_running() {
    use firecrab_desktop::host::{Host, VmState};
    let mock = firecrab_desktop::mock::Mock::sample();
    assert_eq!(mock.snapshot().unwrap().vms[1].state, VmState::Stopped);
    let command = mock.shell("2", None).unwrap();
    assert_eq!(command.get_args().nth(1).unwrap(), "legacy");
    assert_eq!(mock.snapshot().unwrap().vms[1].state, VmState::Running);
}
