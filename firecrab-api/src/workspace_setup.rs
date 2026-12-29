//! Durable, idempotent preparation of an Ubuntu coding VM.
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use axum::Json;
use axum::extract::{Extension, Path, Query, State};
use axum::http::StatusCode;
use firecrab_api_types::{
    CreateMicroNetworkRequest, CreateVmRequest, CreateWorkspaceRequest, EgressPolicy,
    RenameWorkspaceRequest, WorkspaceSetup, WorkspaceSetupPhase as Phase,
    WorkspaceSetupState as Status,
};
use futures_util::FutureExt;
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};
use uuid::Uuid;

use crate::error::AppError;
use crate::extract::ValidatedJson;
use crate::handlers::{micro_networks, vms};
use crate::model::{VmPurpose, VmState};
use crate::server::RequestId;
use crate::state::AppState;

mod image;

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub struct Runtime {
    pub(crate) admission: AsyncMutex<()>,
    networks: AsyncMutex<()>,
    workers: Mutex<HashSet<Uuid>>,
    slots: Semaphore,
}
impl Runtime {
    pub(crate) fn is_busy(&self, job: &SavedSetup) -> bool {
        matches!(job.progress.state, Status::Queued | Status::Running)
            || self
                .workers
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains(&job.progress.id)
    }
}
impl Default for Runtime {
    fn default() -> Self {
        Self {
            admission: AsyncMutex::new(()),
            networks: AsyncMutex::new(()),
            workers: Mutex::new(HashSet::new()),
            slots: Semaphore::new(2),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct SavedSetup {
    pub request: CreateWorkspaceRequest,
    pub progress: WorkspaceSetup,
    pub reserved_network: Uuid,
    #[serde(default)]
    pub image_reference: Option<String>,
    #[serde(default)]
    pub kernel_version: Option<String>,
}

fn failed(request: RequestId) -> AppError {
    AppError::internal(request.0)
}
fn conflict(code: &'static str, message: &'static str, request: RequestId) -> AppError {
    AppError::conflict(code, message, request.0)
}
async fn read(state: &AppState, id: Uuid) -> Result<SavedSetup, AppError> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.workspace_setup(id))
        .await
        .map_err(|_| failed(RequestId(id)))?
        .map_err(|_| failed(RequestId(id)))?
        .ok_or_else(|| AppError::not_found(id))
}
async fn save(state: &AppState, job: &SavedSetup) -> Result<(), AppError> {
    let store = state.store.clone();
    let job = job.clone();
    let id = job.progress.id;
    tokio::task::spawn_blocking(move || store.save_workspace_setup(&job))
        .await
        .map_err(|_| failed(RequestId(id)))?
        .map_err(|_| failed(RequestId(id)))
}
async fn queue_capacity(state: &AppState, request: RequestId) -> Result<(), AppError> {
    let store = state.store.clone();
    let jobs = tokio::task::spawn_blocking(move || store.workspace_setups())
        .await
        .map_err(|_| failed(request))?
        .map_err(|_| failed(request))?;
    if jobs
        .iter()
        .filter(|job| matches!(job.progress.state, Status::Queued | Status::Running))
        .count()
        >= 8
    {
        return Err(conflict(
            "workspace_queue_full",
            "Wait for a workspace to finish preparing before creating another",
            request,
        ));
    }
    Ok(())
}
/// Refuses `name` while a VM has it or a workspace is being prepared with it.
async fn name_free(state: &AppState, name: &str, request: RequestId) -> Result<(), AppError> {
    let vm_has_it = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .any(|vm| vm.name == name);
    let store = state.store.clone();
    let jobs = tokio::task::spawn_blocking(move || store.workspace_setups())
        .await
        .map_err(|_| failed(request))?
        .map_err(|_| failed(request))?;
    let preparing = jobs.iter().any(|job| {
        job.progress.name == name && matches!(job.progress.state, Status::Queued | Status::Running)
    });
    if vm_has_it || preparing {
        return Err(conflict(
            "workspace_name_taken",
            "A VM or a workspace being prepared already has this name",
            request,
        ));
    }
    Ok(())
}
pub async fn list(
    State(state): State<AppState>,
    Extension(request): Extension<RequestId>,
) -> Result<Json<Vec<WorkspaceSetup>>, AppError> {
    let store = state.store.clone();
    let jobs = tokio::task::spawn_blocking(move || store.workspace_setups())
        .await
        .map_err(|_| failed(request))?
        .map_err(|_| failed(request))?;
    Ok(Json(
        jobs.into_iter()
            .take(50)
            .map(|job| progress(&state, job))
            .collect(),
    ))
}
pub async fn get(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<WorkspaceSetup>, AppError> {
    Ok(Json(progress(&state, read(&state, id).await?)))
}

/// Renames a workspace and its VM together. A name is display metadata: the guest
/// hostname, SSH keys, agent sessions and paths all derive from the VM id, so a
/// running VM keeps working. The original create request keeps its name so an
/// explicit retry with the saved settings still matches.
pub async fn rename(
    State(state): State<AppState>,
    Extension(request): Extension<RequestId>,
    Path(id): Path<Uuid>,
    ValidatedJson(input): ValidatedJson<RenameWorkspaceRequest>,
) -> Result<Json<WorkspaceSetup>, AppError> {
    if !vms::valid_vm_name(&input.name) {
        return Err(AppError::validation(
            BTreeMap::from([(
                "name".into(),
                "must be 1-64 ASCII letters, numbers, '.', '_' or '-', starting with a letter or number"
                    .into(),
            )]),
            request.0,
        ));
    }
    // Admission orders this with create/retry and with a worker recording failure.
    let _admission = state.workspace_setups.admission.lock().await;
    let mut job = read(&state, id).await?;
    let preparing = state
        .workspace_setups
        .workers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .contains(&id);
    if preparing || matches!(job.progress.state, Status::Queued | Status::Running) {
        return Err(conflict(
            "workspace_busy",
            "Wait for the workspace to finish preparing before renaming it",
            request,
        ));
    }
    if job.progress.name == input.name {
        return Ok(Json(progress(&state, job)));
    }
    let vm_id = job.progress.vm_id;
    // Start, stop and resource edits hold the same VM lock.
    let _vm = state.lock_vm(vm_id).await;
    let vm = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&vm_id)
        .cloned();
    if let Some(vm) = vm.as_ref() {
        ensure_renamable(&state, vm, request).await?;
    }
    job.progress.name = input.name.clone();
    let store = state.store.clone();
    let saved = job.clone();
    let rename_vm = vm.is_some();
    tokio::task::spawn_blocking(move || store.rename_workspace_setup(&saved, rename_vm))
        .await
        .map_err(|_| failed(request))?
        .map_err(|error| {
            tracing::error!(workspace_id=%id,%error,"failed to rename workspace");
            failed(request)
        })?;
    if let Some(vm) = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&vm_id)
    {
        vm.name = input.name;
    }
    Ok(Json(progress(&state, job)))
}

