//! What the window asks of the `firecrab` command, with a script in its place.
#![cfg(unix)]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use firecrab_desktop::cli::Cli;
use firecrab_desktop::host::{Action, Host, Keep, NewSandbox, SandboxImage, Trouble, VmState};
use firecrab_desktop::words::Words;

mod program;

struct Fake {
    folder: PathBuf,
}

impl Fake {
    /// `body`: shell code that sees the arguments. Each call is written down first, one
    /// argument in a line.
    fn new(body: &str) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let folder = std::env::temp_dir().join(format!(
            "firecrab-desktop-test-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&folder).unwrap();
        let file = folder.join("firecrab");
        let text = format!(
            "#!/bin/sh\nlog='{}'\n{{ printf '%s\\n' \"$@\"; echo ==; }} >> \"$log\"\n{body}\n",
            folder.join("log").display()
        );
        program::write_program(&file, text);
        Self { folder }
    }

    fn image_calls(&self) -> Vec<Vec<String>> {
        self.calls()
            .into_iter()
            .filter(|call| !call.iter().any(|arg| arg == "--help" || arg == "--version"))
            .collect()
    }
    fn cli(&self) -> Cli {
        Cli::at(self.folder.join("firecrab"))
    }

    fn calls(&self) -> Vec<Vec<String>> {
        let log = fs::read_to_string(self.folder.join("log")).unwrap_or_default();
        log.split_terminator("==\n")
            .map(|call| call.lines().map(str::to_owned).collect())
            .collect()
    }
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

const VMS: &str = r#"[
 {"id":"b","name":"web","purpose":"instance","state":"stopped","template":"debian-13","cpu":1,"ram":512,"diskGb":2,"ipv4":null,"later":{"x":1}},
 {"id":"a","name":"dev","state":"running","template":"ubuntu-26.04","cpu":2,"ram":4096,"diskGb":16,"ipv4":"172.31.0.2"},
 {"id":"q","name":"queue","purpose":"queue","state":"running","template":"x","cpu":1,"ram":512,"diskGb":2},
 {"id":"z","name":"zeta","state":"somethingNew","template":"x","cpu":1,"ram":512,"diskGb":2}
]"#;

#[test]
fn a_snapshot_has_the_sandboxes_and_folders_of_the_command() {
    let fake = Fake::new(&format!(
        r#"case "$*" in
  "vm list --json") cat <<'X'
{VMS}
X
;;
  "folder list --json") echo '{{"folders":[{{"id":1,"folder":"/w/a b","vmId":"a","state":"upToDate","text":"up to date","conflicts":[{{"path":"x.txt","leftOver":false}}],"moreConflicts":3}}]}}' ;;
  *--help) ;;
esac"#
    ));
    let snapshot = fake.cli().snapshot().unwrap();
    let names: Vec<&str> = snapshot.vms.iter().map(|vm| vm.name.as_str()).collect();
    assert_eq!(
        names,
        ["dev", "web", "zeta"],
        "sorted, without the queue VM"
    );
    assert_eq!(snapshot.vms[2].state, VmState::Unknown);
    assert!(snapshot.abilities.shell && snapshot.abilities.folder);
    assert_eq!(snapshot.folders[0].folder, Path::new("/w/a b"));
    assert_eq!(snapshot.folders[0].conflicts[0].path, "x.txt");
    assert_eq!(snapshot.folders[0].more_conflicts, 3);
}

#[test]
fn an_older_command_has_no_folders_and_is_asked_once() {
    let fake = Fake::new(r#"case "$1" in vm) echo '[]' ;; *) exit 2 ;; esac"#);
    let cli = fake.cli();
    for _ in 0..2 {
        let snapshot = cli.snapshot().unwrap();
        assert!(!snapshot.abilities.shell && !snapshot.abilities.folder);
    }
    let help = fake
        .calls()
        .iter()
        .filter(|c| c.get(1).is_some_and(|arg| arg == "--help"))
        .count();
    assert_eq!(help, 2);
    assert_eq!(
        fake.calls().iter().filter(|c| c[0] == "--version").count(),
        1
    );
}

#[test]
fn only_a_known_old_version_without_shell_needs_the_file_warning() {
    for (version, shell, orderly) in [
        ("firecrab 0.4.3", false, false),
        ("firecrab 0.4.4", false, false),
        ("firecrab 0.4.10", false, false),
        ("firecrab 0.5.0-rc.1", false, true),
        ("firecrab 0.4.3", true, true),
        ("unreadable", false, true),
    ] {
        let fake = Fake::new(&format!(
            r#"case "$*" in
  "vm list --json") echo '[]' ;;
  "shell --help") {shell} ;;
  "--version") echo '{version}' ;;
  "--help") printf 'Usage: firecrab <COMMAND>\nCommands:\n  vm  Machines\n' ;;
  "vm --help") printf 'Usage: firecrab vm <COMMAND>\nCommands:\n  stop  Turn off\n' ;;
  "vm stop --help") printf 'Usage: firecrab vm stop <VM>\nArguments:\n  <VM>  Sandbox\n' ;;
  *) exit 1 ;;
