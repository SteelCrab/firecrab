//! Asks a guest to shut itself down before its VMM is stopped.
//!
//! The guest answers with one line and starts only after the host's `go`, so
//! a host that gave up before that leaves the guest untouched.

use std::convert::Infallible;
use std::io;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::time::Instant;
use tracing::Instrument;

use crate::artifacts::VmArtifactPaths;
use crate::firecracker::VmProcess;
use crate::guest_ssh::{VmSshPaths, root_command};
use crate::model::VmRecord;
use crate::oci::provision::GUEST_SHUTDOWN_ENTRY;
use crate::state::{AppState, GuestShutdown};

/// The guest is ready to shut down and waits for `go`.
const READY: &[u8] = b"firecrab_stopping_v1\n";
/// The guest has no shutdown script and only wrote its files to the disk.
const SYNC_ONLY: &[u8] = b"firecrab_sync_only_v1\n";
/// Most the guest may print before its answer, such as a `.bashrc` greeting.
const ANSWER_LIMIT: u64 = 4096;
/// How long a guest that gives no answer is asked again. A VM is `running`
/// up to half a second before its SSH server listens.
const SSH_START_LIMIT: Duration = Duration::from_secs(3);
const RETRY_INTERVAL: Duration = Duration::from_millis(200);
const ENDED_EARLY: &str = "the VM ended before it was asked";

/// Asks the guest to shut itself down and waits for the VM to end, for at
/// most `budget` in total. `false` means the VMM still has to be stopped.
///
/// Call it without the VM's lock, which the exit monitor needs to report the
/// end.
pub(crate) async fn request(
    state: &AppState,
    vm: &VmRecord,
    process: &VmProcess,
    budget: Duration,
) -> bool {
    match state.runtime.guest_shutdown {
        GuestShutdown::Ssh { .. } => {
            ask_over_ssh(state, vm, process, budget)
                .instrument(tracing::info_span!("guest_shutdown", vm_id = %vm.id))
                .await
        }
        #[cfg(test)]
        GuestShutdown::Disabled => false,
        #[cfg(test)]
        GuestShutdown::Console { token, .. } => {
            process.control.input(token).await;
            process.ends_within(budget).await
        }
    }
}

async fn ask_over_ssh(
    state: &AppState,
    vm: &VmRecord,
    process: &VmProcess,
    budget: Duration,
) -> bool {
    let started = Instant::now();
    let prepared = {
        let (state, vm) = (state.clone(), vm.clone());
        tokio::task::spawn_blocking(move || ssh_command(&state, &vm))
    };
    let command = match tokio::time::timeout(budget, prepared).await {
        Ok(Ok(Ok(command))) => command,
        Ok(Ok(Err(error))) => {
            tracing::warn!(%error, "cannot ask the guest to shut down");
            return false;
        }
        Ok(Err(error)) => {
            tracing::warn!(%error, "preparing the guest shutdown failed");
            return false;
        }
        Err(_) => {
            tracing::warn!("preparing the guest shutdown took too long");
            return false;
        }
    };
    let remaining = budget.saturating_sub(started.elapsed());
    converse(command, process.exited.clone(), remaining).await
}

fn ssh_command(state: &AppState, vm: &VmRecord) -> io::Result<Command> {
    let lease = state
        .store
        .active_lease(vm.id)
        .map_err(io::Error::other)?
        .ok_or_else(|| io::Error::other("the VM has no network address"))?;
    let keys = VmSshPaths::from_artifacts(&VmArtifactPaths::for_vm(
        &state.vms_dir_for(&vm.storage_root),
        vm.id,
    ));
    let remote = remote_command(GUEST_SHUTDOWN_ENTRY);
    let mut command = root_command(&keys, lease.ipv4, &keys.dir, Some(&remote))?;
    // Nobody reads it, and the guest could fill an unread pipe.
    command.stderr(Stdio::null());
    Ok(command)
}