/// Only a plain AI Sandbox workspace VM in a settled state is renamed here.
async fn ensure_renamable(
    state: &AppState,
    vm: &crate::model::VmRecord,
    request: RequestId,
) -> Result<(), AppError> {
    if vm.purpose != VmPurpose::Instance {
        return Err(managed(request));
    }
    // A boot in progress persists its own snapshot of the record when it finishes.
    if !matches!(
        vm.state,
        VmState::Created | VmState::Stopped | VmState::Error | VmState::Running
    ) {
        return Err(AppError::invalid_state(vm.state, request.0));
    }
    let store = state.store.clone();
    let id = vm.id;
    let owned = tokio::task::spawn_blocking(move || -> Result<bool, ()> {
        Ok(store.sandbox_environment_owns_vm(id).map_err(|_| ())?
            || store.cluster_worker(id).map_err(|_| ())?.is_some()
            || store.vm_has_service_owner(id).map_err(|_| ())?
            || store.stack_binds_vm(id).map_err(|_| ())?)
    })
    .await
    .map_err(|_| failed(request))?
    .map_err(|_| failed(request))?;
    if owned {
        return Err(managed(request));
    }
    Ok(())
}

fn managed(request: RequestId) -> AppError {
    conflict(
        "vm_managed",
        "This VM is managed by another feature; rename it there",
        request,
    )
}

fn progress(state: &AppState, mut job: SavedSetup) -> WorkspaceSetup {
    image::progress(state, &mut job);
    job.progress
}

fn validate(request: &CreateWorkspaceRequest) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    if request.id.is_nil() {
        fields.insert("id".into(), "must not be nil".into());
    }
    // An empty name is chosen later.
    if !request.name.is_empty() && !vms::valid_vm_name(&request.name) {
        fields.insert(
            "name".into(),
            "use up to 64 letters, numbers, '.', '_' or '-', starting with a letter or number"
                .into(),
        );
    }
    if !(1..=32).contains(&request.cpu) {
        fields.insert("cpu".into(), "must be between 1 and 32".into());
    }
    if !(1024..=32768).contains(&request.ram) || !request.ram.is_power_of_two() {
        fields.insert(
            "ram".into(),
            "choose 1024, 2048, 4096, 8192, 16384 or 32768 MiB".into(),
        );
    }
    if !(8..=500).contains(&request.disk_gb) {
        fields.insert("diskGb".into(), "must be between 8 and 500 GiB".into());
    }
    fields
}

