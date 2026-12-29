//! Powers a sandbox on when it is off and waits until its ssh answers.

use std::panic;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::Instant;

use firecrab_api_types::{VmResponse, VmState};

use super::account::{Account, Action, Reply, prepare};
use super::{Context, Failure, Run, STILL_WORKING, Sandbox, refusal};
use crate::api_client::VM_STOP_TIMEOUT;
use crate::micromanager::guest_ssh::Target;
use crate::vm::state_name;

/// The time that a sandbox gives no answer. It ends at the limit of the context.
pub(super) struct Wait<'a> {
    context: &'a Context,
    name: &'a str,
    began: Instant,
    told: bool,
    /// Since when every try was a refused login.
    pub refused_since: Option<Instant>,
}

impl<'a> Wait<'a> {
    pub fn new(context: &'a Context, name: &'a str) -> Self {
        Self {
            context,
            name,
            began: Instant::now(),
            told: false,
            refused_since: None,
        }
    }

    /// Pauses before the next look. `reason` says why the last one was not enough.
    pub fn pause(&mut self, reason: &str) -> Result<(), Failure> {
        let (name, notice) = (self.name, self.context.notice);
        // A guest that boots can refuse a login too, but not for long.
        if !is_refused_login(reason) {
            self.refused_since = None;
        } else if self
            .refused_since
            .get_or_insert_with(Instant::now)
            .elapsed()
            >= notice
        {
            return Err(Failure(format!(
                "`{name}` refuses the login: {reason}\nIts root console: {}",
                self.context.vm_command("console", name)
            )));
        }
        let elapsed = self.began.elapsed();
        if elapsed >= self.context.limit {
            return Err(Failure(format!(
                "`{name}` did not answer in time: {reason}\nBoot messages: {}",
                self.context.vm_command("logs", name)
            )));
        }
        if !self.told && elapsed >= notice {
            self.told = true;
            (self.context.say)(&format!(
                "Still waiting for {name}. Last answer: {reason}\nBoot messages: {}",
                self.context.vm_command("logs", name)
            ));
        }
        thread::sleep(self.context.poll);
        Ok(())
    }
}

/// ssh reached the sandbox, but the keys do not fit.
fn is_refused_login(reason: &str) -> bool {
    ["Permission denied", "Host key verification failed"]
        .iter()
        .any(|text| reason.contains(text))
}

/// Starts or resumes the sandbox when that is needed, and returns the first
/// answer of its account script. It does not wait for the state `running`: ssh
/// answers seconds earlier. Each call has the whole time of one [`Wait`].
pub(super) fn reach(
    context: &Context,
    sandbox: &Sandbox,
    run: &mut Run,
) -> Result<(Target, Account), Failure> {
    let name = &sandbox.name;
    let mut wait = Wait::new(context, name);
    let mut stopping: Option<Instant> = None;
    loop {
        let vm = context.vm(sandbox.id, name)?;
        let mut reason = format!("it is {}.", state_name(vm.state));
        match vm.state {
            VmState::Error if run.started => return Err(did_not_start(context, name)),
            // Another terminal undid what this run did. It is not done twice.
            VmState::Created | VmState::Stopped if run.started => {
                return Err(Failure(format!(
                    "`{name}` was stopped again. Run the same command again. Boot messages: {}",
                    context.vm_command("logs", name)
                )));
            }
            VmState::Paused if run.started => {
                return Err(Failure(format!(
                    "`{name}` was paused again. Run the same command again."
                )));
            }
            VmState::Created | VmState::Stopped | VmState::Error => {
                (context.say)(&format!("Starting `{name}`…"));
                power(context, sandbox, vm.state, run)?;
            }
            VmState::Paused => {
                (context.say)(&format!("Resuming `{name}`…"));
                power(context, sandbox, vm.state, run)?;
            }
            VmState::Stopping => {
                let since = *stopping.get_or_insert_with(|| {
                    (context.say)(&format!("Waiting for `{name}` to stop…"));
                    Instant::now()
                });
                if since.elapsed() >= VM_STOP_TIMEOUT {
                    return Err(Failure(format!(
                        "`{name}` is still stopping. Try again in a moment."
                    )));
                }
            }
            VmState::Pausing | VmState::Resuming => {}
            // A trial kernel can answer SSH and still fail its readiness check.
            VmState::Starting if vm.kernel_updatable == Some(true) => {}
            VmState::Starting | VmState::Running => match context.target(&vm)? {
                None => "it has no address or no SSH keys yet.".clone_into(&mut reason),
                Some(target) => {
                    match prepare(&target, Action::Check, context.account(), run.started)? {
                        Reply::Answer(account) => return Ok((target, account)),
                        Reply::Unreachable(error) => reason = error,
                        Reply::TimedOut => {
                            "it did not answer the account check.".clone_into(&mut reason);
                        }
                    }
                }
            },
        }
        wait.pause(&reason)?;
    }
}