/// Runs `entry`, or only `sync` on a guest that does not have it. Wrapped in
/// `/bin/sh -c` because root's login shell may be fish or tcsh.
fn remote_command(entry: &str) -> String {
    format!(
        "/bin/sh -c 'if [ -x {entry} ]; then exec {entry}; fi; sync; echo firecrab_sync_only_v1'"
    )
}

/// Why a guest did not shut itself down.
enum Refusal {
    /// Not a byte came back: its SSH server may not be up yet.
    NoAnswer,
    Final(io::Error),
}

impl From<io::Error> for Refusal {
    fn from(error: io::Error) -> Self {
        Self::Final(error)
    }
}

impl Refusal {
    fn because(reason: &'static str) -> Self {
        Self::Final(io::Error::other(reason))
    }
}

/// Runs `command`, tells a ready guest to go, and waits until `exited`
/// reports the end of the VM. Runs it again for a moment while nothing
/// answers, but never after a guest said anything. Whatever happens takes at
/// most `budget`, and `command`'s process is gone afterwards.
async fn converse(
    mut command: Command,
    mut exited: watch::Receiver<bool>,
    budget: Duration,
) -> bool {
    let started = Instant::now();
    let deadline = started + budget;
    let last_try = deadline.min(started + SSH_START_LIMIT);
    let reason = loop {
        match try_once(&mut command, &mut exited, deadline).await {
            Ok(()) => return true,
            Err(Refusal::Final(reason)) => break reason,
            Err(Refusal::NoAnswer) => {}
        }
        let next_try = Instant::now() + RETRY_INTERVAL;
        if next_try > last_try {
            break io::Error::other("it gave no answer");
        }
        tokio::select! {
            () = tokio::time::sleep_until(next_try) => {}
            Ok(_) = exited.wait_for(|done| *done) => {
                break io::Error::other(ENDED_EARLY);
            }
        }
    };
    tracing::warn!(%reason, "the guest did not shut itself down");
    false
}

async fn try_once(
    command: &mut Command,
    exited: &mut watch::Receiver<bool>,
    deadline: Instant,
) -> Result<(), Refusal> {
    let mut child = command.spawn()?;
    let result = tokio::time::timeout_at(deadline, shut_down(&mut child, exited)).await;
    // `kill_on_drop` alone would leave a zombie behind for a while.
    let _ = child.kill().await;
    result.unwrap_or_else(|_| Err(Refusal::because("it took too long")))
}

async fn shut_down(child: &mut Child, exited: &mut watch::Receiver<bool>) -> Result<(), Refusal> {
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(Refusal::because("the request has no pipes"));
    };
    let mut stdout = BufReader::new(stdout.take(ANSWER_LIMIT));
    tokio::select! {
        ready = wait_until_ready(&mut stdout) => ready?,
        Ok(_) = exited.wait_for(|done| *done) => {
            return Err(Refusal::because(ENDED_EARLY));
        }
    }
    // Both pipes stay open until this returns: ssh must not see the end of
    // its input before it delivered the line, and a guest that still prints
    // something must not die of a closed or full pipe.
    stdin.write_all(b"go\n").await?;
    stdout.get_mut().set_limit(u64::MAX);
    tokio::select! {
        ended = exited.wait_for(|done| *done) => {
            ended.map(drop).map_err(|error| Refusal::Final(io::Error::other(error)))
        }
        never = discard(&mut stdout) => match never {},
    }
}

/// Reads until the guest's answer, which has to be a whole line.
async fn wait_until_ready(stdout: &mut (impl AsyncBufRead + Unpin)) -> Result<(), Refusal> {
    let mut answered = false;
    let mut line = Vec::new();
    while stdout.read_until(b'\n', &mut line).await? > 0 {
        if line == READY {
            return Ok(());
        }
        if line == SYNC_ONLY {
            return Err(Refusal::because(
                "it has no shutdown script and only synced its disks",
            ));
        }
        answered = true;
        line.clear();
    }
    Err(if answered {
        Refusal::because("it gave no known answer")
    } else {
        Refusal::NoAnswer
    })
}