/// Query options of `POST /api/workspace-setups`. They stay out of the body
/// because the body is saved, and an older API cannot read a saved record with
/// a field it does not know.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CreateOptions {
    /// Refuse a name that a VM or a preparing workspace already has.
    pub unique_name: bool,
}

/// Identical POST retries inspect the same reservation; only explicit failed-job retries resume it.
pub async fn create(
    State(state): State<AppState>,
    Extension(request): Extension<RequestId>,
    Query(options): Query<CreateOptions>,
    ValidatedJson(input): ValidatedJson<CreateWorkspaceRequest>,
) -> Result<(StatusCode, Json<WorkspaceSetup>), AppError> {
    let fields = validate(&input);
    if !fields.is_empty() {
        return Err(AppError::validation(fields, request.0));
    }
    let _admission = state.workspace_setups.admission.lock().await;
    let store = state.store.clone();
    let id = input.id;
    let previous = tokio::task::spawn_blocking(move || store.workspace_setup(id))
        .await
        .map_err(|_| failed(request))?
        .map_err(|_| failed(request))?;
    let job = if let Some(mut previous) = previous {
        if previous.request != input {
            return Err(conflict(
                "workspace_request_changed",
                "Use the original settings when retrying this workspace",
                request,
            ));
        }
        if previous.progress.state == Status::Failed {
            queue_capacity(&state, request).await?;
            previous.progress.state = Status::Queued;
            previous.progress.error = None;
            save(&state, &previous).await?;
        }
        previous
    } else {
        let name = if input.name.is_empty() {
            format!("workspace-{}", &input.id.simple().to_string()[..8])
        } else {
            input.name.clone()
        };
        if options.unique_name {
            name_free(&state, &name, request).await?;
        }
        queue_capacity(&state, request).await?;
        let job = SavedSetup {
            reserved_network: Uuid::new_v4(),
            image_reference: None,
            kernel_version: None,
            progress: WorkspaceSetup {
                id: input.id,
                vm_id: Uuid::new_v4(),
                name,
                cpu: input.cpu,
                ram: input.ram,
                disk_gb: input.disk_gb,
                micro_network_id: input.micro_network_id,
                storage_root: input.storage_root.clone(),
                state: Status::Queued,
                phase: Phase::Image,
                error: None,
                log: String::new(),
                image_import: None,
            },
            request: input,
        };
        save(&state, &job).await?;
        job
    };
    if job.progress.state != Status::Ready {
        spawn(state.clone(), job.progress.id);
    }
    Ok((StatusCode::ACCEPTED, Json(progress(&state, job))))
}

fn spawn(state: AppState, id: Uuid) {
    if !state
        .workspace_setups
        .workers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id)
    {
        return;
    }
    tokio::spawn(async move {
        let result = std::panic::AssertUnwindSafe(run(&state, id))
            .catch_unwind()
            .await;
        let error = match result {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.redacted().description()),
            Err(_) => Some("Workspace preparation was interrupted. Retry to continue.".into()),
        };
        // A failed job must leave the worker set atomically with respect to explicit retries.
        let _admission = state.workspace_setups.admission.lock().await;
        if let Some(error) = error {
            tracing::warn!(workspace_id=%id,%error,"workspace preparation failed");
            if let Ok(mut job) = read(&state, id).await {
                job.progress.state = Status::Failed;
                job.progress.error = Some(error);
                let _ = save(&state, &job).await;
            }
        }
        state
            .workspace_setups
            .workers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&id);
    });
}
pub async fn recover(state: &AppState) {
    let store = state.store.clone();
    match tokio::task::spawn_blocking(move || store.workspace_setups()).await {
        Ok(Ok(jobs)) => {
            for job in jobs {
                if matches!(job.progress.state, Status::Queued | Status::Running) {
                    spawn(state.clone(), job.progress.id);
                }
            }
        }
        _ => tracing::error!("could not recover workspace preparation jobs"),
    }
}
async fn phase(state: &AppState, job: &mut SavedSetup, phase: Phase) -> Result<(), AppError> {
    job.progress.phase = phase;
    save(state, job).await
}