esac"#
        ));
        let cli = fake.cli();
        let catalog = cli.catalog().unwrap();
        let form = firecrab_desktop::commands::Form::new(catalog.command("vm stop").unwrap());
        let warning = form.warning(firecrab_desktop::words::Words::EN);
        assert_eq!(
            warning.is_some_and(|text| text.contains("sync")),
            !orderly,
            "{version}"
        );
        for _ in 0..2 {
            assert_eq!(
                cli.snapshot().unwrap().abilities.orderly_stop,
                orderly,
                "{version}"
            );
        }
        assert!(fake.calls().iter().filter(|c| c[0] == "--version").count() <= 1);
    }
}

#[test]
fn a_silent_service_is_told_from_other_failures() {
    let off = Fake::new("echo 'unreachable: error sending request for url (http://x)' >&2; exit 1");
    assert_eq!(off.cli().snapshot(), Err(Trouble::ServiceOff));
    let other = Fake::new("echo 'not allowed' >&2; exit 1");
    assert_eq!(
        other.cli().snapshot(),
        Err(Trouble::Other("not allowed".into()))
    );
}

fn new(name: &str, image: Option<&str>) -> Action {
    Action::Create(sandbox(
        name,
        image.map(|alias| SandboxImage::Installed(alias.into())),
    ))
}

fn sandbox(name: &str, image: Option<SandboxImage>) -> NewSandbox {
    NewSandbox {
        name: name.into(),
        cpu: 2,
        ram_mib: 4096,
        disk_gb: 16,
        image,
        network: None,
    }
}

fn download(name: &'static str, reference: &'static str) -> Action {
    let mut new = sandbox("dev", Some(SandboxImage::Download(name, reference)));
    new.network = Some("n1".into());
    Action::Create(new)
}

fn shell_output(fake: &Fake) -> std::process::Output {
    let cli = fake.cli();
    cli.set_words(Words::EN);
    let shell = cli.shell("a", None).unwrap();
    assert_eq!(
        Path::new(shell.get_program()).file_name().unwrap(),
        "firecrab-ui"
    );
    std::process::Command::new(env!("CARGO_BIN_EXE_firecrab-ui"))
        .args(shell.get_args())
        .output()
        .unwrap()
}

#[test]
fn a_shell_waits_for_ssh_and_can_ask_once_in_the_foreground() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let fake = Fake::new(
        r#"
        case "$*" in
          "shell --help") echo "    --no-folder   Start at home" ;;
          "shell a --no-folder") read -r answer && echo "answer: $answer" ;;
          *) echo "There is no terminal to ask" >&2; exit 1 ;;
        esac"#,
    );
    let cli = fake.cli();
    cli.set_words(Words::EN);
    let shell = cli.shell("a", None).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_firecrab-ui"))
        .args(shell.get_args())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"no\n").unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stderr).trim(),
        Words::EN.t("terminal.wait_ssh")
    );
    assert_eq!(output.stdout, b"answer: no\n");
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0], ["shell", "--help"]);
    assert_eq!(calls[1], ["folder", "--help"]);
    assert_eq!(calls[2], ["shell", "a", "--no-folder"]);
}

#[test]
fn a_command_without_shell_opens_the_serial_console_without_needing_ssh() {
    let fake = Fake::new("exit 1");
    let cmd = fake.cli().shell("a", None).unwrap();
    assert_eq!(cmd.get_program(), fake.folder.join("firecrab"));
    assert!(cmd.get_args().eq(["vm", "console", "a"]));
}

#[test]
fn a_permanent_ssh_error_is_shown_once_and_stops_the_shell() {
    let fake = Fake::new(
        r#"
        case "$*" in
            "shell --help") echo '  --no-folder' ;;
            *) echo 'No sandbox named a' >&2; exit 1 ;;
        esac"#,
    );
    let output = shell_output(&fake);
    assert!(!output.status.success());
    assert!(output.stderr.ends_with(b"No sandbox named a\n"));
    let calls = fake.calls();
    assert_eq!(calls.len(), 3);
    assert_eq!(calls[0], ["shell", "--help"]);
    assert_eq!(calls[1], ["folder", "--help"]);
    assert_eq!(calls[2], ["shell", "a", "--no-folder"]);
}

#[test]
fn interrupting_the_foreground_stops_waiting_for_ssh() {
    use rustix::process::{Pid, Signal, kill_process_group};
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, Stdio};
    let fake = Fake::new("exec sleep 20");
    let mut child = Command::new(env!("CARGO_BIN_EXE_firecrab-ui"))
        .args(["--wait-shell", "en"])
        .arg(fake.folder.join("firecrab"))
        .args(["a", "--no-folder"])
        .process_group(0)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut line = String::new();
    BufReader::new(child.stderr.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    kill_process_group(Pid::from_child(&child), Signal::INT).unwrap();
    assert_eq!(child.wait().unwrap().signal(), Some(libc::SIGINT));
    assert_eq!(line.trim(), Words::EN.t("terminal.wait_ssh"));
    assert!(
        fake.calls()
            .iter()
            .all(|args| args == &["shell", "a", "--no-folder"])
    );
}

