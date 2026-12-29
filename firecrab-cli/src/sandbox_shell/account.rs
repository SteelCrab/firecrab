//! The account that `firecrab shell` logs in to. `guest/account.sh` prepares it
//! in the sandbox and answers with one word, or `ready <name>`.

use std::time::Duration;

use super::Failure;
use super::choose::valid_account;
use super::text::{clean, cut};
use crate::micromanager::ResourceError;
use crate::micromanager::guest_ssh::{Output, Target};

pub(super) const SCRIPT: &str = include!("guest/script.rs");

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Account {
    /// `offline` is only ever true when the internet was probed.
    Ready {
        user: String,
        offline: bool,
    },
    Missing,
    Outdated,
    Stopping,
    Unsupported(String),
    /// The last package manager error, if any.
    NoPackages {
        reason: String,
        offline: bool,
    },
    NoName,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Reply {
    Answer(Account),
    /// The script gave no answer: ssh could not connect. The text says why.
    Unreachable(String),
    /// The time limit of the action passed.
    TimedOut,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Action {
    Check,
    /// With the time limit: it may install packages.
    Create(Duration),
}

pub(super) const CREATE_LIMIT: Duration = Duration::from_secs(900);

impl Action {
    fn word(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Create(_) => "create",
        }
    }

    fn limit(self) -> Duration {
        match self {
            Self::Check => Duration::from_secs(20),
            Self::Create(limit) => limit,
        }
    }
}

/// Runs the account script as root. `wanted` is the name for a new account.
pub(super) fn prepare(
    target: &Target,
    action: Action,
    wanted: &str,
    probe_internet: bool,
) -> Result<Reply, Failure> {
    // It becomes a word of the remote command line.
    if !valid_account(wanted) {
        return Err(Failure(format!("`{wanted}` cannot be an account name.")));
    }
    let probe = if probe_internet { " probe" } else { "" };
    let remote = format!("sh -s -- {} {wanted}{probe}", action.word());
    read(target.run(
        "root",
        &remote,
        Some(SCRIPT.as_bytes()),
        action.limit(),
        4096,
    ))
}

fn read(result: Result<Output, ResourceError>) -> Result<Reply, Failure> {
    let output = match result {
        Ok(output) => output,
        // `Target::run` uses `Invalid` only for a passed time limit. Its text is
        // about an agent's terminal.
        Err(ResourceError::Invalid(_)) => return Ok(Reply::TimedOut),
        Err(error) => {
            return Err(Failure(format!(
                "Could not run ssh on this Mac: {error}. Fix this and try again."
            )));
        }
    };
    match output.code {
        Some(0) => parse(&output.stdout, &output.stderr).map(Reply::Answer),
        // 255 is ssh's own code. No code: the local ssh was killed.
        Some(255) | None => Ok(Reply::Unreachable(
            error_lines(&output.stderr)
                .pop()
                .unwrap_or_else(|| "The connection to the sandbox closed.".to_owned()),
        )),
        Some(code) => Err(script_failed(code, &output.stderr)),
    }
}

/// The guest is not trusted: only the exact forms of the script are accepted.
pub(super) fn parse(stdout: &[u8], stderr: &[u8]) -> Result<Account, Failure> {
    let text = String::from_utf8_lossy(stdout);
    let text = text.strip_suffix('\n').unwrap_or(&text);
    Ok(match text {
        "missing" => Account::Missing,
        "outdated" => Account::Outdated,
        "stopping" => Account::Stopping,
        "unsupported" => Account::Unsupported(error_lines(stderr).pop().unwrap_or_default()),
        "no-packages" => {
            let lines = error_lines(stderr);
            let offline = lines.iter().any(|line| line == "offline");
            let reason = lines.into_iter().rev().find(|line| line != "offline").unwrap_or_default();
            Account::NoPackages { reason, offline }
        }
        "no-name" => Account::NoName,
        _ => ready(text).ok_or_else(|| {
            Failure(
                "The sandbox gave an answer firecrab does not understand. Restart the sandbox and try again."
                    .to_owned(),
            )
        })?,
    })
}

/// `ready <name>`, then an optional `offline` line. The name becomes an `ssh`
/// argument.
fn ready(text: &str) -> Option<Account> {
    let (first, offline) = match text.split_once('\n') {
        None => (text, false),
        Some((first, "offline")) => (first, true),
        Some(_) => return None,
    };
    let user = first.strip_prefix("ready ")?;
    (valid_account(user) && user != "root").then(|| Account::Ready {
        user: user.to_owned(),
        offline,
    })
}

fn script_failed(code: i32, stderr: &[u8]) -> Failure {
    let lines = error_lines(stderr);
    // `apt-get` writes much text; the useful lines come last.
    let last = &lines[lines.len().saturating_sub(10)..];
    let mut message = format!("Could not prepare the account in the sandbox (exit code {code}).");
    for line in last {
        message.push('\n');
        message.push_str(line);
    }
    Failure(message)
}

/// The non-empty lines of `stderr`, clean and not longer than a person reads.
pub(super) fn error_lines(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(|line| cut(clean(line).trim()))
        .filter(|line| !line.is_empty())
        .collect()
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use uuid::Uuid;

    use super::*;
    use crate::micromanager::guest_ssh::quote;
    use crate::test_program::write_program;

    /// A sandbox whose ssh saves its arguments and stdin, then does `body` in
    /// the folder of the fake.
    fn fake(body: &str) -> (tempfile::TempDir, Target) {
        let root = tempfile::tempdir().unwrap();
        let program = root.path().join("ssh");
        let folder = quote(&root.path().to_string_lossy());
        write_program(
            &program,
            format!(
                "#!/bin/sh\ncd {folder} || exit 99\nprintf '%s\\n' \"$@\" > arguments\ncat > stdin\n{body}\n"
            ),
        );
        let address = "192.0.2.10".parse().unwrap();
        let target = Target::fixture(root.path().to_path_buf(), Uuid::new_v4(), address, program);
        (root, target)
    }

    /// The fake prints what `answer` saved.
    const REPLAY: &str = "cat stdout; cat stderr >&2; exit \"$(cat code)\"";

    fn answer(folder: &Path, stdout: &str, stderr: &str, code: i32) {
        fs::write(folder.join("stdout"), stdout).unwrap();
        fs::write(folder.join("stderr"), stderr).unwrap();
        fs::write(folder.join("code"), code.to_string()).unwrap();
    }

    fn check(target: &Target) -> Result<Reply, Failure> {
        prepare(target, Action::Check, "pista", false)
    }

    #[test]
    fn every_answer_of_the_script_is_understood() {
        let (root, target) = fake(REPLAY);
        let ready = |offline| Account::Ready {
            user: "pista".to_owned(),
            offline,
        };
        for (stdout, account) in [
            ("ready pista\n", ready(false)),
            ("ready pista", ready(false)),
            ("ready pista\noffline\n", ready(true)),
            ("missing\n", Account::Missing),
            ("outdated\n", Account::Outdated),
            ("stopping\n", Account::Stopping),
            ("unsupported\n", Account::Unsupported("noise".into())),
            (
                "no-packages\n",
                Account::NoPackages {
                    reason: "noise".to_owned(),
                    offline: false,
                },
            ),
            ("no-name\n", Account::NoName),
        ] {
            answer(root.path(), stdout, "noise\n", 0);
            assert_eq!(
                check(&target).unwrap(),
                Reply::Answer(account),
                "{stdout:?}"
            );
        }
    }

    #[test]
    fn no_packages_keeps_the_last_error_line_of_apt() {
        let (root, target) = fake(REPLAY);
        for (stderr, reason) in [
            (
                "Err:1 http://archive.ubuntu.com/ubuntu noble InRelease\nE: Unable to locate package git\n\n",
                "E: Unable to locate package git",
            ),
            ("offline\n", ""),
            ("offline\nmirror failed\noffline\n", "mirror failed"),
            ("", ""),
        ] {
            answer(root.path(), "no-packages\n", stderr, 0);
            assert_eq!(
                check(&target).unwrap(),
                Reply::Answer(Account::NoPackages {
                    reason: reason.to_owned(),
                    offline: stderr.starts_with("offline\n")
                })
            );
        }
    }

    #[test]
    fn an_answer_that_could_reach_the_ssh_command_line_is_refused() {
        let (root, target) = fake(REPLAY);
        let long = format!("ready {}", "a".repeat(32));
        let flood = format!("ready pista\n{}", "a".repeat(10000));
        for stdout in [
            "ready -oProxyCommand=x",
            "ready a b",
            "ready ",
            "ready",
            "ready  pista",
            "ready pista ",
            "ready root",
            "ready root;id",
            "ready pista@evil",
            "ready pista\r\n",
            "ready pista\n\n",
            "ready pista\nonline\n",
            "ready pista\noffline\nmore\n",
            "ready pista\noffline\n\n",
            "missing\noffline\n",
            "offline",
            "hello",
            "\u{1b}[2J",
            "",
            &long,
            &flood,
        ] {
            answer(root.path(), stdout, "", 0);
            let Failure(message) = check(&target).expect_err(stdout);
            assert!(message.contains("does not understand"), "{message}");
            assert!(
                !message.contains('\u{1b}') && message.len() < 200,
                "{message}"
            );
        }
    }

    #[test]
    fn a_refused_connection_is_not_an_answer_yet() {
        let (root, target) = fake(REPLAY);
        answer(
            root.path(),
            "",
            "first\n  ssh: connect to host 192.0.2.10 port 22: Connection refused\r\n\n",
            255,
        );
        assert_eq!(
            check(&target).unwrap(),
            Reply::Unreachable(
                "ssh: connect to host 192.0.2.10 port 22: Connection refused".to_owned()
            )
        );
        answer(root.path(), "ready pista\n", " \n", 255);
        assert_eq!(
            check(&target).unwrap(),
            Reply::Unreachable("The connection to the sandbox closed.".to_owned())
        );
    }

    #[test]
    fn a_killed_ssh_is_not_an_answer_yet() {
        let (_root, target) = fake("echo missing; kill -9 $$");
        assert!(matches!(check(&target).unwrap(), Reply::Unreachable(_)));
    }

    #[test]
    fn a_passed_time_limit_is_not_an_answer_yet() {
        let timed_out = Err(ResourceError::Invalid("timed out".to_owned()));
        assert_eq!(read(timed_out).unwrap(), Reply::TimedOut);
    }

    #[test]
    fn an_ssh_that_cannot_start_is_a_failure() {
        let root = tempfile::tempdir().unwrap();
        let target = Target::fixture(
            root.path().to_path_buf(),
            Uuid::new_v4(),
            "192.0.2.10".parse().unwrap(),
            root.path().join("no-ssh"),
        );
        let Failure(message) = check(&target).unwrap_err();
        assert!(message.contains("Could not run ssh"), "{message}");
    }

    #[test]
    fn a_script_that_failed_shows_its_own_error() {
        let (root, target) = fake(REPLAY);
        let mut stderr: String = (1..=30).map(|n| format!("line {n}\n\n")).collect();
        stderr.push_str("\u{1b}[31mE: broken\n");
        answer(root.path(), "ready pista\n", &stderr, 1);
        let Failure(message) = check(&target).unwrap_err();
        let lines: Vec<_> = message.lines().collect();
        assert!(lines[0].contains("exit code 1"), "{message}");
        assert_eq!(lines.len(), 11, "{message}");
        assert_eq!(lines[1], "line 22");
        // The sandbox must not control the Mac's terminal through an error text.
        assert_eq!(lines[10], "E: broken");
    }

    #[test]
    fn a_long_line_of_the_guest_is_cut() {
        let lines = error_lines(format!("{}\n{}\n", "가".repeat(300), "b".repeat(301)).as_bytes());
        assert_eq!(lines[0], "가".repeat(300));
        assert_eq!(lines[1], format!("{}…", "b".repeat(300)));
    }

    #[test]
    fn the_script_goes_over_stdin_and_only_checked_words_go_on_the_command_line() {
        let (root, target) = fake(REPLAY);
        answer(root.path(), "missing\n", "", 0);
        let arguments = || fs::read_to_string(root.path().join("arguments")).unwrap();

        prepare(&target, Action::Create(CREATE_LIMIT), "dev", true).unwrap();
        assert!(
            arguments().ends_with("\nroot@192.0.2.10\nsh -s -- create dev probe\n"),
            "{}",
            arguments()
        );
        assert_eq!(
            fs::read_to_string(root.path().join("stdin")).unwrap(),
            SCRIPT
        );

        prepare(&target, Action::Check, "_me-2", false).unwrap();
        assert!(
            arguments().ends_with("\nroot@192.0.2.10\nsh -s -- check _me-2\n"),
            "{}",
            arguments()
        );
    }

    #[test]
    fn a_wanted_name_that_is_not_an_account_name_starts_no_ssh() {
        let (root, target) = fake(REPLAY);
        for wanted in ["", "-x", "a b", "a;id", "$(id)", "Pista"] {
            assert!(prepare(&target, Action::Create(CREATE_LIMIT), wanted, false).is_err());
        }
        assert!(!root.path().join("arguments").exists());
    }

    #[test]
    fn creating_may_take_much_longer_than_checking() {
        assert_eq!(Action::Check.limit(), Duration::from_secs(20));
        assert_eq!(
            Action::Create(CREATE_LIMIT).limit(),
            Duration::from_secs(900)
        );
    }

    /// A folder that stands in for a sandbox, to run the script on this
    /// computer. Only the programs of `bin` are found, and every path that the
    /// script uses is inside the folder.
    struct Guest {
        root: tempfile::TempDir,
    }

    impl Guest {
        /// A started sandbox without the marker of Firecrab's files.
        fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let guest = Self { root };
            for folder in ["bin", "etc/firecrab", "var/lib/firecrab"] {
                fs::create_dir_all(guest.path(folder)).unwrap();
            }
            for tool in [
                "awk", "cat", "chmod", "cmp", "grep", "head", "mkdir", "mktemp", "mv", "rm", "sed",
                "sh", "tail", "tr",
            ] {
                let real = ["/bin", "/usr/bin"]
                    .map(|folder| Path::new(folder).join(tool))
                    .into_iter()
                    .find(|path| path.exists())
                    .unwrap();
                std::os::unix::fs::symlink(real, guest.path("bin").join(tool)).unwrap();
            }
            guest.program("flock", "");
            guest.program("sync", "");
            guest.program("id", r#"test "$3" = root"#);
            guest.program("sleep", "echo >> ROOT/sleeps");
            guest.program("timeout", "shift; exec \"$@\"");
            guest
        }

        fn path(&self, name: &str) -> PathBuf {
            self.root.path().join(name)
        }

        /// A fake program. `ROOT` in `body` is the folder of the sandbox.
        fn program(&self, name: &str, body: &str) {
            let body = body.replace("ROOT", &self.root.path().to_string_lossy());
            assert!(!self.path("bin").join(name).is_symlink());
            // A shell writes it: Linux refuses to run a program that is open
            // for writing, also in a child that another test started just now.
            let status = Command::new("/bin/sh")
                .args([
                    "-c",
                    "printf '#!/bin/sh\\n%s\\n' \"$2\" > \"$1\" && chmod 700 \"$1\"",
                    "sh",
                ])
                .arg(self.path("bin").join(name))
                .arg(body)
                .status();
            assert!(status.unwrap().success());
        }

        /// The lines of a file that a fake program wrote.
        fn lines(&self, name: &str) -> Vec<String> {
            let text = fs::read_to_string(self.path(name)).unwrap_or_default();
            text.lines().map(str::to_owned).collect()
        }

        /// The stdout and stderr of `sh -s -- <action> pista` with the script.
        fn run(&self, shell: &str, action: &str) -> (String, String) {
            let root = self.root.path().to_string_lossy();
            let mut script = SCRIPT.to_owned();
            let path = "PATH=/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin;";
            assert!(script.contains(path));
            script = script.replace(path, "PATH=@guest@/bin;");
            script = script.replace("/usr/etc/skel", "@vendor@");
            script = script.replace(
                "/bin/bash /usr/bin/bash",
                "@guest@/bin/bash @guest@/usr/bin/bash",
            );
            for folder in [
                "/var/lib/firecrab",
                "/run/firecrab",
                "/etc/firecrab",
                "/etc/sudoers",
                "/etc/shells",
                "/etc/skel",
                "/root",
                "/home",
                "/proc/sys/kernel/hostname",
                "/var/lib/pacman",
                "/etc/hosts",
            ] {
                script = script.replace(folder, &format!("@guest@{folder}"));
            }
            script = script.replace("@vendor@", "@guest@/usr/etc/skel");
            // The test folder can itself be under /home or /root.
            fs::write(self.path("script"), script.replace("@guest@", &root)).unwrap();
            let output = Command::new(shell)
                .args(["-s", "--", action, "pista"])
                .env_clear()
                .stdin(fs::File::open(self.path("script")).unwrap())
                .output()
                .unwrap();
            let text = |bytes| String::from_utf8_lossy(bytes).into_owned();
            (text(&output.stdout), text(&output.stderr))
        }
    }

    /// The POSIX shells of this computer. A guest runs the script with `sh`.
    fn shells() -> impl Iterator<Item = &'static str> {
        ["/bin/sh", "/bin/dash"]
            .into_iter()
            .filter(|path| Path::new(path).exists())
    }

    #[test]
    fn a_sandbox_that_can_never_work_is_not_called_old() {
        for shell in shells() {
            let guest = Guest::new();
            assert_eq!(guest.run(shell, "check").0, "unsupported\n", "{shell}");
            // It was prepared before: only Firecrab's files are missing.
            fs::write(
                guest.path("var/lib/firecrab/shell-account"),
                "version=1\nuser=root\n",
            )
            .unwrap();
            assert_eq!(guest.run(shell, "check").0, "outdated\n", "{shell}");

            let guest = Guest::new();
            guest.program("apt-get", "exit 99");
            assert_eq!(guest.run(shell, "check").0, "outdated\n", "{shell}");
        }
    }

    /// A started sandbox that still lacks the packages. `apt-get` fails, so
    /// the script ends before it changes accounts.
    fn without_packages(dpkg: &str) -> Guest {
        let guest = Guest::new();
        fs::write(guest.path("etc/firecrab/guest-files"), "1\n").unwrap();
        guest.program("dpkg", &format!("echo \"$*\" >> ROOT/dpkg.calls\n{dpkg}"));
        guest.program("apt-get", "echo \"$*\" >> ROOT/apt.calls; exit 1");
        guest
    }

    #[test]
    fn a_dpkg_that_cannot_configure_leaves_the_repair_to_apt() {
        for shell in shells() {
            let guest = without_packages(
                "echo 'dpkg: error processing package libblockdev3 (--configure):' >&2\necho 'dpkg: too many errors, stopping' >&2\nexit 1",
            );
            let (stdout, stderr) = guest.run(shell, "create");
            assert_eq!(stdout, "no-packages\n", "{shell}: {stderr}");
            assert_eq!(guest.lines("dpkg.calls").len(), 1, "{shell}");
            let apt = guest.lines("apt.calls");
            assert!(apt[0].starts_with("install "), "{apt:?}");
            assert!(apt[0].contains(" --fix-broken "), "{apt:?}");
        }
    }

    #[test]
    fn a_locked_dpkg_is_tried_again() {
        for shell in shells() {
            let guest = without_packages(
                "n=0; while read -r _; do n=$((n+1)); done < ROOT/dpkg.calls\n[ $n -lt 3 ] || exit 0\necho 'dpkg: error: dpkg frontend lock was locked by another process with pid 7' >&2\nexit 2",
            );
            let (stdout, stderr) = guest.run(shell, "create");
            assert_eq!(stdout, "no-packages\n", "{shell}: {stderr}");
            assert_eq!(guest.lines("dpkg.calls").len(), 3, "{shell}");
            assert_eq!(guest.lines("sleeps").len(), 2, "{shell}");
            assert!(!guest.lines("apt.calls").is_empty(), "{shell}");
        }
    }

    #[test]
    fn each_installer_retries_as_on_first_boot_and_keeps_its_output_out_of_the_answer() {
        for (manager, packages, commands) in [
            (
                "apk",
                "bash sudo shadow setpriv git less musl-utils",
                &["--timeout 20 add --no-cache"; 3][..],
            ),
            (
                "dnf",
                "bash sudo shadow-utils util-linux git-core less",
                &[
                    "install -y -q",
                    "clean metadata",
                    "install -y -q --setopt=zchunk=False",
                ][..],
            ),
            (
                "dnf5",
                "bash sudo shadow-utils util-linux git-core less",
                &[
                    "install -y -q",
                    "clean metadata",
                    "install -y -q --setopt=zchunk=False",
                ][..],
            ),
            (
                "microdnf",
                "bash sudo shadow-utils util-linux git-core less",
                &["-y install"][..],
            ),
            (
                "yum",
                "bash sudo shadow-utils util-linux git-core less",
                &["install -y -q"][..],
            ),
            (
                "zypper",
                "bash sudo shadow util-linux git-core less",
                &[
                    "--non-interactive install -y",
                    "--non-interactive clean --all",
                    "--non-interactive install -y",
                ][..],
            ),
            (
                "pacman",
                "bash sudo shadow util-linux git less",
                &["-S --noconfirm --needed", "-Syu --noconfirm --needed"][..],
            ),
        ] {
            let guest = Guest::new();
            fs::write(guest.path("etc/firecrab/guest-files"), "1\n").unwrap();
            guest.program(
                manager,
                r#"echo "$*" >> ROOT/calls
echo progress
case "$*" in *clean*) exit 0;; esac
echo 'install failed' >&2
exit 1"#,
            );
            guest.program("getent", "exit 0");
            let (out, err) = guest.run("/bin/sh", "create");
            assert_eq!(out, "no-packages\n", "{manager} {err}");
            let calls = guest.lines("calls");
            assert_eq!(calls.len(), commands.len(), "{manager} {calls:?}");
            for (call, command) in calls.iter().zip(commands) {
                assert!(call.starts_with(command), "{call}");
                if !call.contains("clean") {
                    for package in packages.split_whitespace() {
                        assert!(
                            call.split_whitespace().any(|p| p == package),
                            "{manager} {call}"
                        );
                    }
                }
            }
            assert_eq!(err.lines().last(), Some("install failed"));
        }
    }

    fn equipped() -> Guest {
        let g = Guest::new();
        fs::write(g.path("etc/firecrab/guest-files"), "1\n").unwrap();
        fs::write(g.path("etc/hosts"), "").unwrap();
        fs::create_dir_all(g.path("proc/sys/kernel")).unwrap();
        fs::write(g.path("proc/sys/kernel/hostname"), "guest\n").unwrap();
        g.program(
            "getent",
            r#"case "$2" in root) exit 0;; esac
case "$1" in ahostsv4) exit 0;; esac
exit 2"#,
        );
        g.program(
            "id",
            r#"case "$*" in *pista*|*dev*) test -e ROOT/user || exit 1;; esac
echo 1001"#,
        );
        g.program(
            "useradd",
            r#"case "$1" in --help) exit 0;; esac
echo "$*" >> ROOT/added
for name in "$@"; do :; done
echo "$name" > ROOT/user
mkdir -p "ROOT/home/$name""#,
        );
        g.program(
            "setpriv",
            r#"echo "$*" >> ROOT/drop
case "$*" in *'sudo -n id -u'*) echo 0;; esac"#,
        );
        for t in ["usermod", "userdel", "sudo", "visudo", "bash", "chown"] {
            g.program(t, "exit 0");
        }
        g
    }

    #[test]
    fn a_guest_without_an_installer_only_needs_the_required_tools_and_a_working_setpriv() {
        let g = equipped();
        assert_eq!(g.run("/bin/sh", "check").0, "missing\n");
        g.program("setpriv", "exit 1");
        assert_eq!(g.run("/bin/sh", "create").0, "unsupported\n");
        g.program("apk", "echo \"$*\" >> ROOT/calls; exit 1");
        assert_eq!(g.run("/bin/sh", "create").0, "no-packages\n");
        assert!(g.lines("calls")[0].contains("setpriv"));
        assert!(!g.path("user").exists());
    }

    #[test]
    fn a_failed_optional_install_does_not_block_a_new_account_or_rewrite_the_next_login() {
        let g = equipped();
        g.program("dnf", "exit 1");
        let (out, err) = g.run("/bin/sh", "create");
        assert_eq!(out, "ready pista\n", "{err}");
        assert!(g.lines("added")[0].contains("-m -U -s "));
        assert!(
            g.lines("drop")
                .iter()
                .any(|s| s == "--reuid 0 --regid 0 --clear-groups true")
        );
        assert!(g.lines("drop").iter().any(|s| s.ends_with("sudo -n id -u")));
        assert!(g.lines("etc/hosts")[0].ends_with("guest"));
        let rc = g.path("home/pista/.bashrc");
        assert!(
            fs::read_to_string(&rc)
                .unwrap()
                .contains("FIRECRAB_SANDBOX")
        );
        // Fedora's system prompt reports the kernel hostname to a terminal tab.
        assert!(fs::read_to_string(&rc).unwrap().contains(r"\e]0;\u@"));
        fs::write(&rc, "personal\n").unwrap();
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        assert_eq!(g.lines("home/pista/.bashrc"), ["personal"]);
        assert_eq!(g.lines("added").len(), 1);
    }

    #[test]
    fn a_new_user_gets_a_working_bash_listed_in_etc_shells_before_a_path_alias() {
        let g = equipped();
        for (folder, result) in [("broken", 1), ("listed", 0)] {
            fs::create_dir(g.path(folder)).unwrap();
            let path = g.path(folder).join("bash");
            write_program(&path, format!("#!/bin/sh\nexit {result}\n"));
        }
        let listed = g.path("listed/bash");
        fs::write(
            g.path("etc/shells"),
            format!(
                "# login shells\n{}/broken/bash\n{}\n",
                g.root.path().display(),
                listed.display()
            ),
        )
        .unwrap();
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        assert!(g.lines("added")[0].contains(&format!("-s {} ", listed.display())));
    }

    #[test]
    fn a_retry_after_useradd_finishes_the_prompt_and_reminder_without_replacing_edits() {
        for edited in [false, true] {
            let g = equipped();
            fs::create_dir(g.path("root")).unwrap();
            fs::write(g.path("root/work"), "earlier").unwrap();
            fs::create_dir(g.path("etc/skel")).unwrap();
            fs::write(g.path("etc/skel/.bashrc"), "# original\n").unwrap();
            g.program(
                "useradd",
                r#"
[ "$1" != --help ] || exit 0
echo added >> ROOT/added
echo pista > ROOT/user
mkdir -p ROOT/home/pista
cat ROOT/etc/skel/.bashrc > ROOT/home/pista/.bashrc
exit 1"#,
            );
            assert!(g.run("/bin/sh", "create").0.is_empty());
            let rc = g.path("home/pista/.bashrc");
            if edited {
                fs::write(&rc, "# my settings\n").unwrap();
            }
            let (out, err) = g.run("/bin/sh", "create");
            assert_eq!(out, "ready pista\n", "{err}");
            let text = fs::read_to_string(&rc).unwrap();
            if edited {
                assert_eq!(text, "# my settings\n");
            } else {
                assert!(text.starts_with("# original\n"));
                assert!(text.contains("FIRECRAB_SANDBOX") && text.contains("/shell-name"));
            }
            assert!(
                g.lines("home/pista/.profile")
                    .iter()
                    .any(|s| s.contains(".bashrc"))
            );
            assert!(g.path("home/pista/.firecrab-earlier-files").is_dir());
            assert_eq!(g.lines("added"), ["added"]);
        }
    }

    #[test]
    fn a_retry_recognizes_a_vendor_skeleton_and_keeps_an_edited_login_profile() {
        let g = equipped();
        fs::create_dir_all(g.path("usr/etc/skel")).unwrap();
        fs::write(g.path("usr/etc/skel/.bashrc"), "# vendor\n").unwrap();
        g.program(
            "useradd",
            r#"
[ "$1" != --help ] || exit 0
echo pista > ROOT/user
mkdir -p ROOT/home/pista
cat ROOT/usr/etc/skel/.bashrc > ROOT/home/pista/.bashrc
exit 1"#,
        );
        assert!(g.run("/bin/sh", "create").0.is_empty());
        fs::write(g.path("home/pista/.bash_profile"), "# mine\n").unwrap();
        let (out, err) = g.run("/bin/sh", "create");
        assert_eq!(out, "ready pista\n", "{err}");
        let text = fs::read_to_string(g.path("home/pista/.bashrc")).unwrap();
        assert!(text.starts_with("# vendor\n") && text.contains("FIRECRAB_SANDBOX"));
        assert_eq!(g.lines("home/pista/.bash_profile"), ["# mine"]);
    }

    #[test]
    fn a_failed_prompt_write_never_publishes_a_partial_bashrc() {
        let g = equipped();
        let cat = g.path("bin/cat");
        fs::remove_file(&cat).unwrap();
        g.program(
            "cat",
            r#"if [ "$#" = 0 ]; then echo incomplete; exit 1; fi
exec /bin/cat "$@""#,
        );
        assert!(g.run("/bin/sh", "create").0.is_empty());
        let rc = g.path("home/pista/.bashrc");
        assert!(!rc.exists());
        g.program("cat", r#"exec /bin/cat "$@""#);
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        let text = fs::read_to_string(rc).unwrap();
        assert_eq!(text.matches("/shell-name\n").count(), 1);
        assert!(!text.contains("incomplete"));
        assert_eq!(g.lines("added").len(), 1);
    }

    #[test]
    fn a_group_owns_its_name_and_an_existing_home_is_not_reused() {
        let g = equipped();
        g.program(
            "getent",
            r#"case "$*" in *root|group\ pista) exit 0;; *) exit 2;; esac"#,
        );
        fs::create_dir_all(g.path("home/dev")).unwrap();
        assert_eq!(g.run("/bin/sh", "create").0, "no-name\n");
        fs::remove_dir(g.path("home/dev")).unwrap();
        assert_eq!(g.run("/bin/sh", "create").0, "ready dev\n");
    }

    #[test]
    fn an_unusable_visudo_is_reported_by_name_without_an_installer() {
        let g = equipped();
        g.program("visudo", "exit 1");
        let (out, err) = g.run("/bin/sh", "create");
        assert_eq!(out, "unsupported\n");
        assert!(err.contains("visudo"));
    }

    #[test]
    fn a_bad_sudo_rule_is_never_marked_ready_and_a_retry_reuses_the_account() {
        let g = equipped();
        let state = "var/lib/firecrab/shell-account";
        g.program("setpriv", r#"case "$*" in *'sudo -n'*) echo 1001;; esac"#);
        assert!(g.run("/bin/sh", "create").0.is_empty());
        assert_eq!(g.lines(state), ["user=pista"]);
        fs::write(g.path("home/pista/.bashrc"), "edited").unwrap();
        g.program("setpriv", r#"case "$*" in *'sudo -n'*) echo 0;; esac"#);
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        assert_eq!(g.lines(state), ["version=1", "user=pista"]);
        assert_eq!(g.lines("home/pista/.bashrc"), ["edited"]);
        assert_eq!(g.lines("added").len(), 1);
    }

    #[test]
    fn stopping_during_the_install_cancels_even_if_only_optional_tools_are_missing() {
        let g = equipped();
        g.program("dnf", ": > ROOT/run/firecrab/stopping");
        assert_eq!(g.run("/bin/sh", "create").0, "stopping\n");
        assert!(!g.path("user").exists());
    }

    #[test]
    fn a_running_pacman_keeps_its_lock_until_it_finishes() {
        let g = equipped();
        fs::create_dir_all(g.path("var/lib/pacman")).unwrap();
        fs::write(g.path("var/lib/pacman/db.lck"), "").unwrap();
        g.program("pidof", r#"test ! -f ROOT/sleeps"#);
        g.program(
            "sleep",
            r#"test -f ROOT/var/lib/pacman/db.lck && echo waited > ROOT/sleeps"#,
        );
        g.program(
            "pacman",
            "test ! -e ROOT/var/lib/pacman/db.lck && echo ok > ROOT/installed",
        );
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        assert_eq!(g.lines("sleeps"), ["waited"]);
        assert_eq!(g.lines("installed"), ["ok"]);
    }

    #[test]
    fn a_zypper_restart_request_checks_the_installed_packages() {
        let g = equipped();
        g.program("zypper", "exit 106");
        g.program("rpm", r#"echo "$*" >> ROOT/packages"#);
        assert_eq!(g.run("/bin/sh", "create").0, "ready pista\n");
        assert_eq!(
            g.lines("packages"),
            ["-q bash sudo shadow util-linux git-core less"]
        );
    }

    #[test]
    fn the_offline_limit_covers_the_whole_package_job() {
        let g = without_packages("exit 0");
        g.program(
            "timeout",
            r#"echo "$1" >> ROOT/limits
exit 124"#,
        );
        let (out, err) = g.run("/bin/sh", "create");
        assert_eq!(out, "no-packages\n");
        assert!(err.contains("offline"));
        assert_eq!(g.lines("limits"), ["2", "40"]);
        assert!(g.lines("apt.calls").is_empty());
    }
}