/// Reads `stdout` away and never returns: its end says nothing about the VM.
async fn discard(stdout: &mut (impl AsyncBufRead + Unpin)) -> Infallible {
    let _ = tokio::io::copy_buf(stdout, &mut tokio::io::sink()).await;
    std::future::pending().await
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::process::Stdio;

    use super::*;
    use crate::firecracker::test_support::process_alive as process_exists;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command
            .args(["-c", script])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command
    }

    fn answer_of(entry: &Path) -> String {
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(remote_command(entry.to_str().unwrap()))
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn the_remote_command_answers_with_and_without_the_script() {
        use std::os::unix::fs::PermissionsExt;

        // Not the real script: it could shut down the machine that runs this.
        let directory = tempfile::tempdir().unwrap();
        let entry = directory.path().join("shutdown");
        let without_script = answer_of(&entry);
        std::fs::write(&entry, "#!/bin/sh\necho firecrab_stopping_v1\n").unwrap();
        std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o755)).unwrap();
        let with_script = answer_of(&entry);

        assert_eq!(with_script, "firecrab_stopping_v1\n");
        assert_eq!(without_script, "firecrab_sync_only_v1\n");
        assert_eq!(
            remote_command(GUEST_SHUTDOWN_ENTRY),
            "/bin/sh -c 'if [ -x /etc/firecrab/shutdown ]; then exec /etc/firecrab/shutdown; fi; \
             sync; echo firecrab_sync_only_v1'"
        );
    }

    /// Reports the end of the VM once `received` holds a line, and returns it.
    async fn end_after_answer(received: PathBuf, ended: watch::Sender<bool>) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let answer = std::fs::read_to_string(&received).unwrap_or_default();
            if answer.ends_with('\n') {
                ended.send(true).unwrap();
                return answer;
            }
            if Instant::now() > deadline {
                return answer;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    #[tokio::test]
    async fn a_ready_guest_gets_go_and_is_waited_for() {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("answer");
        let (ended, exited) = watch::channel(false);
        let guest = tokio::spawn(end_after_answer(received.clone(), ended));

        let finished = converse(
            sh(&format!(
                "echo motd; echo firecrab_stopping_v1; read a; echo \"$a\" > '{}'",
                received.display()
            )),
            exited,
            Duration::from_secs(5),
        )
        .await;

        assert!(finished);
        let answer = guest.await.unwrap();
        assert_eq!(answer, "go\n");
    }

    #[tokio::test]
    async fn a_guest_without_the_script_does_not_use_up_the_budget() {
        for script in [
            "echo firecrab_sync_only_v1",
            "echo motd",
            "cat /dev/zero",
            // Only a whole line is an answer.
            "echo x firecrab_stopping_v1",
            "printf firecrab_stopping_v1",
        ] {
            let directory = tempfile::tempdir().unwrap();
            let tries = directory.path().join("tries");
            let (_ended, exited) = watch::channel(false);
            let asked = Instant::now();
            let finished = converse(
                sh(&format!("echo x >> '{}'; {script}", tries.display())),
                exited,
                Duration::from_secs(5),
            )
            .await;
            let elapsed = asked.elapsed();
            assert!(
                !finished && elapsed < Duration::from_secs(2),
                "{script}: {finished} after {elapsed:?}"
            );
            assert_eq!(
                std::fs::read_to_string(&tries).unwrap(),
                "x\n",
                "{script}: a guest that answered is not asked again"
            );
        }
    }

    /// `running` comes before the guest's SSH server listens.
    #[tokio::test]
    async fn a_guest_whose_ssh_server_is_not_up_yet_is_asked_again() {
        let directory = tempfile::tempdir().unwrap();
        let tries = directory.path().join("tries");
        let received = directory.path().join("answer");
        let (ended, exited) = watch::channel(false);
        let guest = tokio::spawn(end_after_answer(received.clone(), ended));

        let finished = converse(
            sh(&format!(
                "echo x >> '{tries}'; [ $(wc -l < '{tries}') -lt 3 ] && exit 255; \
                 echo firecrab_stopping_v1; read a; echo \"$a\" > '{}'",
                received.display(),
                tries = tries.display(),
            )),
            exited,
            Duration::from_secs(10),
        )
        .await;

        assert!(finished);
        assert_eq!(guest.await.unwrap(), "go\n");
        assert_eq!(std::fs::read_to_string(&tries).unwrap(), "x\nx\nx\n");
    }

    #[tokio::test]
    async fn a_guest_without_an_ssh_server_does_not_use_up_the_budget() {
        let (_ended, exited) = watch::channel(false);
        let asked = Instant::now();
        let finished = converse(sh("exit 255"), exited, Duration::from_secs(15)).await;
        let elapsed = asked.elapsed();
        assert!(
            !finished && elapsed > Duration::from_secs(2) && elapsed < Duration::from_secs(6),
            "{finished} after {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn a_vm_that_ends_between_two_tries_is_not_asked_again() {
        let (ended, exited) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(300)).await;
            ended.send(true).unwrap();
            // Keeps the channel open, as the state's process table does.
            tokio::time::sleep(Duration::from_secs(30)).await;
        });
        let asked = Instant::now();
        assert!(!converse(sh("exit 255"), exited, Duration::from_secs(15)).await);
        let elapsed = asked.elapsed();
        assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    }

    /// A closed or full pipe would stop the script in the middle of its work.
    #[tokio::test]
    async fn output_after_the_answer_does_not_disturb_the_shutdown() {
        let directory = tempfile::tempdir().unwrap();
        let received = directory.path().join("answer");
        let (ended, exited) = watch::channel(false);
        let guest = tokio::spawn(end_after_answer(received.clone(), ended));

        let finished = converse(
            sh(&format!(
                "echo firecrab_stopping_v1; read a; sleep 0.1; \
                 head -c 300000 /dev/zero && echo \"$a\" > '{}'",
                received.display()
            )),
            exited,
            Duration::from_secs(5),
        )
        .await;

        assert!(finished);
        assert_eq!(guest.await.unwrap(), "go\n");
    }

    #[tokio::test]
    async fn a_silent_guest_costs_no_more_than_the_budget() {
        for greeting in ["", "echo firecrab_stopping_v1; "] {
            let directory = tempfile::tempdir().unwrap();
            let pidfile = directory.path().join("pid");
            let (_ended, exited) = watch::channel(false);
            let asked = Instant::now();
            let finished = converse(
                sh(&format!(
                    "{greeting}echo $$ > '{}'; exec sleep 30",
                    pidfile.display()
                )),
                exited,
                Duration::from_millis(300),
            )
            .await;
            let elapsed = asked.elapsed();
            assert!(
                !finished
                    && elapsed >= Duration::from_millis(300)
                    && elapsed < Duration::from_secs(2),
                "{greeting:?}: {finished} after {elapsed:?}"
            );
            // A slow machine may end the child before it wrote its id.
            let pid = std::fs::read_to_string(&pidfile).unwrap_or_default();
            if let Ok(pid) = pid.trim().parse() {
                assert!(!process_exists(pid));
            }
        }
    }

    #[tokio::test]
    async fn a_guest_that_ends_before_it_is_asked_is_not_waited_for() {
        let (ended, exited) = watch::channel(false);
        ended.send(true).unwrap();
        let asked = Instant::now();
        assert!(!converse(sh("exec sleep 30"), exited, Duration::from_secs(5)).await);
        assert!(asked.elapsed() < Duration::from_secs(2));
    }
}