#[test]
fn sample_data_opens_the_sample_shell() {
    let mock = firecrab_desktop::mock::Mock::sample();
    mock.set_words(Words::KO);
    let cmd = mock.shell("1", None).unwrap();
    assert_eq!(
        Path::new(cmd.get_program()).file_name().unwrap(),
        "firecrab-ui"
    );
    assert!(
        cmd.get_args()
            .eq(["--sample-shell", "dev", "ubuntu-26.04", "--lang", "ko"])
    );
}

#[test]
fn a_selected_network_is_used_even_when_shell_knows_the_distribution() {
    let fake = Fake::new(
        r#"case "$*" in
      "shell --help") echo "--distro <DISTRO> [possible values: fedora]" ;;
      "image import fedora:latest --json") echo '{"alias":"fedora","status":"succeeded"}' ;;
      "image list --json") echo '[]' ;;
      "vm create --name dev --template fedora --cpu 2 --ram 4096 --disk-gb 16 --network n1 --json")
        echo '{"id":"a","name":"dev","state":"created","template":"fedora","cpu":2,"ram":4096,"diskGb":16}' ;;
      "vm start a --json") ;;
      "vm list --json") echo '[{"id":"a","name":"dev","state":"running","template":"fedora","cpu":2,"ram":4096,"diskGb":16}]' ;;
      *) exit 1 ;;
    esac"#,
    );
    let cli = fake.cli();
    assert!(cli.snapshot().unwrap().abilities.shell);
    cli.act(&download("Fedora", "fedora:latest")).unwrap();
    let calls = fake.calls();
    assert!(
        calls
            .iter()
            .any(|c| c.join(" ").ends_with("--network n1 --json"))
    );
    assert!(!calls.iter().any(|c| c.join(" ").starts_with("shell dev")));
}

#[test]
fn an_explicit_linux_release_does_not_use_the_shell_default() {
    let fake = Fake::new(
        r#"case "$*" in
        "shell --help") echo "--distro <DISTRO> [possible values: fedora]" ;;
        "image import fedora:44 --json") echo 'picked Fedora 44' >&2; exit 1 ;;
        *) exit 1 ;;
    esac"#,
    );
    let image = SandboxImage::Download("Fedora", "fedora:44");
    let create = Action::Create(sandbox("dev", Some(image)));
    assert_eq!(fake.cli().act(&create), Err("picked Fedora 44".into()));
    assert_eq!(
        fake.calls().last().unwrap(),
        &["image", "import", "fedora:44", "--json"]
    );
}

#[test]
fn a_cached_service_version_controls_creation_the_terminal_and_stop_warnings() {
    use firecrab_desktop::session::{Jobs, Session};
    use std::sync::Arc;

    let fake = Fake::new(
        r#"case "$*" in
          "shell --help") echo "  --distro <DISTRO> [possible values: ubuntu, debian, fedora, alpine]" ;;
          "--version") echo "firecrab 0.5.0" ;;
          "--help") printf 'Usage: firecrab <COMMAND>\nCommands:\n  vm  Machines\n' ;;
          "vm --help") printf 'Usage: firecrab vm <COMMAND>\nCommands:\n  stop  Turn off\n' ;;
          "vm stop --help") printf 'Usage: firecrab vm stop <VM>\nArguments:\n  <VM>  Sandbox\n' ;;
          "update --check --json")
            if test -f "$0.checked"; then
              echo '{"current":"0.5.0-rc.1","updateAvailable":false}'
            else
              : > "$0.checked"
              echo '{"current":"0.4.4","error":"offline"}'
              exit 1
            fi ;;
          "vm list --json"|"image list --json"|"network list --json") echo '[]' ;;
          "image import fedora:latest --json") echo 'using import' >&2; exit 1 ;;
          *) exit 1 ;;
        esac"#,
    );
    let cli = Arc::new(fake.cli());
    let browser = cli.clone().for_browser(Words::KO);
    let mut session = Session::new(cli.clone(), Jobs::Inline, Words::EN);
    let _ = session.refresh();
    assert!(session.snapshot().unwrap().abilities.shell);
    let _ = session.load_catalog();
    let warning = |session: &Session| {
        let command = session
            .commands
            .catalog()
            .unwrap()
            .command("vm stop")
            .unwrap();
        firecrab_desktop::commands::Form::new(command)
            .warning(Words::EN)
            .is_some_and(|text| text.contains("sync"))
    };
    assert!(!warning(&session));
    session.check_update(true);
    assert!(warning(&session));
    let abilities = session.snapshot().unwrap().abilities;
    assert!(!abilities.orderly_stop && !abilities.shell);
    assert!(cli.choices().unwrap().old_service);
    assert!(browser.choices().unwrap().old_service);
    assert!(
        cli.shell("a", None)
            .unwrap()
            .get_args()
            .eq(["vm", "console", "a"])
    );
    let action = Action::Create(sandbox(
        "dev",
        Some(SandboxImage::Download("Fedora", "fedora:latest")),
    ));
    assert_eq!(cli.act(&action).unwrap_err(), "using import");
    assert_eq!(fake.calls().iter().filter(|c| c[0] == "update").count(), 1);
    session.check_update(true);
    let abilities = session.snapshot().unwrap().abilities;
    assert!(abilities.orderly_stop && abilities.shell);
    assert!(!browser.choices().unwrap().old_service);
    assert!(!warning(&session));
}