/// Resumes the sandbox when it was `paused` and starts it otherwise. The request
/// is never sent again when its answer was lost: the state says if it worked.
fn power(
    context: &Context,
    sandbox: &Sandbox,
    before: VmState,
    run: &mut Run,
) -> Result<(), Failure> {
    let name = &sandbox.name;
    let boots = before != VmState::Paused;
    let action = if boots { "start" } else { "resume" };
    let answer = context
        .api
        .client
        .post_empty::<VmResponse>(&format!("/api/vms/{}/{action}", sandbox.id));
    if let Err(error) = answer {
        let lost = refusal::is_lost(&error);
        if !lost && !refusal::is(&error, "invalid_state") {
            return Err(refusal::about(name, error));
        }
        match context.vm(sandbox.id, name)?.state {
            VmState::Starting | VmState::Running => {}
            VmState::Resuming if lost && !boots => {}
            VmState::Error if lost && boots => return Err(did_not_start(context, name)),
            _ if lost => return Err(refusal::about(name, error)),
            // Another terminal was faster: look again and decide again.
            _ => return Ok(()),
        }
    }
    run.started = true;
    run.booted |= boots;
    Ok(())
}

fn did_not_start(context: &Context, name: &str) -> Failure {
    Failure(format!(
        "`{name}` did not start. Boot messages: {}",
        context.vm_command("logs", name)
    ))
}

/// Stops the sandbox. The next [`reach`] starts it again.
pub(super) fn stop(context: &Context, sandbox: &Sandbox) -> Result<(), Failure> {
    let path = format!("/api/vms/{}/stop", sandbox.id);
    let answer = context
        .api
        .client
        .post_empty_at_least::<VmResponse>(&path, VM_STOP_TIMEOUT);
    let Err(error) = answer else {
        return Ok(());
    };
    let name = &sandbox.name;
    let stops = if refusal::is_lost(&error) {
        let state = context.vm(sandbox.id, name)?.state;
        matches!(state, VmState::Stopping | VmState::Stopped)
    } else {
        // Another terminal stops or restarts it.
        refusal::is(&error, "invalid_state")
    };
    if stops {
        Ok(())
    } else {
        Err(refusal::about(name, error))
    }
}

/// Runs the script that adds the account. All its runs since `began` share one
/// time limit. `None` means that the connection was lost: look at the sandbox
/// again before the next try. The script may run again, because it holds a lock
/// and finishes what it began.
pub(super) fn add_account(
    context: &Context,
    sandbox: &Sandbox,
    target: &Target,
    began: Instant,
    told: &mut bool,
    probe_internet: bool,
) -> Result<Option<Account>, Failure> {
    let left = context.install.saturating_sub(began.elapsed());
    if !left.is_zero() {
        let action = Action::Create(left);
        match prepare_aloud(context, target, action, told, probe_internet)? {
            Reply::Answer(account) => return Ok(Some(account)),
            Reply::Unreachable(_) => {
                thread::sleep(context.poll);
                return Ok(None);
            }
            Reply::TimedOut => {}
        }
    }
    Err(Failure(format!(
        "The installation in `{}` took too long. Run the same command again.",
        sandbox.name
    )))
}

/// [`prepare`] blocks, perhaps for minutes. It runs beside this thread, which
/// says once that it goes on: `say` cannot leave this thread.
fn prepare_aloud(
    context: &Context,
    target: &Target,
    action: Action,
    told: &mut bool,
    probe_internet: bool,
) -> Result<Reply, Failure> {
    let wanted = context.account();
    thread::scope(|scope| {
        let (running, ended) = mpsc::channel::<()>();
        let call = scope.spawn(move || {
            // Dropped when the call ends, also by a panic.
            let _running = running;
            prepare(target, action, wanted, probe_internet)
        });
        if !*told && ended.recv_timeout(context.notice) == Err(RecvTimeoutError::Timeout) {
            *told = true;
            (context.say)(STILL_WORKING);
        }
        call.join()
            .unwrap_or_else(|panic| panic::resume_unwind(panic))
    })
}