async fn network(
    state: &AppState,
    job: &mut SavedSetup,
    request: RequestId,
) -> Result<Uuid, AppError> {
    let _guard = state.workspace_setups.networks.lock().await;
    let store = state.store.clone();
    let mut networks = tokio::task::spawn_blocking(move || store.list_micro_networks())
        .await
        .map_err(|_| failed(request))?
        .map_err(|_| failed(request))?;
    if let Some(id) = job.progress.micro_network_id {
        return networks
            .iter()
            .find(|n| n.id == id && n.internet_enabled)
            .map(|n| n.id)
            .ok_or_else(|| {
                conflict(
                    "workspace_network_unavailable",
                    "Select an internet-enabled MicroNetwork and create a new workspace",
                    request,
                )
            });
    }
    networks.sort_by_key(|n| (n.id != job.reserved_network, n.name != "default", n.id));
    if let Some(existing) = networks.iter().find(|n| n.internet_enabled) {
        job.progress.micro_network_id = Some(existing.id);
        save(state, job).await?;
        return Ok(existing.id);
    }
    for prefix in ["172.30", "10.203", "192.168"] {
        for subnet in 240..248 {
            let input = CreateMicroNetworkRequest {
                name: format!(
                    "workspace-{}",
                    &job.reserved_network.simple().to_string()[..8]
                ),
                subnet_cidr: Some(format!("{prefix}.{subnet}.0/24")),
                internet_enabled: true,
                uplink: None,
                ipv6_cidr: None,
                ipv6_address_mode: None,
                dns_mode: Default::default(),
            };
            match micro_networks::create_micro_network_with_id(
                state.clone(),
                request,
                input,
                job.reserved_network,
            )
            .await
            {
                Ok((_, Json(created))) => {
                    job.progress.micro_network_id = Some(created.id);
                    save(state, job).await?;
                    return Ok(created.id);
                }
                Err(error)
                    if error
                        .field_names()
                        .iter()
                        .any(|field| field == "subnetCidr") =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
    }
    Err(conflict(
        "workspace_network_conflict",
        "No automatic network range is available; choose a MicroNetwork in advanced settings",
        request,
    ))
}

async fn run(state: &AppState, id: Uuid) -> Result<(), AppError> {
    let _slot = state
        .workspace_setups
        .slots
        .acquire()
        .await
        .map_err(|_| failed(RequestId(id)))?;
    let mut job = read(state, id).await?;
    if job.progress.state == Status::Ready {
        return Ok(());
    }
    let request = RequestId(id);
    job.progress.state = Status::Running;
    job.progress.error = None;
    phase(state, &mut job, Phase::Image).await?;
    let existing = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&job.progress.vm_id)
        .cloned();
    let alias = if let Some(vm) = existing.as_ref() {
        image::template_alias(&job)?.unwrap_or_else(|| vm.template.clone())
    } else {
        image::prepare(state, &mut job).await?
    };
    let template = state
        .templates
        .resolve_alias(&alias)
        .ok_or_else(|| failed(request))?;
    job.progress.disk_gb = job.progress.disk_gb.max(
        u16::try_from(template.rootfs.length().div_ceil(1024 * 1024 * 1024))
            .map_err(|_| failed(request))?,
    );
    phase(state, &mut job, Phase::Network).await?;
    // Internet is needed for initial provisioning. A retry must respect the
    // user's network selection on an existing sandbox, including isolation.
    let network = match (&existing, job.progress.micro_network_id) {
        (Some(_), Some(id)) => id,
        _ => network(state, &mut job, request).await?,
    };
    phase(state, &mut job, Phase::Create).await?;
    if let Some(vm) = existing {
        if vm.template != alias
            || vm.micro_network_id != network
            || vm.purpose != VmPurpose::Instance
            || vm.name != job.progress.name
            || vm.cpu != job.progress.cpu
            || vm.ram != job.progress.ram
            || vm.disk_gb != job.progress.disk_gb
        {
            return Err(conflict(
                "workspace_vm_changed",
                "The reserved VM settings changed; inspect the existing VM before continuing",
                request,
            ));
        }
        vms::resume_cluster_create(state, vm.id, request).await?;
    } else {
        let _ = vms::create_vm_with_id(
            state.clone(),
            request,
            CreateVmRequest {
                name: job.progress.name.clone(),
                template: alias,
                cpu: job.progress.cpu,
                ram: job.progress.ram,
                disk_gb: job.progress.disk_gb,
                egress_policy: EgressPolicy::Internet,
                micro_network_id: network,
                storage_root: job.progress.storage_root.clone(),
                security_group_id: None,
                block_storages: vec![],
                shell_ids: vec![],
                port_forwards: vec![],
                env: BTreeMap::new(),
            },
            job.progress.vm_id,
        )
        .await?;
    }
    phase(state, &mut job, Phase::Start).await?;
    let vm_state = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&job.progress.vm_id)
        .map(|vm| vm.state)
        .ok_or_else(|| failed(request))?;
    match vm_state {
        VmState::Running => {}
        VmState::Created | VmState::Stopped | VmState::Error => {
            let _ = vms::start_vm(
                State(state.clone()),
                Extension(request),
                Path(job.progress.vm_id.to_string()),
            )
            .await?;
        }
        _ => {
            return Err(conflict(
                "workspace_vm_busy",
                "The VM lifecycle changed; wait for it to settle before retrying",
                request,
            ));
        }
    }
    job.progress.state = Status::Ready;
    phase(state, &mut job, Phase::Complete).await
}