#[test]
fn a_distribution_in_the_shell_help_uses_that_distribution() {
    let fake = Fake::new(
        r#"case "$*" in
        "shell --help") echo "    --no-folder
    --distro <DISTRO>   Distribution
            [possible values: ubuntu, debian, fedora, alpine]" ;;
        "shell dev --distro fedora --yes --no-folder --cpu 2 --ram 4096 --disk-gb 16 -- true") ;;
        *) exit 1 ;;
    esac"#,
    );
    fake.cli()
        .act(&Action::Create(sandbox(
            "dev",
            Some(SandboxImage::Download("Fedora", "fedora:latest")),
        )))
        .unwrap();
    assert_eq!(
        fake.calls().last().unwrap().join(" "),
        "shell dev --distro fedora --yes --no-folder --cpu 2 --ram 4096 --disk-gb 16 -- true"
    );
}

#[test]
fn a_shell_without_the_folder_option_uses_its_own_default_and_is_asked_once() {
    let fake = Fake::new(
        r#"case "$*" in
        "shell --help") echo "  --distro <DISTRO> [possible values: ubuntu]"
                        echo "  --no-folder-sync   Do not sync files" ;;
        "shell dev --distro ubuntu --yes --cpu 2 --ram 4096 --disk-gb 16 -- true") ;;
        "vm list --json") echo '[]' ;;
        *) exit 1 ;;
    esac"#,
    );
    let cli = fake.cli();
    assert!(cli.snapshot().unwrap().abilities.shell);
    let shell = cli.shell("a", None).unwrap();
    assert!(!shell.get_args().any(|a| a == "--no-folder"));
    cli.act(&Action::Create(sandbox(
        "dev",
        Some(SandboxImage::Download("Ubuntu", "ubuntu:latest")),
    )))
    .unwrap();
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|c| c.join(" ") == "shell --help")
            .count(),
        1
    );
}

#[test]
fn a_sandbox_is_created_through_the_shell_command() {
    let fake = Fake::new("echo '--no-folder\n--distro <DISTRO> [possible values: ubuntu]'");
    fake.cli()
        .act(&Action::Create(sandbox(
            "dev",
            Some(SandboxImage::Download("Ubuntu", "ubuntu:latest")),
        )))
        .unwrap();
    let calls = fake.calls();
    assert_eq!(calls.len(), 4);
    assert_eq!(calls[0], ["shell", "--help"]);
    assert_eq!(calls[1], ["folder", "--help"]);
    assert_eq!(calls[2], ["image", "import", "--help"]);
    assert_eq!(
        calls[3].join(" "),
        "shell dev --distro ubuntu --yes --no-folder --cpu 2 --ram 4096 --disk-gb 16 -- true"
    );
}

#[test]
fn a_missing_linux_choice_never_creates_an_implicit_ubuntu_sandbox() {
    let fake = Fake::new("");
    assert!(fake.cli().act(&new("dev", None)).is_err());
    assert!(fake.calls().is_empty());
}

#[test]
fn a_start_waits_for_the_requested_sandbox_and_reports_why_it_stopped() {
    let fake = Fake::new(
        r#"case "$*" in
  "vm start a --json") ;;
  "vm list --json")
    state=starting
    if test -f "$log.started"; then state=error; fi
    touch "$log.started"
    echo '[{"id":"b","name":"other","state":"running","template":"x","cpu":1,"ram":512,"diskGb":8},
           {"id":"a","name":"dev","state":"'"$state"'","template":"x","cpu":1,"ram":512,"diskGb":8,
            "startupTimeline":[{"outcome":"failed","detail":"shim exited"}]}]' ;;
  *) exit 1 ;;
esac"#,
    );
    let words = Words::EN;
    let reason = if words == Words::KO {
        "켜지 못했습니다: shim exited"
    } else {
        "It could not turn on: shim exited"
    };
    assert_eq!(
        fake.cli().act(&Action::Start("a".into())),
        Err(format!("dev · {reason}"))
    );
    assert_eq!(fake.calls().len(), 3);
}

#[test]
fn a_list_that_fails_once_does_not_make_a_start_fail() {
    let fake = Fake::new(
        r#"case "$*" in
  "vm start a --json") ;;
  "vm list --json")
    if test ! -f "$log.asked"; then touch "$log.asked"; exit 1; fi
    echo '[{"id":"a","name":"dev","state":"running","template":"x","cpu":1,"ram":512,"diskGb":8}]' ;;
  *) exit 1 ;;
esac"#,
    );
    assert_eq!(fake.cli().act(&Action::Start("a".into())), Ok(()));
    assert_eq!(fake.calls().len(), 3);
}

#[test]
fn a_failed_start_is_reported_even_without_a_timeline() {
    let fake = Fake::new(
        r#"case "$*" in
  "vm start a --json") ;;
  "vm list --json") echo '[{"id":"a","name":"dev","state":"error","template":"x","cpu":1,"ram":512,"diskGb":8}]' ;;
  *) exit 1 ;;
