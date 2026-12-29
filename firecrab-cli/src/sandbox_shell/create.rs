//! Creates a sandbox and follows its preparation in the management VM.

use std::thread;
use std::time::Instant;

use firecrab_api_types::{
    CreateWorkspaceRequest, HostStatusResponse, VmState, WorkspaceSetup,
    WorkspaceSetupPhase as Phase, WorkspaceSetupState as State,
};
use uuid::Uuid;

use super::account::error_lines;
use super::choose::memory_mib;
use super::{Args, Context, Failure, Run, STILL_WORKING, Sandbox, refusal};

const SETUPS: &str = "/api/workspace-setups";

/// Asks for permission unless it is `agreed`, creates the sandbox and follows
/// its preparation. `None` means that the name was taken in the meantime.
pub(super) fn create(
    context: &Context,
    args: &Args,
    name: &str,
    agreed: bool,
    run: &mut Run,
) -> Result<Option<Sandbox>, Failure> {
    let request = CreateWorkspaceRequest {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        cpu: args.cpu.unwrap_or(2),
        ram: args.ram.unwrap_or_else(|| memory_mib(context.memory_mib)),
        disk_gb: args.disk_gb.unwrap_or(16),
        micro_network_id: None,
        storage_root: None,
    };
    enough_space(context, request.disk_gb)?;
    if !agreed {
        context.agree(
            args,
            &question(&request),
            true,
            "No sandbox was created. Nothing was changed.",
        )?;
    }
    match context
        .api
        .client
        .post(&format!("{SETUPS}?uniqueName=true"), &request)
    {
        Ok(setup) => follow(context, setup, run).map(Some),
        Err(error) if refusal::is(&error, "workspace_name_taken") => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn question(request: &CreateWorkspaceRequest) -> String {
    let CreateWorkspaceRequest {
        name,
        cpu,
        ram,
        disk_gb,
        ..
    } = request;
    let cpus = if *cpu == 1 { "CPU" } else { "CPUs" };
    let memory = if ram.is_multiple_of(1024) {
        format!("{} GiB", ram / 1024)
    } else {
        format!("{ram} MiB")
    };
    format!(
        "No sandbox named {name} yet. Create it? (Ubuntu, {cpu} {cpus}, {memory} memory, {disk_gb} GiB disk)"
    )
}

/// The API makes the same check, but only after the image download.
fn enough_space(context: &Context, disk_gb: u16) -> Result<(), Failure> {
    let host: HostStatusResponse = context.api.get("/api/host")?;
    let free = host.disk_available_gib;
    if free > u64::from(disk_gb) {
        return Ok(());
    }
    Err(Failure(format!(
        "Not enough disk space: {free} GiB is free, and a sandbox with a {disk_gb} GiB disk needs more than {disk_gb} GiB. Delete what you do not need, or use a smaller `--disk-gb`."
    )))
}

/// The preparation that is under way and that `wanted` accepts.
pub(super) fn under_way(
    context: &Context,
    wanted: impl Fn(&WorkspaceSetup) -> bool,
) -> Result<Option<WorkspaceSetup>, Failure> {
    let setups: Vec<WorkspaceSetup> = context.api.get(SETUPS)?;
    Ok(setups
        .into_iter()
        .find(|setup| matches!(setup.state, State::Queued | State::Running) && wanted(setup)))
}

/// Shows the steps of a preparation until its VM starts. A preparation of
/// another terminal counts as one of this run.
pub(super) fn follow(
    context: &Context,
    mut setup: WorkspaceSetup,
    run: &mut Run,
) -> Result<Sandbox, Failure> {
    let began = Instant::now();
    let mut shown = "";
    let mut meter = crate::image::Line::default();
    // When the step that is shown began, and whether it was said to take long.
    let (mut since, mut told) = (began, false);
    loop {
        let step = step(setup.phase);
        let download = setup
            .image_import
            .as_ref()
            .filter(|_| setup.phase == Phase::Image && setup.state != State::Failed);
        if let Some(job) = download {
            meter.draw(job);
        } else {
            meter.finish();
        }
        if step != shown && setup.state != State::Failed {
            if download.is_none() || !meter.terminal() {
                (context.say)(step);
            }
            shown = step;
            (since, told) = (Instant::now(), false);
        }
        match setup.state {
            State::Failed => return Err(failed(&setup)),
            State::Ready => break,
            State::Queued | State::Running => {}
        }
        if setup.phase == Phase::Start && boots(context, &setup)? {
            break;
        }
        if began.elapsed() >= context.limit {
            return Err(Failure(with_log(
                format!("`{}` is not ready yet. Its last step: {step}", setup.name),
                &setup,
                "\nRun the same command again to keep waiting.",
            )));
        }
        if download.is_none() && !told && since.elapsed() >= context.notice {
            (context.say)(STILL_WORKING);
            told = true;
        }
        thread::sleep(if download.is_some() {
            context.poll
        } else {
            context.poll * 2
        });
        setup = context
            .api
            .get(&format!("{SETUPS}/{}", setup.id))
            .map_err(|error| refusal::about(&setup.name, error))?;
    }
    run.created = true;
    run.started = true;
    run.booted = true;
    Ok(Sandbox {
        id: setup.vm_id,
        name: setup.name,
    })
}

fn step(phase: Phase) -> &'static str {
    match phase {
        Phase::Image => "Downloading the Ubuntu image…",
        Phase::Network | Phase::Create => "Creating the sandbox…",
        Phase::Start | Phase::Complete => "Starting…",
    }
}

/// The preparation itself starts the VM: before that, a start from here would
/// make it fail. After that, nothing of the preparation is worth a wait.
fn boots(context: &Context, setup: &WorkspaceSetup) -> Result<bool, Failure> {
    let vm = context.vm(setup.vm_id, &setup.name)?;
    Ok(matches!(vm.state, VmState::Starting | VmState::Running))
}

fn failed(setup: &WorkspaceSetup) -> Failure {
    let error = setup.error.as_deref().unwrap_or("The preparation failed.");
    Failure(with_log(
        format!("Could not create `{}`: {error}", setup.name),
        setup,
        "",
    ))
}

/// `text`, the last line of the log when there is one, and `end`. Offline, that
/// line has the error of the registry.
fn with_log(text: String, setup: &WorkspaceSetup, end: &str) -> String {
    let line = error_lines(setup.log.as_bytes())
        .pop()
        .map_or_else(String::new, |line| format!("\n{line}"));
    format!("{text}{line}{end}")
}