esac"#,
    );
    let reason = if Words::EN == Words::KO {
        "켜지 못했습니다."
    } else {
        "It could not turn on."
    };
    assert_eq!(
        fake.cli().act(&Action::Start("a".into())),
        Err(format!("dev · {reason}"))
    );
}

#[test]
fn a_sandbox_of_an_image_makes_the_missing_network() {
    let fake = Fake::new(
        r#"case "$1 $2" in
  "network list") echo '[]' ;;
  "network create") echo '{"id":"net-1","name":"sandbox"}' ;;
  "vm create") echo '{"id":"vm-9","name":"dev","state":"created","template":"debian-13","cpu":2,"ram":4096,"diskGb":16}' ;;
  "vm list") echo '[{"id":"vm-9","name":"dev","state":"running","template":"debian-13","cpu":2,"ram":4096,"diskGb":16}]' ;;
esac"#,
    );
    fake.cli().act(&new("dev", Some("debian-13"))).unwrap();
    let calls = fake.calls();
    assert_eq!(
        calls[1].join(" "),
        "network create --name sandbox --subnet-cidr 172.31.240.0/24 --json"
    );
    assert_eq!(
        calls[2].join(" "),
        "vm create --name dev --template debian-13 --cpu 2 --ram 4096 --disk-gb 16 --network net-1 --json"
    );
    assert_eq!(calls[3].join(" "), "vm start vm-9 --json");
}

#[test]
fn a_missing_sandbox_network_gets_a_new_first_row_before_the_existing_services() {
    let fake = Fake::new(
        r#"case "$1" in
  image) echo '[]' ;;
  network) echo '[{"id":"1","name":"workspace-dev"},{"id":"2","name":"services"},{"id":"3","name":"lab"}]' ;;
esac"#,
    );
    let choices = fake.cli().choices().unwrap();
    assert_eq!(choices.networks[0].name, "sandbox");
    assert!(choices.networks[0].id.is_empty());
    assert_eq!(
        choices.networks[0].note(firecrab_desktop::words::Words::KO),
        Some("새로 만듦")
    );
    assert_eq!(
        choices.networks[1].note(firecrab_desktop::words::Words::EN),
        None
    );
    assert_eq!(choices.network(0), None);
    assert_eq!(choices.network(1).as_deref(), Some("2"));
}

#[test]
fn the_new_sandbox_starts_with_a_distribution_and_the_sandbox_network() {
    let fake = Fake::new(
        r#"case "$1" in
  image) echo '[{"alias":"node-22-alpine","installed":true},{"alias":"rockylinux-9","installed":true},{"alias":"ubuntu-9.10","installed":true},{"alias":"unknown","installed":true},{"alias":"debian-13","installed":true},{"alias":"ubuntu-rootfs-26.04","installed":true},{"alias":"ubuntu-26.04","installed":true},{"alias":"ubuntu-26.10"},{"alias":"fedora-42","installed":true},{"alias":"alpine-3.9","installed":true},{"alias":"alpine-3.10","installed":true},{"alias":"app-debian-13","installed":true}]' ;;
  network) echo '[{"id":"1","name":"workspace-dev"},{"id":"2","name":"lab"},{"id":"3","name":"sandbox"},{"id":"4","name":"a"},{"id":"5","name":"workspace-app"}]' ;;
esac"#,
    );
    let choices = fake.cli().choices().unwrap();
    assert_eq!(
        choices
            .images
            .iter()
            .map(|i| i.alias.as_str())
            .collect::<Vec<_>>(),
        [
            "ubuntu-rootfs-26.04",
            "ubuntu-26.04",
            "ubuntu-9.10",
            "debian-13",
            "fedora-42",
            "alpine-3.10",
            "alpine-3.9",
            "rockylinux-9",
            "node-22-alpine",
            "app-debian-13",
            "unknown",
        ]
    );
    assert_eq!(
        choices
            .networks
            .iter()
            .map(|n| n.id.as_str())
            .collect::<Vec<_>>(),
        ["3", "2", "4", "1", "5"]
    );
    let mock = firecrab_desktop::mock::Mock::sample();
    let mut unsorted = choices.clone();
    unsorted.images.rotate_right(1);
    unsorted.networks.rotate_left(1);
    *mock.choices.lock().unwrap() = unsorted;
    assert_eq!(mock.choices().unwrap(), choices);
}

#[test]
fn an_automatic_network_prefers_sandbox_and_falls_back_when_creation_fails() {
    for (extra, create, expected) in [
        (r#",{"id":"saved","name":"sandbox"}"#, "exit 1", "saved"),
        ("", r#"echo '{"id":"new","name":"sandbox"}'"#, "new"),
        ("", "echo 'no room' >&2; exit 1", "lab"),
    ] {
        let fake = Fake::new(&format!(
            r#"case "$1 $2" in
  "network list") echo '[{{"id":"app","name":"workspace-dev"}},{{"id":"lab","name":"lab"}}{extra}]' ;;
  "network create") {create} ;;
  "vm create") echo '{{"id":"vm-9","name":"dev","state":"created","template":"debian-13","cpu":2,"ram":4096,"diskGb":16}}' ;;
  "vm list") echo '[{{"id":"vm-9","name":"dev","state":"running","template":"debian-13","cpu":2,"ram":4096,"diskGb":16}}]' ;;
esac"#
        ));
        fake.cli().act(&new("dev", Some("debian-13"))).unwrap();
        let calls = fake.calls();
        assert_eq!(
            calls
                .iter()
                .any(|c| c.starts_with(&["network".into(), "create".into()])),
            expected != "saved"
        );
        assert!(calls.iter().any(|c| {
            c.join(" ")
                .ends_with(&format!("--network {expected} --json"))
        }));
    }
    let fake =
        Fake::new(r#"case "$2" in list) echo '[]' ;; create) echo 'no room' >&2; exit 1 ;; esac"#);
    assert_eq!(
        fake.cli().act(&new("dev", Some("debian-13"))).unwrap_err(),
        "no room"
    );
}

#[test]
fn a_name_cannot_become_an_option() {
    let fake = Fake::new("");
    for name in ["--api=http://evil", "", "a b", "이름"] {
        assert!(fake.cli().act(&new(name, None)).is_err(), "{name}");
    }
    assert!(fake.calls().is_empty());
}

#[test]
fn paths_reach_the_command_as_they_are() {
    let fake = Fake::new("");
    let folder = PathBuf::from("/w/it's $(a) \"b\"");
    let cli = fake.cli();
    cli.act(&Action::Connect {
        vm: "a".into(),
        folder: folder.clone(),
    })
    .unwrap();
    cli.act(&Action::Resolve {
        vm: "a".into(),
        file: folder.join("x"),
        keep: Keep::Sandbox,
    })
    .unwrap();
    let calls = fake.calls();
    assert_eq!(
        calls[0],
        [
            "folder",
            "add",
            "/w/it's $(a) \"b\"",
            "--sandbox",
            "a",
            "--yes"
        ]
    );
    assert_eq!(
        calls[1],
        [
            "folder",
            "resolve",
            "/w/it's $(a) \"b\"/x",
            "--sandbox",
            "a",
            "--keep",
            "sandbox"
        ]
    );
}

#[test]
fn creating_with_a_download_uses_the_imported_alias_and_enough_disk() {
    for (import, alias, minimum, expected) in [
        (
            r#"echo '{"alias":"pulling","status":"running"}'"#,
            "pulling",
            24,
            24,
        ),
        (
            r#"echo 'HTTP 409 Conflict: {"code":"import_in_progress","message":"an import is already running for this image"}' >&2; exit 1"#,
            "ubuntu-latest",
            8,
            16,
        ),
    ] {
        let fake = Fake::new(&format!(
            r#"case "$*" in
  "image import ubuntu:latest --json") {import} ;;
  "image import-status {alias} --json")
    echo '{{"alias":"ubuntu-26.04","status":"succeeded"}}' ;;
  "image list --json") echo '[{{"alias":"other","installed":true,"minDiskGb":64}},{{"alias":"ubuntu-26.04","installed":true,"kernelVersion":"7.3.9","minDiskGb":{minimum}}}]' ;;
  "vm create --name dev --template ubuntu-26.04 --cpu 2 --ram 4096 --disk-gb {expected} --network n1 --json")
    echo '{{"id":"x","name":"dev","state":"created","template":"ubuntu-26.04","cpu":2,"ram":4096,"diskGb":{expected}}}' ;;
  "vm start x --json") ;;
  "vm list --json") echo '[{{"id":"x","name":"dev","state":"error","template":"ubuntu-26.04","cpu":2,"ram":4096,"diskGb":{expected},
    "startupTimeline":[{{"outcome":"failed","detail":"shim exited"}}]}}]' ;;
  *) exit 1 ;;
esac"#
        ));
        let words = Words::EN;
        let reason = if words == Words::KO {
            "샌드박스를 만들었지만 켜지 못했습니다: shim exited"
        } else {
            "The sandbox was made but could not turn on: shim exited"
        };
        assert_eq!(
            fake.cli().act(&download("Ubuntu", "ubuntu:latest")),
            Err(format!("dev · {reason}"))
        );
        assert_eq!(
            fake.image_calls()[0],
            ["image", "import", "ubuntu:latest", "--json"]
        );
        assert_eq!(fake.image_calls().len(), 6);
    }
}

#[test]
fn an_alias_collision_is_not_a_download_to_wait_for() {
    let fake = Fake::new("echo 'HTTP 409 Conflict: alias_collision' >&2; exit 1");
    assert_eq!(
        fake.cli().act(&download("Ubuntu", "ubuntu:latest")),
        Err("HTTP 409 Conflict: alias_collision".into())
    );
    assert_eq!(
        fake.image_calls()[0],
        ["image", "import", "ubuntu:latest", "--json"]
    );
    assert_eq!(fake.image_calls().len(), 1);
}

#[test]
fn an_import_is_followed_to_its_end() {
    let fake = Fake::new(
        r#"case "$2" in
  import) echo '{"alias":"debian-1","status":"running","log":""}' ;;
  import-status) printf '%s' '{"alias":"debian-1","status":"failed","log":"pull\nno space left"}' ;;
esac"#,
    );
    let said = fake.cli().act(&download("Debian", "debian:latest"));
    assert_eq!(said, Err("no space left".into()));
    assert_eq!(
        fake.image_calls()[0],
        ["image", "import", "debian:latest", "--json"]
    );
    assert_eq!(fake.image_calls().len(), 2);
}

#[test]
fn a_long_answer_does_not_block() {
    // More than a pipe holds.
    let fake = Fake::new("head -c 300000 /dev/zero | tr '\\0' x >&2; exit 1");
    let said = fake.cli().act(&Action::Start("a".into())).unwrap_err();
    assert_eq!(said.len(), 300_000);
}

#[test]
fn the_terminal_script_runs_the_command_with_the_same_arguments() {
    let fake = Fake::new("pwd > \"$(dirname \"$log\")/pwd\"");
    let folder = fake.folder.join("it's a $HOME folder");
    fs::create_dir(&folder).unwrap();
    let args = ["shell".into(), "a'b \"c\" $(d)".into()];
    let text = firecrab_desktop::terminal::script(
        &fake.folder.join("firecrab"),
        &args,
        Some(folder.as_path()),
    );
    let script = fake.folder.join("run.command");
    fs::write(&script, text).unwrap();
    let status = std::process::Command::new("/bin/sh")
        .arg(&script)
        .status()
        .unwrap();
    assert!(status.success());
    assert_eq!(fake.calls(), [["shell", "a'b \"c\" $(d)"]]);
    let went = fs::read_to_string(fake.folder.join("pwd")).unwrap();
    assert!(went.trim_end().ends_with("it's a $HOME folder"), "{went}");
    assert!(!script.exists(), "it removes itself");
}

#[test]
fn a_download_forgotten_by_the_service_stops_at_the_last_log_line() {
    for (log, expected) in [
        (r"pull\nregistry unavailable", "registry unavailable"),
        (
            "",
            if Words::EN == Words::KO {
                "내려받기가 멈췄습니다. 다시 시도하세요."
            } else {
                "The download stopped. Try again."
            },
        ),
    ] {
        let fake = Fake::new(&format!(
            r#"case "$2" in
  import) printf '%s' '{{"alias":"debian","status":"idle","log":"{log}"}}' ;;
  *) echo "unexpected poll" >&2; exit 1 ;;
esac"#
        ));
        assert_eq!(
            fake.cli().act(&download("Debian", "debian:latest")),
            Err(expected.into())
        );
        assert_eq!(
            fake.image_calls()[0],
            ["image", "import", "debian:latest", "--json"]
        );
        assert_eq!(fake.image_calls().len(), 1);
    }
}

#[test]
fn a_command_without_saved_hosts_uses_the_local_service_without_a_host_query() {
    let fake = Fake::new(
        r#"case "$*" in
        "--help") printf 'Usage: firecrab <COMMAND>\nCommands:\n  vm  Machines\n' ;;
        "vm list --json") echo '[]' ;;
        *) exit 1 ;;
    esac"#,
    );
    assert!(fake.cli().snapshot().is_ok());
    assert!(!fake.calls().iter().any(|args| args == &["host", "list"]));
}

#[test]
fn an_unreadable_or_changing_host_list_disqualifies_the_sandbox_ids() {
    for fail in [true, false] {
        let fake = Fake::new(&format!(
            r#"case "$*" in
        "--help") printf 'Usage: firecrab <COMMAND>\nCommands:\n  host  Hosts\n' ;;
        "host --help") printf 'Usage: firecrab host <COMMAND>\nCommands:\n  list  List hosts\n' ;;
        "host list --help") echo 'Usage: firecrab host list' ;;
        "host list")
          if {fail}; then echo 'cannot read host' >&2; exit 1; fi
          host=first
          if test -e "$log.listed"; then host=second; fi
          printf 'NAME\tURL\tCURRENT\nremote\thttps://%s.invalid\t*\n' "$host" ;;
        "vm list --json") touch "$log.listed"; echo '[]' ;;
        *) exit 1 ;;
    esac"#
        ));
        assert!(matches!(fake.cli().snapshot(), Err(Trouble::Other(_))));
        if !fail {
            assert_eq!(
                fake.calls()
                    .iter()
                    .filter(|args| args.as_slice() == ["host", "list"])
                    .count(),
                2
            );
        }
    }
}

#[test]
fn an_offline_update_check_returns_the_report_even_with_exit_code_one() {
    let fake = Fake::new(
        r#"echo '{"current":"0.4.3","updateAvailable":false,"error":"release check failed: offline"}'
exit 1"#,
    );
    let check = fake.cli().update_check().unwrap();
    assert_eq!(check.path, fake.folder.join("firecrab"));
    assert_eq!(check.report["error"], "release check failed: offline");
    assert_eq!(fake.calls(), [vec!["update", "--check", "--json"]]);
}

#[test]
fn an_update_check_without_a_report_keeps_the_program_error() {
    let fake = Fake::new("echo 'unknown option' >&2\nexit 1");
    assert_eq!(fake.cli().update_check().err().unwrap(), "unknown option");
}

#[test]
fn power_races_only_wait_for_a_409_already_heading_to_the_goal() {
    for state in [
        "created", "starting", "running", "pausing", "paused", "resuming", "stopping", "stopped",
        "error", "unknown",
    ] {
        for start in [true, false] {
            let (action, target, accept) = if start {
                (
                    Action::Start("a".into()),
                    "running",
                    matches!(state, "starting" | "running" | "resuming"),
                )
            } else {
                (
                    Action::Stop("a".into()),
                    "stopped",
                    matches!(state, "stopping" | "stopped" | "created"),
                )
            };
            let fake = Fake::new(&format!(
                r#"case "$2" in
  list) echo '[{{"id":"a","name":"dev","state":"{target}","template":"x","cpu":1,"ram":512,"diskGb":8}}]' ;;
  *) echo 'HTTP 409: {{"error":{{"code":"invalid_state","fields":{{"state":"{state}"}}}}}}' >&2; exit 1 ;;
esac"#
            ));
            assert_eq!(
                fake.cli().act(&action).is_ok(),
                accept,
                "{action:?} {state}"
            );
            assert_eq!(fake.calls().iter().filter(|a| a[1] != "list").count(), 1);
        }
    }
}

#[test]
fn a_stopped_start_is_identified_by_name() {
    let fake = Fake::new(
        r#"if [ "$2" = list ]; then echo '[{"id":"a","name":"dev","state":"error","template":"x","cpu":1,"ram":512,"diskGb":8}]'; fi"#,
    );
    assert!(
        fake.cli()
            .act(&Action::Start("a".into()))
            .unwrap_err()
            .contains("dev")
    );
}

#[test]
fn a_new_command_reports_every_import_change_before_the_sandbox_is_made() {
    let fake = Fake::new(
        r#"case "$*" in
    "shell --help") echo "--distro <DISTRO> [possible values: fedora]" ;;
    "image import --help") echo "--wait --list" ;;
    "image import fedora:latest --wait --json")
      echo '{"alias":"fedora-latest","step":"downloading","downloadedBytes":3,"totalBytes":7,"status":"running"}'
      echo '{"alias":"fedora-latest","step":"finishing","status":"succeeded"}' ;;
    "shell dev --distro fedora "*) ;;
    "folder --help") ;;
    *) exit 2 ;;
    esac"#,
    );
    let mut changes = Vec::new();
    let create = Action::Create(sandbox(
        "dev",
        Some(SandboxImage::Download("Fedora", "fedora:latest")),
    ));
    fake.cli()
        .act_with_progress(&create, &mut |job| changes.push(job))
        .unwrap();
    assert_eq!(changes[0].as_ref().unwrap().downloaded_bytes, Some(3));
    assert_eq!(changes[1].as_ref().unwrap().status, "succeeded");
    assert!(changes.last().unwrap().is_none());
    assert_eq!(fake.calls().last().unwrap()[0], "shell");
}

#[test]
fn a_failed_image_wait_reports_the_final_reason_without_a_timestamp() {
    let fake = Fake::new(
        r#"case "$*" in
    "image import --help") echo "--wait --list" ;;
    "image import fedora:latest --wait --json")
      printf '%s\n' '{"alias":"fedora-latest","status":"failed","log":"[10:20:30] import started\n[10:20:31] import failed: connection lost\n\n"}'
      exit 1 ;;
    *) exit 2 ;;
    esac"#,
    );
    let error = fake
        .cli()
        .act(&download("Fedora", "fedora:latest"))
        .unwrap_err();
    assert_eq!(error, "import failed: connection lost");
}

#[test]
fn reopening_the_image_page_matches_only_the_pinned_ubuntu_digest_without_a_kernel_copy() {
    use firecrab_desktop::session::{Jobs, Session};
    use std::sync::Arc;
    let fake = Fake::new(
        r#"case "$*" in
    "image import --help") echo "--wait --list" ;;
    "image list --json") echo '[{"alias":"ubuntu-sha256-0123456789ab","installed":true},{"alias":"ubuntu-sha256-ffffffffffff","installed":true}]' ;;
    "pool list --json") echo '[]' ;;
    "image inspect ubuntu:26.04 --json") echo '{"digest":"sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"}' ;;
    "image import --list --json") echo '[{"reference":"docker.io/library/ubuntu@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef","alias":"ubuntu-sha256-0123456789ab","status":"running","step":"downloading","downloadedBytes":3,"totalBytes":4}]' ;;
    *) exit 2 ;;
    esac"#,
    );
    let mut session = Session::new(Arc::new(fake.cli()), Jobs::Inline, Words::EN);
    session.open_images();
    session.open_images();
    let rows = session.image_rows();
    assert!(rows.iter().any(|row| row.title() == "Ubuntu 26.04"));
    assert!(rows.iter().any(|row| row.title() == "Ubuntu ffffffff"));
    let download = session.imports.get("ubuntu:latest").unwrap();
    assert_eq!(download.title().0, "Ubuntu 26.04");
    assert_eq!(download.meter(Words::EN).fraction, Some(0.75));
    assert_eq!(
        fake.calls()
            .iter()
            .filter(|call| call.get(1).is_some_and(|arg| arg == "inspect"))
            .count(),
        1
    );
}
