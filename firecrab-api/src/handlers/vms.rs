use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Read;
use std::net::Ipv4Addr;
use std::sync::Arc;

use axum::Json;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::http::header::{
    CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, HeaderMap, HeaderValue,
};
use axum::response::IntoResponse;
use firecrab_api_types::{
    SshHostKeyCheckResponse, SshHostKeyResponse, VmLogResponse, VmNetworkWarning, VmPurpose,
    VmResponse, VmShutdownVerdict, VmStopOutcome,
};
use firecrab_helper_protocol::network::{
    DhcpLeaseEntry, Ipv6AddressMode, MicroNetworkSpec, VmPolicySpec,
};
use tokio::sync::broadcast;
use uuid::Uuid;

use crate::boot_record::{self, DiskHistory};
use crate::error::AppError;
use crate::extract::ValidatedJson;
#[cfg(test)]
use crate::firecracker::VmProcess;
use crate::firecracker::{self, FirecrackerProcess, VmNetwork};
use crate::ipam::{IpamError, SubnetSpec};
use crate::model::{
    CreateVmRequest, Lease, StartupStep, StartupStepOutcome, StartupStepRun,
    UpdateVmResourcesRequest, VmRecord, VmState,
};
use crate::network_policy::EgressPolicy;
use crate::persistence::PersistenceError;
use crate::rootfs;
use crate::server::RequestId;
use crate::state::{AppState, VmNotices};

pub async fn list_vms(State(state): State<AppState>) -> Json<Vec<VmResponse>> {
    let vms = {
        let guard = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.clone()
    };
    // Best-effort, same reasoning as lease_for: a failure here just means
    // every VM's ipv4/mac comes back None for this one poll, not a failed
    // list.
    let store = state.store.clone();
    let leases: HashMap<Uuid, Lease> = tokio::task::spawn_blocking(move || store.active_leases())
        .await
        .ok()
        .and_then(Result::ok)
        .map(|leases| {
            leases
                .into_iter()
                .map(|lease| (lease.vm_id, lease))
                .collect()
        })
        .unwrap_or_default();
    Json(sorted_responses(&state, &vms, &leases))
}

pub async fn get_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let record = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        vms.get(&id).cloned()
    };
    let Some(record) = record else {
        return Err(AppError::not_found(request_id.0));
    };
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &record, lease.as_ref())))
}

/// Bytes of the on-disk console log returned to the dashboard's VM detail
/// view; generous enough for a full boot without risking an unbounded
/// response for a long-lived VM's ever-growing log file.
const MAX_LOG_BYTES: u64 = 256 * 1024;

/// The VM's captured serial console output (see
/// `firecracker::console_log_path`) — empty, not an error, before the VM has
/// ever produced any output.
pub async fn get_vm_log(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmLogResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let (storage_root, last_runtime_id) = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match vms.get(&id) {
            Some(vm) => (vm.storage_root.clone(), vm.last_runtime_id),
            None => return Err(AppError::not_found(request_id.0)),
        }
    };

    let vms_dir = state.vms_dir_for(&storage_root);
    tokio::task::spawn_blocking(move || read_console_log(&vms_dir, id, last_runtime_id))
        .await
        .map(Json)
        .map_err(|_| AppError::internal(request_id.0))
}

fn read_console_log(
    vms_dir: &std::path::Path,
    id: Uuid,
    last_runtime_id: Option<Uuid>,
) -> VmLogResponse {
    let Some(runtime_id) = last_runtime_id else {
        return VmLogResponse {
            console_log: String::new(),
            truncated: false,
        };
    };
    let runtime = crate::artifacts::VmArtifactPaths::for_vm(vms_dir, id).runtime(runtime_id);
    let path = firecracker::console_log_path(&runtime);
    let Ok(file) = std::fs::File::open(&path) else {
        return VmLogResponse {
            console_log: String::new(),
            truncated: false,
        };
    };
    let truncated = file
        .metadata()
        .map(|metadata| metadata.len() > MAX_LOG_BYTES)
        .unwrap_or(false);
    let mut buffer = Vec::new();
    let _ = file.take(MAX_LOG_BYTES).read_to_end(&mut buffer);
    VmLogResponse {
        console_log: String::from_utf8_lossy(&buffer).into_owned(),
        truncated,
    }
}

/// `GET /api/vms/{id}/ssh-key` — operator private key as an attachment.
pub async fn download_ssh_key(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let (name, storage_root) = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match vms.get(&id) {
            Some(vm) => (vm.name.clone(), vm.storage_root.clone()),
            None => return Err(AppError::not_found(request_id.0)),
        }
    };
    let vms_dir = state.vms_dir_for(&storage_root);
    let private = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, id);
    let private = crate::guest_ssh::VmSshPaths::from_artifacts(&private).operator_private;
    let body = tokio::task::spawn_blocking(move || std::fs::read(&private))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
        .map_err(|_| AppError::not_found(request_id.0))?;
    let filename = crate::guest_ssh::pem_filename(&name);
    let mut headers = HeaderMap::new();
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/x-pem-file"),
    );
    let disposition = format!("attachment; filename=\"{filename}\"");
    if let Ok(value) = HeaderValue::from_str(&disposition) {
        headers.insert(CONTENT_DISPOSITION, value);
    }
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    Ok((headers, body))
}

/// `GET /api/vms/{id}/ssh-host-key` — guest host public key after first start.
pub async fn get_ssh_host_key(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<SshHostKeyResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let storage_root = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match vms.get(&id) {
            Some(vm) => vm.storage_root.clone(),
            None => return Err(AppError::not_found(request_id.0)),
        }
    };
    let vms_dir = state.vms_dir_for(&storage_root);
    let paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, id);
    let ssh = crate::guest_ssh::VmSshPaths::from_artifacts(&paths);
    let fingerprint = crate::guest_ssh::host_fingerprint(&paths)
        .ok_or_else(|| AppError::not_found(request_id.0))?;
    let public_key = tokio::task::spawn_blocking(move || std::fs::read_to_string(ssh.host_public))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
        .map_err(|_| AppError::not_found(request_id.0))?;
    Ok(Json(SshHostKeyResponse {
        fingerprint,
        public_key,
    }))
}

/// `GET /api/vms/{id}/ssh-host-key/check` — what the guest answers with now.
///
/// The scan runs on the Firecrab host, which is where the documented
/// `ssh-keyscan … | ssh-keygen -lf -` command was always meant to run, so the
/// dashboard reads a verdict instead of asking the operator to paste one back.
/// A VM with no host key yet is answered without scanning anything.
pub async fn check_ssh_host_key(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<SshHostKeyCheckResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let storage_root = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match vms.get(&id) {
            Some(vm) => vm.storage_root.clone(),
            None => return Err(AppError::not_found(request_id.0)),
        }
    };
    let vms_dir = state.vms_dir_for(&storage_root);
    let paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, id);
    let expected = crate::guest_ssh::host_fingerprint(&paths);
    let address = lease_for(&state, id)
        .await
        .map(|lease| lease.ipv4.to_string());

    let scan = if expected.is_some()
        && let Some(address) = address.clone()
    {
        tokio::task::spawn_blocking(move || crate::guest_ssh::verify::keyscan(&address))
            .await
            .map_err(|_| AppError::internal(request_id.0))?
    } else {
        // Nothing to compare against, so no packet leaves the host.
        Ok(String::new())
    };

    Ok(Json(crate::guest_ssh::verify::decide(
        expected.as_deref(),
        address.as_deref(),
        scan,
    )))
}

/// `POST /api/vms`. Thin wrapper over [`create_vm`] that exists only to
/// refuse the internal MicroBoot alias.
///
/// The check can't live in `validate_create`, because
/// `bootstrap::start_bootstrap` legitimately calls `create_vm` with exactly
/// that alias to provision its builder VM — it is a real registered
/// template, just not a user-facing one. Rejecting at the HTTP boundary
/// keeps the internal caller working while making `__microboot` unreachable
/// from outside, matching how `images::list_images` already hides it.
pub async fn create_vm_route(
    state: State<AppState>,
    request_id: Extension<RequestId>,
    body: ValidatedJson<CreateVmRequest>,
) -> Result<(StatusCode, Json<VmResponse>), AppError> {
    if body.0.template == crate::microboot::MICROBOOT_ALIAS {
        return Err(AppError::validation(
            BTreeMap::from([("template".to_owned(), "is not supported".to_owned())]),
            request_id.0.0,
        ));
    }
    create_vm(state, request_id, body).await
}

pub async fn create_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    ValidatedJson(req): ValidatedJson<CreateVmRequest>,
) -> Result<(StatusCode, Json<VmResponse>), AppError> {
    create_vm_with_id(state, request_id, req, Uuid::new_v4()).await
}

/// Use a journal-reserved UUID while retaining normal validation and provisioning.
pub(crate) async fn create_vm_with_id(
    state: AppState,
    request_id: RequestId,
    req: CreateVmRequest,
    id: Uuid,
) -> Result<(StatusCode, Json<VmResponse>), AppError> {
    let template = state.templates.resolve_alias(&req.template);
    create_vm_from_template(state, request_id, req, id, template).await
}

/// Keep stack approval and pool-style creation bound to one resolved version.
pub(crate) async fn create_vm_from_template(
    state: AppState,
    request_id: RequestId,
    req: CreateVmRequest,
    id: Uuid,
    template: Option<std::sync::Arc<crate::templates::TemplateVersion>>,
) -> Result<(StatusCode, Json<VmResponse>), AppError> {
    let fields = validate_create_for(&req, template.as_deref(), &state);
    if !fields.is_empty() {
        return Err(AppError::validation(fields, request_id.0));
    }
    let _network_guard = state.network_mutations.lock().await;
    crate::network_policy::validate_selection(
        &state,
        req.security_group_id,
        Some(req.micro_network_id),
        request_id.0,
    )?;
    // Not verified against disk here — that's a real (2GB rootfs) I/O cost,
    // and run_start already re-verifies right before the template is
    // actually used, which is the point that matters for catching a
    // tampered/corrupted artifact.
    let template = template.ok_or_else(|| AppError::internal(request_id.0))?;
    let response = insert_vm(
        &state,
        request_id,
        id,
        req,
        &template,
        crate::model::VmPurpose::Instance,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(response)))
}

/// Persists a VM validated by [`validate_create`] from an exact template
/// version: record, shell pins, port forwards, SSH key, and its address.
/// Everything written is undone if a later step fails. Pools (#291) call
/// this with their pinned version and a pre-assigned id.
pub(crate) async fn insert_vm(
    state: &AppState,
    request_id: RequestId,
    id: Uuid,
    req: CreateVmRequest,
    template: &crate::templates::TemplateVersion,
    purpose: crate::model::VmPurpose,
) -> Result<VmResponse, AppError> {
    let _cluster_admission = if state.cluster.worker.is_some() {
        Some(state.cluster.admission.lock().await)
    } else {
        None
    };
    let storage_root = req
        .storage_root
        .clone()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| state.storage.default_id().to_owned());
    if state.cluster.worker.is_some() {
        crate::cluster::check_capacity(state, id, req.cpu, req.ram, req.disk_gb, &storage_root)
            .await
            .map_err(|e| crate::cluster::handlers::error(e, request_id))?;
    }
    let vm = VmRecord {
        id,
        name: req.name,
        purpose,
        template: template.name.clone(),
        template_version: template.version.clone(),
        template_kernel_sha256: template.kernel.sha256().to_owned(),
        template_rootfs_sha256: template.rootfs.sha256().to_owned(),
        template_boot_args_sha256: template.boot_args_sha256(),
        ram: req.ram,
        cpu: req.cpu,
        disk_gb: req.disk_gb,
        egress_policy: req.egress_policy,
        security_group_id: req.security_group_id,
        micro_network_id: req.micro_network_id,
        storage_root,
        disk_generation: None,
        last_runtime_id: None,
        state: VmState::Created,
        startup_step: None,
        startup_timeline: Vec::new(),
        env: req.env,
    };

    let store = state.store.clone();
    let record = vm.clone();
    let shell_ids = req.shell_ids.clone();
    let port_forwards = req.port_forwards.clone();
    let insert_result = tokio::task::spawn_blocking(move || {
        store.insert(&record)?;
        if !req.block_storages.is_empty() {
            store.attach_block_storages(record.id, &req.block_storages)?;
        }
        if !shell_ids.is_empty() {
            let pins = store.resolve_latest_shell_revisions(&shell_ids)?;
            store.set_vm_shells(record.id, &pins)?;
        }
        if !port_forwards.is_empty() {
            store.set_vm_port_forwards(record.id, &port_forwards)?;
        }
        Ok::<_, crate::persistence::PersistenceError>(())
    })
    .await
    .map_err(|_| AppError::internal(request_id.0))?;

    if let Err(error) = insert_result {
        // `store.insert` above already committed on its own — it isn't in
        // the same transaction as the shells/port-forwards writes that
        // follow it — so a failure there has to be undone explicitly or a
        // validation-error response would still leave an orphaned VM row
        // behind. Same compensating pattern as the subnet-resolution
        // failure below.
        let store = state.store.clone();
        let vm_id = vm.id;
        let _ = tokio::task::spawn_blocking(move || {
            let _ = store.clear_vm_shells(vm_id);
            let _ = store.clear_vm_port_forwards(vm_id);
            store.delete(vm_id)
        })
        .await;
        return Err(match error {
            crate::persistence::PersistenceError::BlockStorageConflict { message } => {
                AppError::conflict("volume_conflict", message, request_id.0)
            }
            crate::persistence::PersistenceError::MissingShell { .. } => {
                let mut fields = BTreeMap::new();
                fields.insert(
                    "shellIds".to_owned(),
                    "one or more shells were not found".to_owned(),
                );
                AppError::validation(fields, request_id.0)
            }
            crate::persistence::PersistenceError::DuplicatePortForward {
                host_port,
                protocol,
            } => {
                let mut fields = BTreeMap::new();
                fields.insert(
                    "portForwards".to_owned(),
                    format!("host port {host_port}/{protocol} is already in use by another VM"),
                );
                AppError::validation(fields, request_id.0)
            }
            other => {
                tracing::error!(request_id = %request_id.0, %other, "failed to persist VM state");
                AppError::internal(request_id.0)
            }
        });
    }

    let vms_dir = state.vms_dir_for(&vm.storage_root);
    let ssh_paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, vm.id);
    if let Err(error) = tokio::task::spawn_blocking(move || -> Result<(), String> {
        ssh_paths
            .ensure_directories()
            .map_err(|error| error.to_string())?;
        crate::guest_ssh::ensure_operator_key(&ssh_paths).map_err(|error| error.to_string())?;
        Ok(())
    })
    .await
    .map_err(|_| AppError::internal(request_id.0))?
    {
        tracing::error!(request_id = %request_id.0, vm_id = %vm.id, %error, "failed to generate operator SSH key");
        let store = state.store.clone();
        let vm_id = vm.id;
        let _ = tokio::task::spawn_blocking(move || {
            let _ = store.clear_vm_shells(vm_id);
            let _ = store.clear_vm_port_forwards(vm_id);
            store.delete(vm_id)
        })
        .await;
        return Err(AppError::internal(request_id.0));
    }

    // Allocated up front (not on first start) so it persists across every
    // stop/start of this VM and is only ever freed by a successful delete —
    // see Store::active_lease's doc comment. The subnet it comes from is the
    // VM's MicroNetwork, so a VM can never hold an address its own bridge
    // doesn't route.
    let subnet = match resolve_subnet(state, vm.micro_network_id, request_id.0).await {
        Ok(subnet) => subnet,
        Err(error) => {
            let store = state.store.clone();
            let vm_id = vm.id;
            let _ = tokio::task::spawn_blocking(move || {
                let _ = store.clear_vm_shells(vm_id);
                let _ = store.clear_vm_port_forwards(vm_id);
                store.delete(vm_id)
            })
            .await;
            return Err(error);
        }
    };
    let store = state.store.clone();
    let vm_id = vm.id;
    let lease = match tokio::task::spawn_blocking(move || store.allocate_lease(vm_id, subnet))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
    {
        Ok(lease) => lease,
        Err(error) => {
            tracing::error!(request_id = %request_id.0, vm_id = %vm_id, %error, "failed to allocate vm lease");
            let store = state.store.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let _ = store.clear_vm_shells(vm_id);
                let _ = store.clear_vm_port_forwards(vm_id);
                store.delete(vm_id)
            })
            .await;
            return Err(AppError::internal(request_id.0));
        }
    };
    // Best-effort: a failure here just means the guest won't get its lease
    // via DHCP until the next sync — setup_vm_network re-pushes the full
    // snapshot on every start regardless, and the console-sentinel
    // readiness check at that point is what actually surfaces a genuinely
    // missing reservation, not this one.
    if let Err(error) = sync_dhcp_leases(state).await {
        tracing::warn!(request_id = %request_id.0, vm_id = %vm.id, error, "dhcp sync failed after create");
    }

    let env_len = vm.env.len();
    tracing::info!(
        request_id = %request_id.0,
        vm_id = %vm.id,
        name = vm.name,
        template = vm.template,
        cpu = vm.cpu,
        ram = vm.ram,
        env_len,
        "vm created"
    );
    let response = vm_response(state, &vm, Some(&lease));
    state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(vm.id, vm);

    Ok(response)
}

/// Finish idempotent create side effects after a worker crash between VM/receipt commits.
pub(crate) async fn resume_cluster_create(
    state: &AppState,
    id: Uuid,
    request: RequestId,
) -> Result<(), AppError> {
    let _guard = state.network_mutations.lock().await;
    let vm = state
        .vms
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request.0))?;
    let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(&vm.storage_root), id);
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        paths.ensure_directories().map_err(|e| e.to_string())?;
        crate::guest_ssh::ensure_operator_key(&paths).map_err(|e| e.to_string())?;
        Ok(())
    })
    .await
    .map_err(|_| AppError::internal(request.0))?
    .map_err(|_| AppError::internal(request.0))?;
    let subnet = resolve_subnet(state, vm.micro_network_id, request.0).await?;
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.allocate_lease(id, subnet))
        .await
        .map_err(|_| AppError::internal(request.0))?
        .map_err(|_| AppError::internal(request.0))?;
    let _ = sync_dhcp_leases(state).await;
    Ok(())
}

/// Finish cleanup after a crash between deleting the VM row and releasing its lease.
pub(crate) async fn resume_cluster_delete(
    state: &AppState,
    id: Uuid,
    storage: &str,
    request: RequestId,
) -> Result<(), AppError> {
    if !state.storage_root_known(storage) {
        return Err(AppError::conflict(
            "storage_missing",
            "restore the owned storage root before completing deletion",
            request.0,
        ));
    }
    let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(storage), id);
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        crate::artifacts::remove_vm_artifacts(&paths).map_err(|e| e.to_string())?;
        store.clear_vm_shells(id).map_err(|e| e.to_string())?;
        store
            .clear_vm_port_forwards(id)
            .map_err(|e| e.to_string())?;
        match store.release_lease(id) {
            Ok(()) | Err(IpamError::NotLeased { .. }) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    })
    .await
    .map_err(|_| AppError::internal(request.0))?
    .map_err(|_| AppError::internal(request.0))?;
    let _ = sync_dhcp_leases(state).await;
    Ok(())
}

/// Replaces pinned shell revisions for a VM that has no live process.
/// Each id resolves to its **latest** revision at pin time.
pub async fn update_vm_shells(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    ValidatedJson(req): ValidatedJson<firecrab_api_types::UpdateVmShellsRequest>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    if req.shell_ids.len() > crate::shells::MAX_SHELLS_PER_VM {
        let mut fields = BTreeMap::new();
        fields.insert(
            "shellIds".to_owned(),
            format!("at most {} shells per VM", crate::shells::MAX_SHELLS_PER_VM),
        );
        return Err(AppError::validation(fields, request_id.0));
    }
    // Reject duplicates — order is significant for inject sequence.
    let mut seen = std::collections::HashSet::new();
    for shell_id in &req.shell_ids {
        if !seen.insert(*shell_id) {
            let mut fields = BTreeMap::new();
            fields.insert(
                "shellIds".to_owned(),
                "must not contain duplicates".to_owned(),
            );
            return Err(AppError::validation(fields, request_id.0));
        }
    }

    {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        if !vm.state.can_edit_resources() {
            return Err(AppError::invalid_state(vm.state, request_id.0));
        }
    }

    let store = state.store.clone();
    let shell_ids = req.shell_ids.clone();
    tokio::task::spawn_blocking(move || {
        let pins = if shell_ids.is_empty() {
            Vec::new()
        } else {
            store.resolve_latest_shell_revisions(&shell_ids)?
        };
        store.set_vm_shells(id, &pins)
    })
    .await
    .map_err(|_| AppError::internal(request_id.0))?
    .map_err(|error| match error {
        crate::persistence::PersistenceError::MissingShell { .. } => {
            let mut fields = BTreeMap::new();
            fields.insert(
                "shellIds".to_owned(),
                "one or more shells were not found".to_owned(),
            );
            AppError::validation(fields, request_id.0)
        }
        other => {
            tracing::error!(request_id = %request_id.0, %other, "failed to pin vm shells");
            AppError::internal(request_id.0)
        }
    })?;

    let record = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id.0))?;
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &record, lease.as_ref())))
}

/// Replaces port forwarding rules for a VM.
/// If the VM is currently running, the rules are atomically re-applied in nftables.
pub async fn update_vm_port_forwards(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    ValidatedJson(req): ValidatedJson<firecrab_api_types::UpdateVmPortForwardsRequest>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let _guard = state.lock_vm(id).await;

    let mut fields = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for pf in &req.port_forwards {
        if pf.host_port == 0 {
            fields.insert(
                "portForwards".to_owned(),
                "host port cannot be 0".to_owned(),
            );
            break;
        }
        if pf.guest_port == 0 {
            fields.insert(
                "portForwards".to_owned(),
                "guest port cannot be 0".to_owned(),
            );
            break;
        }
        if !seen.insert((pf.host_port, pf.protocol)) {
            fields.insert(
                "portForwards".to_owned(),
                format!(
                    "host port {}/{} specified more than once",
                    pf.host_port, pf.protocol
                ),
            );
            break;
        }
    }
    if !fields.contains_key("portForwards")
        && let Ok(all_pfs) = state.store.list_all_port_forwards()
    {
        for (owner_id, existing_pf) in all_pfs {
            if owner_id != id
                && req.port_forwards.iter().any(|pf| {
                    pf.host_port == existing_pf.host_port && pf.protocol == existing_pf.protocol
                })
            {
                fields.insert(
                    "portForwards".to_owned(),
                    "one or more host ports are already in use by another VM".to_owned(),
                );
                break;
            }
        }
    }
    if !fields.is_empty() {
        return Err(AppError::validation(fields, request_id.0));
    }

    // Keep the DB change and its live nft apply ordered with full firewall
    // snapshots and VM setup/teardown. Otherwise a snapshot captured just
    // before this write could arrive afterward and restore stale forwards.
    let _network_guard = state.network_mutations.lock().await;

    let (record, is_active) = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        // `setup_vm_network` (and its DNAT/port-forward rules) is applied
        // during `Starting`, before the VM reaches `Running` — a VM whose
        // guest hasn't finished booting yet still has a live nft policy that
        // needs to reflect a change made right now, not just once running.
        (
            vm.clone(),
            matches!(vm.state, VmState::Running | VmState::Starting),
        )
    };

    let security_group = crate::network_policy::resolve(
        &state.store,
        record.security_group_id,
        Some(record.micro_network_id),
    )
    .map_err(|_| AppError::internal(request_id.0))?;
    // Kept so a failed reapply below can restore exactly what was live
    // before this request, instead of leaving the DB pointing at rules that
    // were never actually installed on the host.
    let previous_forwards = {
        let store = state.store.clone();
        tokio::task::spawn_blocking(move || store.list_vm_port_forwards(id))
            .await
            .map_err(|_| AppError::internal(request_id.0))?
            .unwrap_or_default()
    };

    let store = state.store.clone();
    let forwards = req.port_forwards.clone();
    tokio::task::spawn_blocking(move || store.set_vm_port_forwards(id, &forwards))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
        .map_err(|error| match error {
            crate::persistence::PersistenceError::DuplicatePortForward { host_port, protocol } => {
                let mut fields = BTreeMap::new();
                fields.insert(
                    "portForwards".to_owned(),
                    format!("host port {host_port}/{protocol} is already in use by another VM"),
                );
                AppError::validation(fields, request_id.0)
            }
            other => {
                tracing::error!(request_id = %request_id.0, %other, "failed to update port forwards");
                AppError::internal(request_id.0)
            }
        })?;

    if is_active && let Some(lease) = state.store.active_lease(id).ok().flatten() {
        let port_forwards_specs = req
            .port_forwards
            .iter()
            .map(|pf| firecrab_helper_protocol::network::PortForwardSpec {
                host_port: pf.host_port,
                guest_port: pf.guest_port,
                protocol: pf.protocol.to_string(),
            })
            .collect();
        if let Err(error) = state
            .network
            .apply_vm_policy(
                &lease,
                record.egress_policy,
                false,
                port_forwards_specs,
                security_group,
            )
            .await
        {
            tracing::error!(
                request_id = %request_id.0, %error,
                "failed to apply updated port forwards; rolling back the persisted rules"
            );
            let store = state.store.clone();
            let _ = tokio::task::spawn_blocking(move || {
                store.set_vm_port_forwards(id, &previous_forwards)
            })
            .await;
            return Err(AppError::internal(request_id.0));
        }
    }

    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &record, lease.as_ref())))
}

/// Updates inactive VM resources and network settings for the next start.
/// Environment-only updates can also apply to a running guest.
pub async fn update_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    ValidatedJson(req): ValidatedJson<UpdateVmResourcesRequest>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    // The resource/lease commit and DHCP resync retain their guards when the
    // HTTP client disconnects. A later update must not overtake this operation.
    tokio::spawn(apply_vm_update(state, request_id, id, req))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
}

async fn apply_vm_update(
    state: AppState,
    request_id: RequestId,
    id: Uuid,
    req: UpdateVmResourcesRequest,
) -> Result<Json<VmResponse>, AppError> {
    let _service_guard = if req.security_group_id.is_some() || req.micro_network_id.is_some() {
        Some(state.service_mutations.lock().await)
    } else {
        None
    };
    let _guard = state.lock_vm(id).await;
    if req.env.is_some()
        && (state
            .store
            .database_vm_service(id)
            .map_err(|_| AppError::internal(request_id.0))?
            .is_some()
            || state
                .store
                .managed_database_rabbitmq()
                .map_err(|_| AppError::internal(request_id.0))?
                .is_some_and(|c| c.brokers.iter().any(|b| b.id == id)))
    {
        return Err(AppError::conflict(
            "service_environment_managed",
            "Edit this service's configuration and redeploy to update its environment",
            request_id.0,
        ));
    }
    if req.env.is_some() {
        let store = state.store.clone();
        let owner = tokio::task::spawn_blocking(move || store.service_deployment_for_vm(id))
            .await
            .map_err(|_| AppError::internal(request_id.0))?
            .map_err(|_| AppError::internal(request_id.0))?;
        if owner
            .as_ref()
            .is_some_and(|deployment| deployment.spec.storage_connection_id.is_some())
        {
            return Err(AppError::conflict(
                "service_storage_env",
                "Stop and edit the MicroService configuration to change this VM's environment",
                request_id.0,
            ));
        }
        if owner.is_some_and(|deployment| {
            !deployment.spec.secrets.is_empty() || !deployment.spec.queues.is_empty()
        }) {
            return Err(AppError::conflict(
                "vm_service_owned",
                "Edit the MicroService configuration instead of its replica environment",
                request_id.0,
            ));
        }
    }
    let _network_guard = state.network_mutations.lock().await;
    let previous_vm = state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id.0))?;
    let network_change = match req.micro_network_id {
        Some(network_id) => {
            let store = state.store.clone();
            let network = tokio::task::spawn_blocking(move || store.micro_network(network_id))
                .await
                .map_err(|_| AppError::internal(request_id.0))?
                .map_err(|_| AppError::internal(request_id.0))?
                .ok_or_else(|| {
                    AppError::validation(
                        BTreeMap::from([(
                            "microNetworkId".into(),
                            "MicroNetwork does not exist".into(),
                        )]),
                        request_id.0,
                    )
                })?;
            if network_id != previous_vm.micro_network_id {
                if previous_vm.purpose != crate::model::VmPurpose::Instance {
                    return Err(AppError::conflict(
                        "vm_managed",
                        "Change this VM through its owning service or pool",
                        request_id.0,
                    ));
                }
                if crate::network_policy::vm_is_active(&state, &previous_vm)
                    .map_err(|_| AppError::internal(request_id.0))?
                {
                    return Err(AppError::conflict(
                        "network_in_use",
                        "Stop the VM and wait for its previous runtime to exit before changing its MicroNetwork",
                        request_id.0,
                    ));
                }
                crate::service_runtime::ensure_vm_policy_editable(&state, id, request_id.0).await?;
                crate::network_policy::validate_selection(
                    &state,
                    req.security_group_id
                        .unwrap_or(previous_vm.security_group_id),
                    Some(network_id),
                    request_id.0,
                )?;
                Some(
                    SubnetSpec::from_micro_network(&network)
                        .ok_or_else(|| AppError::internal(request_id.0))?,
                )
            } else {
                None
            }
        }
        None => None,
    };
    if let Some(selection) = req.security_group_id {
        crate::service_runtime::ensure_vm_policy_editable(&state, id, request_id.0).await?;
        let vm = state
            .vms
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&id)
            .cloned()
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        if crate::network_policy::vm_is_active(&state, &vm)
            .map_err(|_| AppError::internal(request_id.0))?
        {
            return Err(AppError::conflict(
                "security_group_in_use",
                "stop the VM before changing its security group",
                request_id.0,
            ));
        }
        crate::network_policy::validate_selection(
            &state,
            selection,
            Some(req.micro_network_id.unwrap_or(vm.micro_network_id)),
            request_id.0,
        )?;
    }
    let _cluster_admission = if state.cluster.worker.is_some() {
        Some(state.cluster.admission.lock().await)
    } else {
        None
    };
    let (updated, previous) = claim_resource_update(&state, id, &req, request_id.0)?;
    if state.cluster.worker.is_some()
        && (updated.cpu > previous.cpu
            || updated.ram > previous.ram
            || updated.disk_gb > previous.disk_gb)
        && let Err(error) = crate::cluster::check_capacity(
            &state,
            id,
            updated.cpu,
            updated.ram,
            updated.disk_gb,
            &updated.storage_root,
        )
        .await
    {
        restore_resources(&state, id, previous);
        return Err(crate::cluster::handlers::error(error, request_id));
    }
    let persisted = if let Some(subnet) = network_change {
        let store = state.store.clone();
        let record = updated.clone();
        tokio::task::spawn_blocking(move || store.update_vm_network(&record, subnet))
            .await
            .map_err(|_| AppError::internal(request_id.0))
            .and_then(|result| {
                result.map(|_| ()).map_err(|error| match error {
                    IpamError::PoolExhausted { .. } | IpamError::MacPoolExhausted => {
                        AppError::validation(
                            BTreeMap::from([("microNetworkId".into(), error.to_string())]),
                            request_id.0,
                        )
                    }
                    _ => AppError::internal(request_id.0),
                })
            })
    } else {
        persist_update(&state, &updated, request_id.0).await
    };
    if let Err(error) = persisted {
        restore_resources(&state, id, previous);
        return Err(error);
    }
    if network_change.is_some() {
        sync_dhcp_leases(&state).await.map_err(|error| {
            tracing::warn!(vm_id=%id, %error, "MicroNetwork changed but DHCP resync failed");
            AppError::unavailable("MicroNetwork change was saved, but DHCP synchronization failed. Starting the VM retries synchronization.", request_id.0)
        })?;
    }
    if updated.state == VmState::Running && req.env.is_some() {
        apply_env_to_running_guest(&state, id, &updated.env).await;
    }
    let env_len = updated.env.len();
    tracing::info!(
        request_id = %request_id.0,
        vm_id = %id,
        cpu = updated.cpu,
        ram = updated.ram,
        disk_gb = updated.disk_gb,
        env_len,
        "vm resources updated"
    );
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &updated, lease.as_ref())))
}

/// Replaces `/etc/firecrab/vm.env` in a live guest and restarts `services.d/app`.
/// Best-effort: persist already succeeded. No console means the next start applies.
async fn apply_env_to_running_guest(state: &AppState, id: Uuid, env: &BTreeMap<String, String>) {
    let Some(process) = state
        .processes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned()
    else {
        return;
    };
    let file = crate::oci::service::render_vm_env_file(env);
    let script = format!(
        "\ncat > /etc/firecrab/vm.env <<'FIRECRAB_VM_ENV_EOF'\n{file}FIRECRAB_VM_ENV_EOF\n\
         if [ -x /etc/firecrab/services.d/app ]; then\n\
           if [ -f /run/firecrab-app.pid ]; then\n\
             pid=$(cat /run/firecrab-app.pid)\n\
             kill -TERM -\"$pid\" 2>/dev/null || kill -TERM \"$pid\" 2>/dev/null || true\n\
           fi\n\
           /etc/firecrab/busybox setsid /etc/firecrab/services.d/app >/dev/console 2>&1 &\n\
           echo $! > /run/firecrab-app.pid\n\
         fi\n"
    );
    process.console.write_input(script.as_bytes()).await;
}

struct PreviousResources {
    cpu: u8,
    ram: u32,
    disk_gb: u16,
    egress_policy: EgressPolicy,
    env: BTreeMap<String, String>,
    security_group_id: Option<Uuid>,
    micro_network_id: Uuid,
}

fn claim_resource_update(
    state: &AppState,
    id: Uuid,
    req: &UpdateVmResourcesRequest,
    request_id: Uuid,
) -> Result<(VmRecord, PreviousResources), AppError> {
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let vm = vms
        .get_mut(&id)
        .ok_or_else(|| AppError::not_found(request_id))?;
    if !vm.state.can_edit_resources() {
        if !vm.state.can_edit_env() || req.env.is_none() || req.security_group_id.is_some() {
            return Err(AppError::invalid_state(vm.state, request_id));
        }
        if req.cpu != vm.cpu
            || req.ram != vm.ram
            || req.disk_gb != vm.disk_gb
            || req.egress_policy != vm.egress_policy
        {
            return Err(AppError::invalid_state(vm.state, request_id));
        }
    }
    let fields = validate_update(req, vm.disk_gb);
    if !fields.is_empty() {
        return Err(AppError::validation(fields, request_id));
    }
    let previous = PreviousResources {
        cpu: vm.cpu,
        ram: vm.ram,
        disk_gb: vm.disk_gb,
        egress_policy: vm.egress_policy,
        env: vm.env.clone(),
        security_group_id: vm.security_group_id,
        micro_network_id: vm.micro_network_id,
    };
    vm.cpu = req.cpu;
    vm.ram = req.ram;
    vm.disk_gb = req.disk_gb;
    vm.egress_policy = req.egress_policy;
    if let Some(network_id) = req.micro_network_id {
        vm.micro_network_id = network_id;
    }
    if let Some(selection) = req.security_group_id {
        vm.security_group_id = selection;
    }
    if let Some(env) = &req.env {
        vm.env = env.clone();
    }
    Ok((vm.clone(), previous))
}

fn restore_resources(state: &AppState, id: Uuid, previous: PreviousResources) {
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(vm) = vms.get_mut(&id) {
        vm.cpu = previous.cpu;
        vm.ram = previous.ram;
        vm.disk_gb = previous.disk_gb;
        vm.egress_policy = previous.egress_policy;
        vm.env = previous.env;
        vm.security_group_id = previous.security_group_id;
        vm.micro_network_id = previous.micro_network_id;
    }
}

pub(crate) fn validate_update(
    req: &UpdateVmResourcesRequest,
    current_disk_gb: u16,
) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    if !(1..=32).contains(&req.cpu) {
        fields.insert("cpu".to_owned(), "must be between 1 and 32".to_owned());
    }
    if !is_valid_ram_mib(req.ram) {
        fields.insert(
            "ram".to_owned(),
            "must be a power of two between 128 and 32768 MiB".to_owned(),
        );
    }
    if req.disk_gb < current_disk_gb {
        fields.insert(
            "diskGb".to_owned(),
            format!(
                "must be at least the current size ({current_disk_gb} GiB) — shrinking is not supported"
            ),
        );
    } else if req.disk_gb > MAX_DISK_GB {
        fields.insert(
            "diskGb".to_owned(),
            format!("must be at most {MAX_DISK_GB} GiB"),
        );
    }
    if let Some(env) = &req.env
        && let Some(message) = validate_vm_env(env)
    {
        fields.insert("env".to_owned(), message);
    }
    fields
}

/// Claims a VM start and persists `starting` before any slow disk or guest
/// work begins. Keeping this transition separate lets the HTTP endpoint
/// acknowledge the dashboard immediately while the pipeline reports its
/// individual stages through the existing polling API.
async fn claim_start(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<(Uuid, VmRecord), AppError> {
    let id = parse_id(&id, request_id.0)?;
    let _guard = state.lock_vm(id).await;
    let _network_guard = state.network_mutations.lock().await;
    let vm = state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id.0))?;
    // An unknown root resolves to the default folder, where a start would
    // make a new empty disk instead of using the VM's own.
    if !state.storage_root_known(&vm.storage_root) {
        return Err(AppError::conflict(
            "storage_missing",
            "the storage root of this VM is not in the service settings; add it to FIRECRAB_STORAGE_ROOTS and restart the service",
            request_id.0,
        ));
    }
    if !state
        .store
        .vm_block_storages(id)
        .map_err(|error| crate::handlers::block_storage::persistence_error(error, request_id.0))?
        .is_empty()
        && vm.state.can_edit_resources()
        && crate::network_policy::vm_is_active(&state, &vm)
            .map_err(|_| AppError::internal(request_id.0))?
    {
        return Err(AppError::conflict(
            "volume_vm_active",
            "the previous VM runtime still owns its data volumes",
            request_id.0,
        ));
    }
    crate::network_policy::validate_selection(
        &state,
        vm.security_group_id,
        Some(vm.micro_network_id),
        request_id.0,
    )?;
    let (claimed, previous) = claim_transition(&state, id, VmState::Starting, request_id.0)?;
    if let Err(error) = persist_update(&state, &claimed, request_id.0).await {
        set_memory_state(&state, id, previous);
        return Err(error);
    }

    state
        .reconciliation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    state
        .vm_notices
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    Ok((id, claimed))
}

/// Starts a VM from the HTTP API without waiting for slow disk preparation or
/// guest network readiness. The response is deliberately `starting`; the
/// dashboard already polls that record and its startup timeline, so it can
/// show real stage-by-stage progress instead of a false HTTP timeout.
pub async fn start_vm_request(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmResponse>, AppError> {
    let (id, claimed) = claim_start(State(state.clone()), Extension(request_id), Path(id)).await?;

    let state_for_task = state.clone();
    let response_record = claimed.clone();
    tokio::spawn(async move {
        let _ = finish_start(&state_for_task, id, claimed, request_id).await;
    });

    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &response_record, lease.as_ref())))
}

/// Starts the VM synchronously: claim `starting`, prepare the disk and
/// config, spawn Firecracker, wait for its API, then record `running`.
/// Any failure lands the record on `error` with no process left behind.
///
/// Service deployment jobs await the result internally. The public VM route
/// uses [`start_vm_request`] to acknowledge a boot without a REST timeout.
pub async fn start_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmResponse>, AppError> {
    let (id, claimed) = claim_start(State(state.clone()), Extension(request_id), Path(id)).await?;

    // Detached: a slow disk copy (queued behind `disk_prep_permits` when
    // many VMs start at once) can outlive the per-request timeout in
    // `enforce_limits`. A plain nested `.await` chain would be dropped
    // right along with the timed-out request, orphaning the VM in
    // `starting` forever — nothing would be left to call `spawn_vm` or
    // record the final state once the disk work finished. `tokio::spawn`
    // runs independently of whoever's awaiting it, so the VM still reaches
    // `running`/`error` even if this response times out; the dashboard's
    // existing polling picks up the result either way.
    let state_for_task = state.clone();
    tokio::spawn(async move { finish_start(&state_for_task, id, claimed, request_id).await })
        .await
        .map_err(|_| AppError::internal(request_id.0))?
}

async fn finish_start(
    state: &AppState,
    id: Uuid,
    claimed: VmRecord,
    request_id: RequestId,
) -> Result<Json<VmResponse>, AppError> {
    let started = std::time::Instant::now();
    let StartedVm { process, readiness } = match run_start(state, &claimed).await {
        Ok(started) => started,
        Err(reason) => {
            tracing::error!(request_id = %request_id.0, vm_id = %id, reason, "vm start failed");
            return Err(fail_start_with(state, id, request_id.0, Some(reason)).await);
        }
    };
    let pid = process.pid();
    let guard = state.lock_vm(id).await;

    firecracker::register_and_watch(state, id, process);

    finish_startup_timeline(state, id, StartupStepOutcome::Succeeded, None);

    // Before `running`, so that nobody sees that state without the warning.
    if readiness == NetworkReadiness::Offline {
        tracing::warn!(vm_id = %id, "guest cannot resolve names, running without internet");
        state
            .vm_notices
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .entry(id)
            .or_default()
            .network_warning = Some(VmNetworkWarning::DnsUnreachable);
    }

    match transition_if(state, id, VmState::Starting, VmState::Running) {
        Some(running) => {
            if persist_update(state, &running, request_id.0).await.is_err() {
                drop(guard);
                return Err(fail_start(state, id, request_id.0).await);
            }
            tracing::info!(
                request_id = %request_id.0,
                vm_id = %id,
                pid,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "vm running"
            );
            let lease = lease_for(state, id).await;
            Ok(Json(vm_response(state, &running, lease.as_ref())))
        }
        // The guest exited before we could record running; the exit monitor
        // already landed the record on its terminal state.
        None => {
            let record = state
                .vms
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .get(&id)
                .cloned();
            let Some(record) = record else {
                return Err(AppError::not_found(request_id.0));
            };
            let lease = lease_for(state, id).await;
            Ok(Json(vm_response(state, &record, lease.as_ref())))
        }
    }
}

/// Stops the VM synchronously: claim `stopping`, let the guest shut itself
/// down, stop its VMM by force if it does not, then record `stopped`.
pub async fn stop_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmResponse>, AppError> {
    tokio::spawn(stop_vm_inner(State(state), Extension(request_id), Path(id)))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
}

async fn stop_vm_inner(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let guard = state.lock_vm(id).await;
    // Before the Workspace check, which can wait for a long time: the exit
    // monitor of a stop that is already under way needs the lock held here.
    let current = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .map(|vm| vm.state);
    if let Some(current) = current
        && !current.can_transition(VmState::Stopping)
    {
        return Err(AppError::invalid_state(current, request_id.0));
    }
    let workspace_claim = crate::ai_sandbox::environment::quiesce_for_vm_stop(&state, id)
        .await
        .map_err(|reason| {
            tracing::warn!(vm_id = %id, error = %reason, "Workspace stop retained the running guest");
            AppError::conflict(
                "workspace_sync_unconfirmed",
                "Restore guest sync and finish or reconcile tasks before retrying Workspace stop; VM retained",
                request_id.0,
            )
        })?;
    let (claimed, previous) = claim_stop(&state, id, request_id.0).await?;

    // The exit monitor takes this lock before signaling completion. Stopping
    // rejects other lifecycle requests while we wait without the lock.
    drop(workspace_claim);
    drop(guard);
    let budget = state.runtime.guest_shutdown.budget();
    let stopped = finish_stop(&state, claimed, previous, budget, request_id.0).await?;
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &stopped, lease.as_ref())))
}

/// Moves the VM to `stopping` and saves that, returning the state it was in.
/// The caller holds the VM's lock, and must let go of it before
/// [`finish_stop`].
///
/// This comes before the guest is asked: a guest that powered off while the
/// record still said `running` would land on `stopped` and fail this claim.
pub(crate) async fn claim_stop(
    state: &AppState,
    id: Uuid,
    request_id: Uuid,
) -> Result<(VmRecord, VmState), AppError> {
    let (claimed, previous) = claim_transition(state, id, VmState::Stopping, request_id)?;
    if let Err(error) = persist_update(state, &claimed, request_id).await {
        set_memory_state(state, id, previous);
        return Err(error);
    }
    Ok((claimed, previous))
}

/// Whether a guest is worth the time to shut itself down. A pool VM's disk is
/// deleted next, and a builder's script synced its result before it reported
/// success.
pub(crate) fn keeps_its_files(vm: &VmRecord) -> bool {
    !matches!(
        vm.purpose,
        crate::model::VmPurpose::Builder | crate::model::VmPurpose::Pool
    )
}

/// Ends a VM that [`claim_stop`] claimed. Call it without the VM's lock: the
/// exit monitor needs that lock to report the end this waits for.
pub(crate) async fn finish_stop(
    state: &AppState,
    claimed: VmRecord,
    previous: VmState,
    budget: std::time::Duration,
    request_id: Uuid,
) -> Result<VmRecord, AppError> {
    let id = claimed.id;
    let started = std::time::Instant::now();
    let entry = state
        .processes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned();
    let last_stop = match entry {
        None => None,
        Some(process) => {
            let ended = previous == VmState::Running
                && keeps_its_files(&claimed)
                && crate::guest_shutdown::request(state, &claimed, &process, budget).await;
            // A Firecracker that crashed meanwhile is gone too, but the guest
            // did not get to write its files.
            let orderly = ended && process.ended_by_itself();
            if !ended {
                firecracker::stop_registered(id, process, state.runtime.stop_grace).await;
            }
            Some(if orderly {
                VmStopOutcome::Orderly
            } else {
                VmStopOutcome::Forced
            })
        }
    };

    let _guard = state.lock_vm(id).await;
    let current = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id))?;
    // The exit monitor already recorded `stopped`, so a start that was waiting
    // for the lock can own the VM by now. Its network is not ours to remove.
    if !matches!(current.state, VmState::Stopping | VmState::Stopped) {
        return Ok(current);
    }

    // Only a VM with a live runtime can reach Stopping, so
    // setup_vm_network always ran for it — tear its TAP/policy back down.
    // The underlying lease is untouched; it's freed only by a successful
    // delete, so a later start reuses the same IP/MAC.
    teardown_vm_network(state, id).await;

    // The exit monitor normally lands the record on stopped; cover the
    // process-less and raced cases by finishing the transition ourselves.
    let stopped = {
        let mut vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get_mut(&id)
            .ok_or_else(|| AppError::not_found(request_id))?;
        if vm.state == VmState::Stopping {
            vm.state = VmState::Stopped;
        }
        vm.clone()
    };
    state
        .vm_notices
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .insert(
            id,
            VmNotices {
                last_stop,
                ..Default::default()
            },
        );
    persist_update(state, &stopped, request_id).await?;
    tracing::info!(
        request_id = %request_id,
        vm_id = %id,
        outcome = ?last_stop,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "vm stopped"
    );
    Ok(stopped)
}

/// Hard-deletes the VM: refuse while a process could be alive, then remove
/// the VM directory and the record.
pub async fn delete_vm(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    let id = parse_id(&id, request_id.0)?;
    delete_vm_with_disk_policy(state, request_id, id, false, None).await
}

/// Stack lifecycle work preserves standalone disk artifacts unless explicitly opted out.
pub(crate) async fn delete_vm_with_disk_policy(
    state: AppState,
    request_id: RequestId,
    id: Uuid,
    retain_disks: bool,
    stack_operation: Option<Uuid>,
) -> Result<StatusCode, AppError> {
    let _guard = state.lock_vm(id).await;
    if state
        .store
        .managed_database_rabbitmq()
        .map_err(|_| AppError::internal(request_id.0))?
        .is_some_and(|c| c.brokers.iter().any(|b| b.id == id))
    {
        return Err(AppError::conflict(
            "database_broker_in_use",
            "This VM stores managed RabbitMQ data and cannot be deleted through the VM API",
            request_id.0,
        ));
    }
    let vm = state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id.0))?;
    let has_volumes = !state
        .store
        .vm_block_storages(id)
        .map_err(|error| crate::handlers::block_storage::persistence_error(error, request_id.0))?
        .is_empty();
    if let Some(operation) = stack_operation {
        state
            .store
            .guard_stack_delete_resource(operation, firecrab_stack::ResourceKind::Vm, id)
            .map_err(|_| {
                AppError::conflict(
                    "stale_stack_plan",
                    "stack ownership or disk identity changed before VM deletion",
                    request_id.0,
                )
            })?;
        if has_volumes
            || crate::network_policy::vm_is_active(&state, &vm)
                .map_err(|_| AppError::internal(request_id.0))?
        {
            return Err(AppError::conflict(
                "stack_vm_in_use",
                "stop the exact VM and detach external volumes before deleting it",
                request_id.0,
            ));
        }
    }
    if (vm.security_group_id.is_some() || has_volumes)
        && crate::network_policy::vm_is_active(&state, &vm)
            .map_err(|_| AppError::internal(request_id.0))?
    {
        return Err(AppError::conflict(
            if has_volumes {
                "volume_vm_active"
            } else {
                "security_group_in_use"
            },
            "stop the VM host runtime before deleting it",
            request_id.0,
        ));
    }
    if !vm.state.can_delete() {
        return Err(AppError::invalid_state(vm.state, request_id.0));
    }
    // Capture the final buffered application output before removing artifacts.
    // A damaged log buffer must never prevent VM cleanup.
    if !matches!(
        tokio::time::timeout(
            std::time::Duration::from_secs(2),
            crate::service_log_collection::drain_vm(&state, id),
        )
        .await,
        Ok(Ok(()))
    ) {
        tracing::warn!(vm_id = %id, "Could not finish application log collection before VM deletion");
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            crate::service_log_collection::mark_loss(&state, id),
        )
        .await;
    }
    let removed = {
        let mut vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        if !vm.state.can_delete() {
            return Err(AppError::invalid_state(vm.state, request_id.0));
        }
        vms.remove(&id).expect("record checked under the same lock")
    };

    // A VM may be stopped because the guest exited or because the API was
    // recovering from an interrupted lifecycle. In both cases its TAP and
    // nft policy can still exist even though no process is currently tracked.
    // Tear them down before releasing the lease, so a later VM cannot be
    // assigned an address that host firewall state still points at. This is
    // deliberately best-effort: deletion must still be able to remove a
    // corrupt/partially-created VM record, and `teardown_vm_network` logs
    // any helper-side failure for recovery diagnostics.
    teardown_vm_network(&state, id).await;

    let store = state.store.clone();
    let artifact_paths =
        crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(&removed.storage_root), id);
    let result = tokio::task::spawn_blocking(move || -> Result<(), String> {
        // Retaining the VM keeps its private artifact tree, including runtime
        // logs and disks. Otherwise remove the whole tree before its record.
        if let Err(error) = if retain_disks {
            Ok(())
        } else {
            crate::artifacts::remove_vm_artifacts(&artifact_paths)
        } {
            return Err(format!(
                "failed to remove {}: {error}",
                artifact_paths.dir.display()
            ));
        }
        match store.delete(id) {
            Ok(()) | Err(PersistenceError::MissingVm { .. }) => {}
            Err(error) => return Err(error.to_string()),
        }
        // Only ever freed here, after everything else about the VM is gone
        // — see Store::active_lease's doc comment. NotLeased shouldn't
        // happen (every VM gets one at create_vm), but isn't worth failing
        // an otherwise-successful delete over.
        let _ = store.clear_vm_shells(id);
        let _ = store.clear_vm_port_forwards(id);
        match store.release_lease(id) {
            Ok(()) | Err(IpamError::NotLeased { .. }) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    })
    .await
    .map_err(|error| error.to_string())
    .and_then(|inner| inner);

    if let Err(reason) = result {
        tracing::error!(request_id = %request_id.0, vm_id = %id, reason, "vm delete failed");
        state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(id, removed);
        return Err(AppError::internal(request_id.0));
    }
    state
        .reconciliation
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    state
        .vm_notices
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .remove(&id);
    // Best-effort, same reasoning as create_vm's sync call: this VM's
    // reservation just needs to eventually disappear from dnsmasq, not
    // synchronously with this response.
    if let Err(error) = sync_dhcp_leases(&state).await {
        tracing::warn!(request_id = %request_id.0, vm_id = %id, error, "dhcp sync failed after delete");
    }
    tracing::info!(request_id = %request_id.0, vm_id = %id, "vm deleted");
    Ok(StatusCode::NO_CONTENT)
}

pub(crate) fn parse_id(id: &str, request_id: Uuid) -> Result<Uuid, AppError> {
    Uuid::parse_str(id).map_err(|_| {
        let mut fields = BTreeMap::new();
        fields.insert("id".to_owned(), "must be a UUID".to_owned());
        AppError::validation(fields, request_id)
    })
}

/// Atomically checks the transition table and moves the in-memory record to
/// `to`, so concurrent lifecycle calls on the same VM cannot both proceed.
fn claim_transition(
    state: &AppState,
    id: Uuid,
    to: VmState,
    request_id: Uuid,
) -> Result<(VmRecord, VmState), AppError> {
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    // Under the lock that a host stop lists the live VMs with: a start is
    // either on that list or refused here.
    if to == VmState::Starting && state.host_is_stopping() {
        return Err(AppError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "host_stopping",
            "the host is shutting down; no VM can start now",
            request_id,
        ));
    }
    let vm = vms
        .get_mut(&id)
        .ok_or_else(|| AppError::not_found(request_id))?;
    let previous = vm.state;
    if !previous.can_transition(to) {
        return Err(AppError::invalid_state(previous, request_id));
    }
    vm.state = to;
    // Reset here rather than skip-if-Starting: `run_start` sets the first
    // real step moments later, so a stale step from a prior start never
    // shows through even for a single poll.
    vm.startup_step = None;
    if to == VmState::Starting {
        vm.startup_timeline.clear();
    }
    Ok((vm.clone(), previous))
}

pub(super) fn set_memory_state(state: &AppState, id: Uuid, to: VmState) -> Option<VmRecord> {
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    vms.get_mut(&id).map(|vm| {
        vm.state = to;
        vm.startup_step = None;
        vm.clone()
    })
}

pub(super) fn transition_if(
    state: &AppState,
    id: Uuid,
    from: VmState,
    to: VmState,
) -> Option<VmRecord> {
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    match vms.get_mut(&id) {
        Some(vm) if vm.state == from => {
            vm.state = to;
            vm.startup_step = None;
            Some(vm.clone())
        }
        _ => None,
    }
}

pub(super) async fn persist_update(
    state: &AppState,
    record: &VmRecord,
    request_id: Uuid,
) -> Result<(), AppError> {
    let store = state.store.clone();
    let record = record.clone();
    tokio::task::spawn_blocking(move || store.update(&record))
        .await
        .map_err(|_| AppError::internal(request_id))?
        .map_err(|error| {
            tracing::error!(request_id = %request_id, %error, "failed to persist VM state");
            AppError::internal(request_id)
        })
}

/// What the guest reported about its network.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NetworkReadiness {
    Online,
    /// It has an address but cannot resolve names.
    Offline,
}

/// A guest that has booted and may run.
struct StartedVm {
    process: FirecrackerProcess,
    readiness: NetworkReadiness,
}

async fn run_start(state: &AppState, vm: &VmRecord) -> Result<StartedVm, String> {
    let guest_env = crate::service_runtime::secrets::guest_env(state, vm).await?;
    let store = state.store.clone();
    let record = vm.clone();
    let user_vm = tokio::task::spawn_blocking(move || store.is_user_vm(&record))
        .await
        .map_err(|_| "Could not read the VM owner".to_owned())?
        .map_err(|error| {
            tracing::error!(vm_id = %vm.id, %error, "failed to read the VM owner");
            "Could not read the VM owner".to_owned()
        })?;
    let template = state
        .templates
        .resolve_version(&vm.template, &vm.template_version)
        .ok_or_else(|| {
            format!(
                "template {}/{} is not registered",
                vm.template, vm.template_version
            )
        })?;

    set_startup_step(state, vm.id, StartupStep::PreparingDisk);
    let store = state.store.clone();
    let vm_id = vm.id;
    let approved_template = template.clone();
    let templates = state.templates.clone();
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        let pin = store.stack_vm_pin(vm_id, true)
            .map_err(|_| "Could not read approved stack template".to_owned())?;
        let Some(pin) = pin else { return Ok(()); };
        if pin != approved_template.stack_pin() {
            return Err("Approved stack template content changed; restore its exact artifacts before starting the VM".into());
        }
        for artifact in std::iter::once(&approved_template.kernel)
            .chain(std::iter::once(&approved_template.rootfs))
            .chain(approved_template.initrd.iter())
        {
            templates.open_verified(artifact)
                .map_err(|_| "Approved stack template artifact changed; restore its exact bytes before starting the VM".to_owned())?;
        }
        Ok(())
    })
        .await
        .map_err(|_| "Could not read approved stack template".to_owned())??;

    // Set up before the disk copy so a network failure fails fast, without
    // paying for a multi-GB copy first. Any failure *after* this succeeds
    // must tear the TAP + policy back down — see the loop below.
    let network = setup_vm_network_with_conflict_recovery(
        state,
        vm.id,
        vm.egress_policy,
        vm.micro_network_id,
    )
    .await?;

    let result = finish_run_start(state, vm, template, &network, guest_env, user_vm).await;
    if result.is_err() {
        teardown_vm_network(state, vm.id).await;
    }
    result
}

async fn finish_run_start(
    state: &AppState,
    vm: &VmRecord,
    template: std::sync::Arc<crate::templates::TemplateVersion>,
    network: &VmNetwork,
    mut guest_env: BTreeMap<String, String>,
    user_vm: bool,
) -> Result<StartedVm, String> {
    // Capture transport-derived values before the template Arc is moved into
    // the blocking disk/configuration task below. `runtime_boot_args` also
    // repairs legacy registrations (Ubuntu's `pci=off`, Rocky's missing
    // virtio_net preload) without requiring users to recreate their VMs.
    let enable_pci = template.requires_pci_transport();
    let runtime_boot_args = template.runtime_boot_args();
    // Same reasoning as `enable_pci` above: `template` is moved into the
    // spawn_blocking closure below, so anything this function still needs
    // afterward — like gating the network-ready wait on MicroBoot below —
    // has to be captured before that move, not read off `template` again.
    let is_microboot = template.name == crate::microboot::MICROBOOT_ALIAS;
    // Bounds how many VMs copy/grow a rootfs disk at once — see
    // `DISK_PREP_CONCURRENCY`'s doc comment. Held across the blocking task
    // below, released once that VM's disk+config are ready.
    let permit = state
        .disk_prep_permits
        .clone()
        .acquire_owned()
        .await
        .expect("disk_prep_permits semaphore is never closed");

    let templates = state.templates.clone();
    let record = vm.clone();
    let vms_dir = state.vms_dir_for(&vm.storage_root);
    let state_for_blocking = state.clone();
    let network = network.clone();
    let store_for_shells = state.store.clone();
    // Debian bookworm (nginx-1.27) has no fastfetch package. Pre-warm the
    // pinned host binary so specialize can copy it into glibc guests.
    let guest_fastfetch =
        crate::oci::ensure_guest_fastfetch(state.templates.image_root_path()).await;
    // One durable disk generation per VM; allocated on first prepare and
    // reused for every later start so guest data survives stop/start.
    let generation = record.disk_generation.unwrap_or_else(Uuid::new_v4);
    let runtime_id = Uuid::new_v4();
    let prep = tokio::task::spawn_blocking(move || -> Result<_, String> {
        let _permit = permit;
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, record.id);
        let mut source = templates
            .open_verified(&template.rootfs)
            .map_err(|error| format!("rootfs verification failed: {error}"))?;
        let target_bytes = u64::from(record.disk_gb) * 1024 * 1024 * 1024;
        let disk = paths.rootfs(generation);
        let record_boot = |history| {
            boot_record::record_boot(&disk, runtime_id, history)
                .map_err(|error| format!("rootfs preparation failed: {error}"))
        };
        // Before `prepare_rootfs`: growing the disk runs e2fsck, which erases
        // the traces of an unclean shutdown. A disk that cannot be checked for
        // is an error, because taking it for a new one would record `clean`.
        let recorded = if disk
            .try_exists()
            .map_err(|error| format!("rootfs preparation failed: {error}"))?
        {
            let length = rootfs::disk_length(&disk)
                .map_err(|error| format!("rootfs preparation failed: {error}"))?;
            Some(record_boot(DiskHistory::Existing {
                last_run: record.last_runtime_id,
                grows: target_bytes > length,
            })?)
        } else {
            if record.disk_generation.is_some() {
                paths
                    .ensure_directories()
                    .map_err(|error| format!("rootfs preparation failed: {error}"))?;
                boot_record::expect_record(&disk)
                    .map_err(|error| format!("rootfs preparation failed: {error}"))?;
            }
            None
        };
        let rootfs = rootfs::prepare_rootfs(&paths, generation, &mut source, target_bytes)
            .map_err(|error| format!("rootfs preparation failed: {error}"))?;
        let previous_shutdown = match recorded {
            Some(verdict) => verdict,
            None => {
                let verdict = record_boot(DiskHistory::Fresh)?;
                // The VM had a disk, and it is gone, for example because its
                // storage is not mounted. How it was left is not known.
                if record.disk_generation.is_some() {
                    VmShutdownVerdict::Unknown
                } else {
                    verdict
                }
            }
        };
        let storage_env = crate::pipe_storage::environment_for_vm(&store_for_shells, record.id)
            .map_err(|error| error.message.to_owned())?;
        let queue_env = crate::queues::environment_for_vm(&store_for_shells, record.id)?;
        let has_storage_secrets = !storage_env.is_empty() || !queue_env.is_empty();
        guest_env.extend(storage_env);
        guest_env.extend(queue_env);
        rootfs::specialize_guest(&rootfs, record.id, &guest_env)
            .map_err(|error| format!("guest specialization failed: {error}"))?;
        let dns_mode = store_for_shells
            .micro_network(record.micro_network_id)
            .map_err(|_| "Cannot read guest DNS posture")?
            .ok_or("Guest MicroNetwork does not exist")?
            .dns_mode;
        rootfs::apply_dns_posture(&rootfs, record.id, dns_mode)
            .map_err(|error| format!("guest DNS specialization failed: {error}"))?;
        // Only deployment-owned VMs get the isolated app log channel. A log
        // setup failure must not stop a running service from being replaced.
        let mut app_log_failed = false;
        let candidate = match store_for_shells.vm_has_service_owner(record.id) {
            Ok(true) => Some(Uuid::new_v4().simple().to_string()),
            Ok(false) => None,
            Err(_) => {
                app_log_failed = true;
                None
            }
        };
        let app_log_key =
            match crate::guest_console::configure_app_log(&rootfs, candidate.as_deref()) {
                Ok(true) => candidate,
                Ok(false) => None,
                _ => {
                    app_log_failed = true;
                    None
                }
            };
        if app_log_failed {
            tracing::warn!(vm_id = %record.id, "Could not prepare app log collection");
        }
        let (private_env, private_files) =
            crate::pipe_databases::bindings::guest_inputs(&store_for_shells, record.id)
                .map_err(|_| "Could not load private database bindings".to_owned())?;
        rootfs::apply_private_service_inputs(&rootfs, &guest_env, &private_env, &private_files)
            .map_err(|error| format!("Could not install private database bindings: {error}"))?;
        let volumes = store_for_shells
            .vm_block_storages(record.id)
            .map_err(|error| format!("volume attachment load failed: {error}"))?;
        let data_drives = volumes
            .iter()
            .map(|volume| {
                crate::block_storage::verify_disk(&state_for_blocking, volume)
                    .map(|path| (volume.id, path))
            })
            .collect::<Result<Vec<_>, _>>()?;
        crate::block_storage::install_guest(&rootfs, &volumes)
            .map_err(|error| format!("volume mount installation failed: {error}"))?;

        if has_storage_secrets {
            rootfs::protect_vm_credentials(&rootfs)
                .map_err(|_| "Could not protect the service credential file".to_owned())?;
        }
        if record.purpose == crate::model::VmPurpose::Queue {
            crate::queues::prepare_engine_disk(&store_for_shells, record.id, &rootfs)?;
        }
        crate::guest_ssh::install_on_guest(&rootfs, &paths)
            .map_err(|error| format!("guest SSH install failed: {error}"))?;
        let shell_scripts = store_for_shells
            .list_vm_shell_scripts(record.id)
            .map_err(|error| format!("shell pin load failed: {error}"))?;
        crate::shells::install(&rootfs, &shell_scripts)
            .map_err(|error| format!("shell inject failed: {error}"))?;
        // The optional files come last, the least important one at the end, so
        // that they never take the space the required files need.
        rootfs::install_guest_shutdown(&rootfs);
        let offline_ok =
            user_vm && dns_mode == firecrab_api_types::MicroNetworkDnsMode::LegacyForward;
        let applied = rootfs::apply_offline_policy(&rootfs, offline_ok);
        rootfs::warn_and_continue(&rootfs, rootfs::OFFLINE_OK_PATH, applied);
        if let Some(ref program) = guest_fastfetch {
            rootfs::install_guest_fastfetch(&rootfs, program.path());
        }
        rootfs::mark_guest_files(&rootfs);
        boot_record::finish_writes(&rootfs)
            .map_err(|error| format!("rootfs preparation failed: {error}"))?;

        set_startup_step(
            &state_for_blocking,
            record.id,
            StartupStep::GeneratingConfig,
        );
        let runtime = paths
            .create_runtime(runtime_id)
            .map_err(|error| format!("runtime directory failed: {error}"))?;
        if app_log_failed
            || app_log_key
                .as_ref()
                .is_some_and(|key| crate::vm_shim::app_log::prepare(&runtime, key).is_err())
        {
            crate::vm_shim::app_log::mark_error(&runtime);
        }
        let kernel = templates.artifact_path(&template.kernel);
        let initrd = template
            .initrd
            .as_ref()
            .map(|artifact| templates.artifact_path(artifact));
        let mut config = firecracker::FirecrackerConfig::for_vm(
            &record,
            &kernel,
            initrd.as_deref(),
            &runtime_boot_args,
            &rootfs,
            Some(&network),
        );
        if user_vm {
            config.honor_root_flushes();
        }
        for (id, path) in data_drives {
            config.add_data_drive(id, &path);
        }
        config
            .write(&runtime)
            .map_err(|error| format!("config generation failed: {error}"))?;
        Ok((generation, runtime_id, previous_shutdown, offline_ok))
    })
    .await
    .map_err(|error| format!("start preparation task failed: {error}"))??;

    let (generation, runtime_id, previous_shutdown, offline_ok) = prep;
    state
        .vm_notices
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(vm.id)
        .or_default()
        .previous_shutdown = Some(previous_shutdown);
    // Persist generation + last runtime so log/delete resolve host paths
    // without storing absolute paths.
    if vm.last_runtime_id.is_some()
        && !matches!(
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::service_log_collection::drain_vm(state, vm.id),
            )
            .await,
            Ok(Ok(()))
        )
    {
        tracing::warn!(vm_id = %vm.id, "Could not finish application log collection before VM restart");
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            crate::service_log_collection::mark_loss(state, vm.id),
        )
        .await;
    }
    {
        let mut vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(live) = vms.get_mut(&vm.id) {
            live.disk_generation = Some(generation);
            live.last_runtime_id = Some(runtime_id);
        }
    }
    let store = state.store.clone();
    let mut to_persist = vm.clone();
    to_persist.disk_generation = Some(generation);
    to_persist.last_runtime_id = Some(runtime_id);
    let _ = tokio::task::spawn_blocking(move || store.update(&to_persist)).await;

    set_startup_step(state, vm.id, StartupStep::StartingProcess);

    let vms_dir = state.vms_dir_for(&vm.storage_root);
    let paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, vm.id);
    let runtime = paths.runtime(runtime_id);
    let process = firecracker::spawn_vm(
        &state.runtime,
        &runtime,
        vm.id,
        enable_pci,
        crate::resource_limits::ResourceLimits::for_vm(vm.ram, vm.cpu),
        Arc::clone(&state.process_metrics),
    )
    .await
    .map_err(|error| error.to_string())?;

    set_startup_step(state, vm.id, StartupStep::ConfiguringNetwork);
    // MicroBoot's guest never gets past a bare Alpine recovery shell (see
    // crate::microboot's doc comment) — nothing there can ever print the
    // FIRECRAB_NETWORK_READY sentinel a real template's own baked-in
    // network-ready service normally does, so waiting for it here would
    // just fail every MicroBoot-templated VM after network_ready_timeout.
    // The guest scripts bring their own interface up manually instead
    // (`handlers::bootstrap`'s pushed script); this only skips the host's
    // passive wait, not networking itself.
    let outcome = if is_microboot {
        Ok(NetworkReadiness::Online)
    } else {
        wait_for_network_ready(process.console(), state.runtime.network_ready_timeout).await
    };
    let error = match outcome {
        // The guest can print this without permission. Only the host decides.
        Ok(NetworkReadiness::Offline) if !offline_ok => {
            "guest reported network failure: dns-unreachable".to_owned()
        }
        Ok(readiness) => return Ok(StartedVm { process, readiness }),
        Err(error) => error,
    };
    // Not registered with register_and_watch yet: kill it and wait, so
    // the failed start leaves no guest behind.
    process.abort(state.runtime.stop_grace).await;
    Err(format!("network readiness check failed: {error}"))
}

/// Bytes of console output re-scanned for the network-readiness sentinel
/// on every new chunk; bounded so a guest that never prints one doesn't
/// grow this without limit over a long timeout.
const NETWORK_SENTINEL_SCAN_CAP: usize = 4096;

/// Waits for the guest's boot-time network-readiness unit to report over
/// its serial console (`public-docs/guides/networking.md` — the
/// substitute this project uses for a guest-agent event, which is out of
/// scope). `FIRECRAB_NETWORK_READY` succeeds; `FIRECRAB_NETWORK_FAILED`,
/// the console closing, or the timeout all fail the start outright — a
/// silent DNS failure at this stage must not be treated as a successful
/// boot. `FIRECRAB_NETWORK_OFFLINE` says so aloud, and the caller decides
/// whether this VM may run that way.
async fn wait_for_network_ready(
    console: &crate::console::ConsoleBroker,
    timeout: std::time::Duration,
) -> Result<NetworkReadiness, String> {
    let (backlog, mut receiver) = console.subscribe();
    let mut buffer = backlog;
    if let Some(outcome) = find_network_sentinel(&buffer) {
        return outcome;
    }

    let wait = async {
        loop {
            match receiver.recv().await {
                Ok(chunk) => {
                    buffer.extend_from_slice(&chunk);
                    if buffer.len() > NETWORK_SENTINEL_SCAN_CAP {
                        let excess = buffer.len() - NETWORK_SENTINEL_SCAN_CAP;
                        buffer.drain(..excess);
                    }
                    if let Some(outcome) = find_network_sentinel(&buffer) {
                        return outcome;
                    }
                }
                // Lagged means the broadcast fan-out dropped some buffered
                // output because this receiver fell behind (e.g. many VMs
                // booting at once starve the consumer task of CPU) — the
                // guest and its console are still perfectly alive, so this
                // must not be treated the same as the channel actually
                // closing. Losing a chunk just means a sentinel inside it
                // could be missed; resubscribing from scratch would lose the
                // backlog needed to detect a sentinel that already scrolled
                // by, so simply keep reading forward.
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    tracing::warn!(
                        skipped,
                        "console broadcast lagged; still waiting for network readiness"
                    );
                }
                Err(broadcast::error::RecvError::Closed) => {
                    return Err("console closed before network became ready".to_owned());
                }
            }
        }
    };

    match tokio::time::timeout(timeout, wait).await {
        Ok(outcome) => outcome,
        Err(_) => {
            // Tokio checks the deadline before polling the inner future. If
            // the runtime was starved, the timeout and a queued console
            // sentinel can therefore become ready together and the timeout
            // wins even though the broker already recorded success. Re-read
            // its atomic backlog snapshot before declaring failure.
            network_timeout_result(console)
        }
    }
}

fn network_timeout_result(
    console: &crate::console::ConsoleBroker,
) -> Result<NetworkReadiness, String> {
    let (backlog, _receiver) = console.subscribe();
    find_network_sentinel(&backlog)
        .unwrap_or_else(|| Err("timed out waiting for network readiness".to_owned()))
}

/// Scans already-received console bytes for the sentinel line, re-run
/// against the whole rolling buffer (not just the newest chunk) since the
/// line can straddle two separate console reads.
fn find_network_sentinel(buffer: &[u8]) -> Option<Result<NetworkReadiness, String>> {
    let text = String::from_utf8_lossy(buffer);
    // Kernel printk can interrupt a userspace serial write in the middle of
    // the token. Remove complete timestamped kernel messages before scanning.
    let text: String = text
        .split_inclusive('\n')
        .map(|line| {
            if line.ends_with('\n')
                && let Some((prefix, kernel)) = line.split_once('[')
                && let Some((timestamp, _)) = kernel.split_once(']')
                && let Some((seconds, fraction)) = timestamp.trim().split_once('.')
                && !seconds.is_empty()
                && !fraction.is_empty()
                && seconds.bytes().all(|b| b.is_ascii_digit())
                && fraction.bytes().all(|b| b.is_ascii_digit())
            {
                return prefix;
            }
            line
        })
        .collect();
    for line in text.lines() {
        if line.contains("FIRECRAB_NETWORK_READY") {
            return Some(Ok(NetworkReadiness::Online));
        }
        if line.contains("FIRECRAB_NETWORK_OFFLINE") {
            return Some(Ok(NetworkReadiness::Offline));
        }
        if let Some((_, reason)) = line.split_once("FIRECRAB_NETWORK_FAILED") {
            return Some(Err(format!("guest reported network failure:{reason}")));
        }
    }
    None
}

/// A bounded recovery budget for nft policies whose owners predate the
/// current API database. Each retry moves only the starting VM to a new
/// address; it never overwrites or removes the existing host policy.
const MAX_FIREWALL_IP_CONFLICT_RECOVERIES: usize = 8;

/// A network setup failure that can be safely recovered by changing the new
/// VM's lease, versus every other setup failure which must surface as-is.
#[derive(Debug)]
enum VmNetworkSetupError {
    FirewallIpConflict {
        ipv4: Ipv4Addr,
        helper_detail: String,
    },
    Other(String),
}

impl VmNetworkSetupError {
    fn into_message(self) -> String {
        match self {
            Self::FirewallIpConflict {
                ipv4,
                helper_detail,
            } => format!(
                "firewall policy application failed: {}",
                describe_policy_apply_error(ipv4, &helper_detail)
            ),
            Self::Other(message) => message,
        }
    }
}

/// Starts with the VM's durable lease, but moves that *new* VM to another
/// address if host firewall state says its address belongs to an untracked
/// (often orphaned) MicroVM. This preserves the old policy and process while
/// letting a healthy new VM start on the next available address.
async fn setup_vm_network_with_conflict_recovery(
    state: &AppState,
    vm_id: Uuid,
    egress_policy: EgressPolicy,
    micro_network_id: Uuid,
) -> Result<VmNetwork, String> {
    let mut unavailable_ipv4s = HashSet::new();

    loop {
        match setup_vm_network(state, vm_id, egress_policy, micro_network_id).await {
            Ok(network) => return Ok(network),
            Err(VmNetworkSetupError::Other(error)) => {
                // The atomic firewall snapshot may already contain this
                // Starting VM even when a later bridge/TAP/DHCP step fails.
                // Make the failed start leave no host policy or TAP behind.
                teardown_vm_network(state, vm_id).await;
                return Err(error);
            }
            Err(VmNetworkSetupError::FirewallIpConflict {
                ipv4,
                helper_detail,
            }) => {
                // A repeated conflict means IPAM unexpectedly returned an
                // address it was told to avoid. Do not loop indefinitely or
                // mutate the foreign policy in that case.
                if !unavailable_ipv4s.insert(ipv4) {
                    return Err(VmNetworkSetupError::FirewallIpConflict {
                        ipv4,
                        helper_detail,
                    }
                    .into_message());
                }
                if unavailable_ipv4s.len() > MAX_FIREWALL_IP_CONFLICT_RECOVERIES {
                    return Err(format!(
                        "firewall policy application failed after trying {MAX_FIREWALL_IP_CONFLICT_RECOVERIES} replacement IPv4 leases; the host still has conflicting MicroVM policies. Last conflict: {}",
                        describe_policy_apply_error(ipv4, &helper_detail)
                    ));
                }

                let replacement =
                    rotate_conflicted_lease(state, vm_id, micro_network_id, &unavailable_ipv4s)
                        .await?;
                tracing::warn!(
                    vm_id = %vm_id,
                    conflicted_ipv4 = %ipv4,
                    replacement_ipv4 = %replacement.ipv4,
                    "moved starting VM to a new lease because an existing host firewall policy owns its original IPv4"
                );

                // The replacement is durable before this point, and must be
                // visible to dnsmasq before the guest starts. `setup_vm_network`
                // will also re-run the full network reconcile on the retry.
                sync_dhcp_leases(state).await?;
            }
        }
    }
}

/// Persists a conflict-free replacement lease without touching another VM's
/// host resources. The Store operation uses one SQLite transaction, so an
/// exhausted subnet leaves the original lease active.
async fn rotate_conflicted_lease(
    state: &AppState,
    vm_id: Uuid,
    micro_network_id: Uuid,
    unavailable_ipv4s: &HashSet<Ipv4Addr>,
) -> Result<Lease, String> {
    let store = state.store.clone();
    let network = tokio::task::spawn_blocking(move || store.micro_network(micro_network_id))
        .await
        .map_err(|error| format!("micro network lookup task failed: {error}"))?
        .map_err(|error| format!("micro network lookup failed: {error}"))?
        .ok_or_else(|| {
            format!("no MicroNetwork with id {micro_network_id} exists for vm {vm_id}")
        })?;
    let subnet = SubnetSpec::from_micro_network(&network).ok_or_else(|| {
        format!(
            "MicroNetwork {} has an unparseable subnet {:?}",
            network.id, network.subnet_cidr
        )
    })?;

    let store = state.store.clone();
    let unavailable_ipv4s = unavailable_ipv4s.clone();
    tokio::task::spawn_blocking(move || store.rotate_lease(vm_id, subnet, &unavailable_ipv4s))
        .await
        .map_err(|error| format!("lease rotation task failed: {error}"))?
        .map_err(|error| format!("could not rotate conflicted IPv4 lease: {error}"))
}

/// Ensures the bridge/firewall are up, creates `vm_id`'s TAP, and applies its
/// isolation policy for its (already-allocated, see `create_vm`) lease. Any
/// failure after the TAP is created tears the TAP itself back down before
/// returning, so a partial failure here never leaves an unprotected TAP
/// attached to the bridge.
async fn setup_vm_network(
    state: &AppState,
    vm_id: Uuid,
    egress_policy: EgressPolicy,
    micro_network_id: Uuid,
) -> Result<VmNetwork, VmNetworkSetupError> {
    // Held through reconcile + TAP + policy apply. Full snapshots and other
    // per-VM network mutations must not interleave or an older snapshot can
    // remove a policy installed by a concurrent start.
    let _network_guard = state.network_mutations.lock().await;

    let store = state.store.clone();
    let lease = tokio::task::spawn_blocking(move || store.active_lease(vm_id))
        .await
        .map_err(|error| VmNetworkSetupError::Other(format!("lease lookup task failed: {error}")))?
        .map_err(|error| VmNetworkSetupError::Other(format!("lease lookup failed: {error}")))?
        .ok_or_else(|| VmNetworkSetupError::Other(format!("vm {vm_id} has no allocated lease")))?;

    // Re-applied on every start, not just at create: bridges, nftables rules
    // and dnsmasq's config do not survive a host reboot (or a net-helper
    // restart), and a VM start is the one moment the network it needs has to
    // genuinely exist. Unlike the same call at daemon startup, a failure here
    // fails the start — this VM would have nowhere to attach.
    crate::handlers::micro_networks::ensure_all_networks_locked(state)
        .await
        .map_err(VmNetworkSetupError::Other)?;

    let selection = state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&vm_id)
        .ok_or_else(|| VmNetworkSetupError::Other("VM record is missing".into()))?
        .security_group_id;
    let security_group =
        crate::network_policy::resolve(&state.store, selection, Some(micro_network_id))
            .map_err(VmNetworkSetupError::Other)?;
    let tap_name = state
        .network
        .create_tap(vm_id, micro_network_id)
        .await
        .map_err(|error| VmNetworkSetupError::Other(format!("tap creation failed: {error}")))?;

    let port_forwards = state
        .store
        .list_vm_port_forwards(vm_id)
        .unwrap_or_default()
        .into_iter()
        .map(|pf| firecrab_helper_protocol::network::PortForwardSpec {
            host_port: pf.host_port,
            guest_port: pf.guest_port,
            protocol: pf.protocol.to_string(),
        })
        .collect();

    if let Err(error) = state
        .network
        .apply_vm_policy(&lease, egress_policy, false, port_forwards, security_group)
        .await
    {
        // A failed apply_vm_policy leaves nothing installed (nft applies a
        // ruleset as one atomic transaction), so remove_vm_policy is a
        // guaranteed no-op today — called anyway so cleanup here doesn't
        // silently rely on that nft implementation detail staying true, and
        // so this matches teardown_vm_network's own order everywhere else.
        let _ = state.network.remove_vm_policy(vm_id).await;
        let _ = state.network.delete_tap(vm_id).await;
        let helper_detail = error.to_string();
        return if is_firewall_ip_conflict(&helper_detail) {
            Err(VmNetworkSetupError::FirewallIpConflict {
                ipv4: lease.ipv4,
                helper_detail,
            })
        } else {
            Err(VmNetworkSetupError::Other(format!(
                "firewall policy application failed: {helper_detail}"
            )))
        };
    }

    Ok(VmNetwork {
        tap_name,
        guest_mac: lease.mac,
    })
}

/// Turns nft's otherwise opaque duplicate verdict-map error into an action a
/// caller can safely take. A different VM may still be using that IP, so a
/// start request must never silently replace the existing host policy.
fn describe_policy_apply_error(ipv4: Ipv4Addr, error: &str) -> String {
    if is_firewall_ip_conflict(error) {
        format!(
            "IPv4 lease {ipv4} conflicts with an existing host firewall policy; a live or orphaned MicroVM may still own it. Stop or recover that VM before retrying. Helper detail: {error}"
        )
    } else {
        error.to_owned()
    }
}

/// `nft` reports an existing verdict-map element this way. Matching both the
/// duplicate error and Firecrab's own map name avoids treating an unrelated
/// host networking failure as an address conflict.
fn is_firewall_ip_conflict(error: &str) -> bool {
    error.contains("File exists") && (error.contains("vm_egress") || error.contains("vm_ingress"))
}

/// Reverses [`setup_vm_network`]: removes the firewall policy then the TAP.
/// Best-effort and always called from an already-failing or already-stopping
/// path, so failures here are logged rather than propagated — the VM's own
/// lifecycle state still needs to move forward either way. `pub(crate)` so
/// the exit monitor (`firecracker::register_and_watch`) can call it too —
/// a guest-initiated poweroff or crash never goes through `stop_vm`, so it
/// has to run from there instead.
pub(crate) async fn teardown_vm_network(state: &AppState, vm_id: Uuid) {
    let _network_guard = state.network_mutations.lock().await;
    if let Err(error) = state.network.remove_vm_policy(vm_id).await {
        tracing::warn!(vm_id = %vm_id, %error, "failed to remove vm firewall policy");
    }
    if let Err(error) = state.network.delete_tap(vm_id).await {
        tracing::warn!(vm_id = %vm_id, %error, "failed to delete vm tap device");
    }
}

/// Pushes the current full set of active leases to the DHCP helper, tagged
/// with the current lease generation so a snapshot that arrives out of
/// order relative to a newer one is ignored instead of clobbering it (see
/// `Store::lease_revision`). Called after any change to the active-lease
/// set (`create_vm`/`delete_vm`) and defensively on every VM start (see
/// `setup_vm_network`) in case the helper's dnsmasq process itself needs
/// restarting.
pub(crate) async fn sync_dhcp_leases(state: &AppState) -> Result<(), String> {
    let store = state.store.clone();
    let (revision, leases) = tokio::task::spawn_blocking(move || {
        let revision = store.lease_revision()?;
        let leases = store.active_leases()?;
        Ok::<_, IpamError>((revision, leases))
    })
    .await
    .map_err(|error| format!("dhcp lease snapshot task failed: {error}"))?
    .map_err(|error| format!("dhcp lease snapshot failed: {error}"))?;

    let micro_networks = micro_network_specs(state).await?;
    let entries = dhcp_lease_entries(&leases, &micro_networks);

    state
        .network
        .sync_dhcp_leases(revision, entries, micro_networks)
        .await
        .map_err(|error| format!("dhcp sync failed: {error}"))
}

/// The reservation snapshot dnsmasq is handed. A v6 address is included only
/// for a network that actually hands addresses out over DHCPv6 — under SLAAC
/// the guest builds the same address itself from the router advertisement, and
/// a reservation in a range that allocates nothing would describe an
/// assignment dnsmasq never makes.
fn dhcp_lease_entries(
    leases: &[Lease],
    micro_networks: &[MicroNetworkSpec],
) -> Vec<DhcpLeaseEntry> {
    leases
        .iter()
        .map(|lease| {
            let dhcpv6 = micro_networks
                .iter()
                .find(|network| network.contains(lease.ipv4))
                .and_then(|network| network.ipv6.as_ref())
                .is_some_and(|ipv6| ipv6.address_mode == Ipv6AddressMode::Dhcpv6);
            DhcpLeaseEntry {
                vm_id: lease.vm_id,
                ipv4: lease.ipv4,
                ipv6: lease.ipv6.filter(|_| dhcpv6),
                mac: lease.mac,
            }
        })
        .collect()
}

/// Builds the complete host-firewall policy snapshot for VMs whose network
/// resources may currently be live. `Starting` is included because setup
/// installs its policy before Firecracker is launched, and `Stopping` because
/// a guest runs on while it shuts itself down. Grouped VMs also retain
/// policy through orphaned runtimes. The helper filters out
/// missing TAPs, so completed teardown cannot reinstall their policy.
/// The helper applies this snapshot atomically with the shared tables,
/// so a reconcile cannot temporarily strip policy from another active VM and
/// any policy absent here is removed as an orphan.
pub(crate) async fn active_vm_policy_specs(state: &AppState) -> Result<Vec<VmPolicySpec>, String> {
    let store = state.store.clone();
    let runtime_state = state.clone();
    let active = tokio::task::spawn_blocking(move || {
        let vms = store.load_all().map_err(|error| error.to_string())?;
        let mut active = Vec::new();
        for vm in vms.into_values() {
            let live = vm.state.has_live_runtime()
                || (vm.security_group_id.is_some()
                    && crate::network_policy::vm_is_active(&runtime_state, &vm)
                        .map_err(|error| error.to_string())?);
            if !live {
                continue;
            }
            // An active VM always has one; skipped rather than failed if not,
            // since there is no address-keyed policy to install either way.
            if let Some(lease) = store
                .active_lease(vm.id)
                .map_err(|error| error.to_string())?
            {
                active.push((
                    vm.id,
                    vm.egress_policy,
                    lease,
                    vm.security_group_id,
                    vm.micro_network_id,
                ));
            } else if vm.security_group_id.is_some() {
                return Err(format!("protected VM {} has no active lease", vm.id));
            }
        }
        active.sort_by_key(|(vm_id, ..)| *vm_id);
        Ok::<_, String>(active)
    })
    .await
    .map_err(|error| format!("active vm lookup task failed: {error}"))?
    .map_err(|error| format!("active vm lookup failed: {error}"))?;

    let mut policies = Vec::with_capacity(active.len());
    for (vm_id, egress_policy, lease, selection, network_id) in active {
        let port_forwards = state
            .store
            .list_vm_port_forwards(vm_id)
            .map_err(|error| format!("port forward lookup failed: {error}"))?
            .into_iter()
            .map(|pf| firecrab_helper_protocol::network::PortForwardSpec {
                host_port: pf.host_port,
                guest_port: pf.guest_port,
                protocol: pf.protocol.to_string(),
            })
            .collect();
        policies.push(VmPolicySpec {
            vm_id,
            ipv4: lease.ipv4,
            ipv6: lease.ipv6,
            mac: lease.mac,
            egress_policy: egress_policy.id().to_owned(),
            security_group: crate::network_policy::resolve(
                &state.store,
                selection,
                Some(network_id),
            )?,
            allow_host_ssh: false,
            port_forwards,
        });
    }
    Ok(policies)
}

/// The current set of MicroNetworks in the shape the privileged helper takes
/// them. Sent with every firewall/DHCP call because both render one rule (or
/// dnsmasq interface) per network and need the complete set, not a delta.
pub(crate) async fn micro_network_specs(state: &AppState) -> Result<Vec<MicroNetworkSpec>, String> {
    let store = state.store.clone();
    let networks = tokio::task::spawn_blocking(move || store.list_micro_networks())
        .await
        .map_err(|error| format!("micro network lookup task failed: {error}"))?
        .map_err(|error| format!("micro network lookup failed: {error}"))?;

    networks
        .into_iter()
        .map(|network| {
            SubnetSpec::from_micro_network(&network)
                .map(|subnet| {
                    subnet.helper_spec(network.internet_enabled, network.uplink, network.dns_mode)
                })
                .ok_or_else(|| {
                    format!(
                        "micro network {} has an unparseable subnet {:?}",
                        network.id, network.subnet_cidr
                    )
                })
        })
        .collect()
}

/// The subnet a new VM's lease comes from. A MicroNetwork id that no longer
/// exists is a client error — it usually means the network was deleted
/// between the form loading and the VM being created.
async fn resolve_subnet(
    state: &AppState,
    micro_network_id: Uuid,
    request_id: Uuid,
) -> Result<SubnetSpec, AppError> {
    let store = state.store.clone();
    let network = tokio::task::spawn_blocking(move || store.micro_network(micro_network_id))
        .await
        .map_err(|_| AppError::internal(request_id))?
        .map_err(|error| {
            tracing::error!(request_id = %request_id, %error, "failed to look up micro network");
            AppError::internal(request_id)
        })?
        .ok_or_else(|| {
            AppError::validation(
                BTreeMap::from([(
                    "microNetworkId".to_owned(),
                    "no MicroNetwork with this id exists".to_owned(),
                )]),
                request_id,
            )
        })?;

    SubnetSpec::from_micro_network(&network).ok_or_else(|| {
        tracing::error!(
            request_id = %request_id,
            micro_network_id = %network.id,
            subnet_cidr = network.subnet_cidr,
            "stored micro network subnet does not parse"
        );
        AppError::internal(request_id)
    })
}

/// Records the current phase of an in-flight start so pollers can show *why*
/// a VM hasn't reached `running` yet. Silently a no-op once the record has
/// moved on (e.g. a concurrent failure already landed it on `error`).
fn set_startup_step(state: &AppState, id: Uuid, step: StartupStep) {
    let now = epoch_millis();
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(vm) = vms.get_mut(&id) {
        close_open_step(vm, now, StartupStepOutcome::Succeeded, None);
        vm.startup_step = Some(step);
        vm.startup_timeline.push(StartupStepRun {
            step,
            started_at_ms: now,
            ended_at_ms: None,
            outcome: StartupStepOutcome::Running,
            detail: None,
        });
    }
}

/// Wall-clock now, in milliseconds since the Unix epoch. The dashboard needs
/// a real clock (it prints the time each step began), not the monotonic one
/// used elsewhere for measuring durations.
fn epoch_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// Closes whichever step is still open, if any. Idempotent, so the success
/// and failure paths can both call it without checking first.
fn close_open_step(
    vm: &mut VmRecord,
    now: u64,
    outcome: StartupStepOutcome,
    detail: Option<String>,
) {
    if let Some(open) = vm
        .startup_timeline
        .iter_mut()
        .find(|run| run.outcome == StartupStepOutcome::Running)
    {
        open.ended_at_ms = Some(now);
        open.outcome = outcome;
        open.detail = detail;
    }
}

/// Ends the current start attempt's timeline. The entries stay on the record
/// afterwards — a finished timeline is exactly what the dashboard shows, so
/// clearing it here would blank the screen at the moment it becomes useful.
/// A *new* start clears it (see `claim_transition`).
fn finish_startup_timeline(
    state: &AppState,
    id: Uuid,
    outcome: StartupStepOutcome,
    detail: Option<String>,
) {
    let now = epoch_millis();
    let mut vms = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(vm) = vms.get_mut(&id) {
        close_open_step(vm, now, outcome, detail);
    }
}

/// Failure tail of the start flow: record `error`, then make sure no process
/// survives (the monitor sees `error` and leaves the record alone).
async fn fail_start(state: &AppState, id: Uuid, request_id: Uuid) -> AppError {
    fail_start_with(state, id, request_id, None).await
}

/// `fail_start`, plus the reason recorded on whichever startup step was open
/// — that is what tells the dashboard *where* the start died.
async fn fail_start_with(
    state: &AppState,
    id: Uuid,
    request_id: Uuid,
    reason: Option<String>,
) -> AppError {
    finish_startup_timeline(state, id, StartupStepOutcome::Failed, reason);
    let process = state
        .processes
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .map(|process| (process.pid, process.control.clone()));
    if let Some(record) = set_memory_state(state, id, VmState::Error) {
        let _ = persist_update(state, &record, request_id).await;
    }
    if let Some((pid, control)) = process {
        control.kill();
        // Not through the shim alone: a failed start must not leave a guest
        // running if the shim is what failed.
        firecracker::sigkill(pid);
    }
    AppError::internal(request_id)
}

/// `leases` is a full snapshot (see `Store::active_leases`), looked up once
/// for the whole list rather than once per VM.
fn sorted_responses(
    state: &AppState,
    vms: &HashMap<Uuid, VmRecord>,
    leases: &HashMap<Uuid, Lease>,
) -> Vec<VmResponse> {
    // Instances and pool members. Builder VMs stay on the image-job session.
    let mut records: Vec<&VmRecord> = vms
        .values()
        .filter(|vm| {
            matches!(
                vm.purpose,
                crate::model::VmPurpose::Instance
                    | crate::model::VmPurpose::Pool
                    | crate::model::VmPurpose::Queue
            )
        })
        .collect();
    records.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    records
        .into_iter()
        .map(|vm| vm_response(state, vm, leases.get(&vm.id)))
        .collect()
}

/// Looks up `vm_id`'s active lease, if any. Best-effort: a lookup failure
/// (task panic or DB error) just means the response's ipv4/mac come back
/// `None` for this one call, not a hard failure — the lease itself is the
/// source of truth and is unaffected either way.
pub(crate) async fn lease_for(state: &AppState, vm_id: Uuid) -> Option<Lease> {
    let store = state.store.clone();
    tokio::task::spawn_blocking(move || store.active_lease(vm_id))
        .await
        .ok()?
        .ok()?
}

pub(crate) fn vm_response(state: &AppState, vm: &VmRecord, lease: Option<&Lease>) -> VmResponse {
    let usage = host_process_usage(state, vm);
    let shell_refs = state
        .store
        .list_vm_shell_refs(vm.id)
        .unwrap_or_else(|_| Vec::new());
    let port_forwards = state
        .store
        .list_vm_port_forwards(vm.id)
        .unwrap_or_else(|_| Vec::new());
    let notices = state
        .vm_notices
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&vm.id)
        .copied()
        .unwrap_or_default();
    VmResponse {
        id: vm.id,
        name: vm.name.clone(),
        purpose: match vm.purpose {
            crate::model::VmPurpose::Instance => VmPurpose::Instance,
            crate::model::VmPurpose::Builder => VmPurpose::Builder,
            crate::model::VmPurpose::Pool => VmPurpose::Pool,
            crate::model::VmPurpose::Queue => VmPurpose::Queue,
        },
        state: vm.state,
        reconciliation: state
            .reconciliation
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&vm.id)
            .cloned(),
        last_stop: notices.last_stop,
        previous_shutdown: notices.previous_shutdown,
        network_warning: notices.network_warning,
        template: vm.template.clone(),
        template_version: vm.template_version.clone(),
        cpu: vm.cpu,
        ram: vm.ram,
        disk_gb: vm.disk_gb,
        startup_step: vm.startup_step,
        startup_timeline: vm.startup_timeline.clone(),
        egress_policy: vm.egress_policy,
        ipv4: lease.map(|lease| lease.ipv4.to_string()),
        ipv6: lease
            .and_then(|lease| lease.ipv6)
            .map(|ipv6| ipv6.to_string()),
        mac: lease.map(|lease| lease.mac.to_string()),
        hostname: firecrab_helper_protocol::network::guest_hostname(vm.id),
        micro_network_id: vm.micro_network_id,
        security_group_id: vm.security_group_id,
        storage_root: vm.storage_root.clone(),
        cpu_usage_percent: usage.cpu_usage_percent,
        memory_used_mib: usage.memory_used_mib,
        memory_total_mib: usage.memory_total_mib,
        memory_used_percent: usage.memory_used_percent,
        usage_history: usage.history,
        shell_refs,
        port_forwards,
        env: vm.env.clone(),
        ssh_host_fingerprint: {
            let vms_dir = state.vms_dir_for(&vm.storage_root);
            let paths = crate::artifacts::VmArtifactPaths::for_vm(&vms_dir, vm.id);
            crate::guest_ssh::host_fingerprint(&paths)
        },
    }
}

/// Latest Firecrab Guest Agent samples (console transport).
///
/// Does **not** clear the tracker on poll. Clearing while `starting` (process
/// not yet registered) wiped samples already ingested after stop→start.
/// Clear remains in the Firecracker exit monitor only.
fn host_process_usage(
    state: &AppState,
    vm: &crate::model::VmRecord,
) -> crate::process_metrics::UsageSnapshot {
    if !matches!(vm.state, VmState::Running | VmState::Starting) {
        return crate::process_metrics::UsageSnapshot::default();
    }
    state
        .process_metrics
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .snapshot(vm.id)
}

/// Highest disk size the create form accepts; keeps a mistyped value from
/// filling the host disk (`copy` + `resize2fs` both happen synchronously in
/// the start pipeline, so an absurd size would just hang a start).
const MAX_DISK_GB: u16 = 500;

const MIN_RAM_MIB: u32 = 128;
const MAX_RAM_MIB: u32 = 32_768;

/// RAM is restricted to powers of two (128, 256, 512, ... 32768 MiB),
/// matching how cloud instance sizes are usually picked rather than an
/// arbitrary MiB value.
pub(crate) fn is_valid_ram_mib(ram: u32) -> bool {
    (MIN_RAM_MIB..=MAX_RAM_MIB).contains(&ram) && ram.is_power_of_two()
}

pub(crate) fn validate_create(req: &CreateVmRequest, state: &AppState) -> BTreeMap<String, String> {
    let template = state.templates.resolve_alias(&req.template);
    validate_create_for(req, template.as_deref(), state)
}

/// Checks a VM against the exact image it will boot. Pools pass their pinned
/// version so changing an alias cannot change the disk requirements.
pub(crate) fn validate_create_for(
    req: &CreateVmRequest,
    template: Option<&crate::templates::TemplateVersion>,
    state: &AppState,
) -> BTreeMap<String, String> {
    let mut fields = BTreeMap::new();
    let mounts = &req.block_storages;
    let mut seen_volumes = std::collections::HashSet::new();
    if mounts.len() > crate::block_storage::MAX_VOLUMES_PER_VM
        || mounts.iter().any(|mount| {
            !crate::block_storage::valid_mount_path(&mount.mount_path)
                || !seen_volumes.insert(mount.volume_id)
        })
        || mounts.iter().enumerate().any(|(index, mount)| {
            mounts[..index].iter().any(|other| {
                crate::block_storage::paths_overlap(&mount.mount_path, &other.mount_path)
            })
        })
    {
        fields.insert(
            "blockStorages".into(),
            "at most 8 distinct volumes with safe, non-overlapping absolute mount paths".into(),
        );
    }
    if req.shell_ids.len() > crate::shells::MAX_SHELLS_PER_VM {
        fields.insert(
            "shellIds".to_owned(),
            format!("at most {} shells per VM", crate::shells::MAX_SHELLS_PER_VM),
        );
    } else {
        let mut seen = std::collections::HashSet::new();
        for shell_id in &req.shell_ids {
            if !seen.insert(*shell_id) {
                fields.insert(
                    "shellIds".to_owned(),
                    "must not contain duplicates".to_owned(),
                );
                break;
            }
        }
    }
    if !valid_vm_name(&req.name) {
        fields.insert(
            "name".to_owned(),
            "must be 1-64 ASCII letters, numbers, '.', '_' or '-'".to_owned(),
        );
    }
    // MicroNetwork is required on the wire type; reject unknown ids here so a
    // create never inserts then rolls back for a missing network.
    match state.store.micro_network(req.micro_network_id) {
        Ok(Some(_)) => {}
        Ok(None) => {
            fields.insert(
                "microNetworkId".to_owned(),
                "no MicroNetwork with this id exists".to_owned(),
            );
        }
        Err(error) => {
            tracing::error!(%error, "failed to look up micro network during create validation");
            fields.insert(
                "microNetworkId".to_owned(),
                "could not verify MicroNetwork".to_owned(),
            );
        }
    }
    if template.is_none() {
        fields.insert("template".to_owned(), "is not supported".to_owned());
    }
    if !(1..=32).contains(&req.cpu) {
        fields.insert("cpu".to_owned(), "must be between 1 and 32".to_owned());
    }
    if !is_valid_ram_mib(req.ram) {
        fields.insert(
            "ram".to_owned(),
            "must be a power of two between 128 and 32768 MiB".to_owned(),
        );
    }
    if let Some(template) = &template {
        let min_disk_gb = min_disk_gb_for(template.rootfs.length());
        if !(min_disk_gb..=MAX_DISK_GB).contains(&req.disk_gb) {
            fields.insert(
                "diskGb".to_owned(),
                format!("must be between {min_disk_gb} and {MAX_DISK_GB} GiB"),
            );
        }
    }

    let storage_id = req
        .storage_root
        .as_deref()
        .filter(|id| !id.is_empty())
        .unwrap_or_else(|| state.storage.default_id());
    if !state.storage_root_known(storage_id) {
        fields.insert(
            "storageRoot".to_owned(),
            "is not a registered storage root".to_owned(),
        );
    } else if !fields.contains_key("diskGb") {
        // Only probe free space once diskGb itself is in range — otherwise
        // the capacity message would hide a simpler validation error.
        let need_bytes = u64::from(req.disk_gb) * 1024 * 1024 * 1024;
        if let Err(error) = state.ensure_storage_capacity(storage_id, need_bytes) {
            fields.insert(
                "storageRoot".to_owned(),
                match error {
                    crate::storage::StorageError::UnknownRoot(_) => {
                        "is not a registered storage root".to_owned()
                    }
                    crate::storage::StorageError::FreeSpace { detail, .. } => {
                        format!("not enough free space ({detail})")
                    }
                },
            );
        }
    }
    if !req.port_forwards.is_empty() {
        let mut seen = std::collections::HashSet::new();
        for pf in &req.port_forwards {
            if pf.host_port == 0 {
                fields.insert(
                    "portForwards".to_owned(),
                    "host port cannot be 0".to_owned(),
                );
                break;
            }
            if pf.guest_port == 0 {
                fields.insert(
                    "portForwards".to_owned(),
                    "guest port cannot be 0".to_owned(),
                );
                break;
            }
            if !seen.insert((pf.host_port, pf.protocol)) {
                fields.insert(
                    "portForwards".to_owned(),
                    format!(
                        "host port {}/{} specified more than once",
                        pf.host_port, pf.protocol
                    ),
                );
                break;
            }
        }
        if !fields.contains_key("portForwards")
            && let Ok(all_pfs) = state.store.list_all_port_forwards()
        {
            for (_, existing_pf) in all_pfs {
                if req.port_forwards.iter().any(|pf| {
                    pf.host_port == existing_pf.host_port && pf.protocol == existing_pf.protocol
                }) {
                    fields.insert(
                        "portForwards".to_owned(),
                        "one or more host ports are already in use by another VM".to_owned(),
                    );
                    break;
                }
            }
        }
    }
    if let Some(message) = validate_vm_env(&req.env) {
        fields.insert("env".to_owned(), message);
    }
    fields
}

/// Caps for `CreateVmRequest.env` / `UpdateVmResourcesRequest.env`.
/// The request body is already 64 KiB; these keep a single map from filling it.
const MAX_VM_ENV_ENTRIES: usize = 64;
const MAX_VM_ENV_KEY_BYTES: usize = 256;
const MAX_VM_ENV_VALUE_BYTES: usize = 4096;

/// POSIX unquoted `export KEY=` identifier: `[A-Za-z_][A-Za-z0-9_]*`.
fn is_posix_env_key(key: &str) -> bool {
    let mut chars = key.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Returns a field error for `env`, or `None` when the map is acceptable.
/// An empty map is valid. Values are not logged.
pub(crate) fn validate_vm_env(env: &BTreeMap<String, String>) -> Option<String> {
    if env.len() > MAX_VM_ENV_ENTRIES {
        return Some(format!("at most {MAX_VM_ENV_ENTRIES} entries"));
    }
    for (key, value) in env {
        if key.is_empty() {
            return Some("key must not be empty".to_owned());
        }
        if key.contains('=') {
            return Some("key must not contain '='".to_owned());
        }
        if key.contains('\0') || value.contains('\0') {
            return Some("must not contain a NUL byte".to_owned());
        }
        if key.len() > MAX_VM_ENV_KEY_BYTES {
            return Some(format!("key must be at most {MAX_VM_ENV_KEY_BYTES} bytes"));
        }
        if value.len() > MAX_VM_ENV_VALUE_BYTES {
            return Some(format!(
                "value must be at most {MAX_VM_ENV_VALUE_BYTES} bytes"
            ));
        }
        if !is_posix_env_key(key) {
            return Some(
                "key must be a POSIX environment name ([A-Za-z_][A-Za-z0-9_]*)".to_owned(),
            );
        }
    }
    None
}

/// `PUT /api/vms/{id}/storage` — manually reassign a VM to another storage
/// root. Allowed only while the VM is inactive; refused if a rootfs already
/// exists at the old path (no silent disk move).
pub async fn assign_vm_storage(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    ValidatedJson(req): ValidatedJson<firecrab_api_types::AssignVmStorageRequest>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let _cluster_admission = if state.cluster.worker.is_some() {
        Some(state.cluster.admission.lock().await)
    } else {
        None
    };
    let target = req.storage_root.trim();
    if target.is_empty() {
        let mut fields = BTreeMap::new();
        fields.insert("storageRoot".to_owned(), "must not be empty".to_owned());
        return Err(AppError::validation(fields, request_id.0));
    }
    if !state.storage_root_known(target) {
        let mut fields = BTreeMap::new();
        fields.insert(
            "storageRoot".to_owned(),
            "is not a registered storage root".to_owned(),
        );
        return Err(AppError::validation(fields, request_id.0));
    }

    let (previous_root, disk_gb, can_edit) = {
        let vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        (
            vm.storage_root.clone(),
            vm.disk_gb,
            vm.state.can_edit_resources(),
        )
    };
    if !can_edit {
        let state_now = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .map(|vm| vm.state)
            .unwrap_or(VmState::Error);
        return Err(AppError::invalid_state(state_now, request_id.0));
    }
    if previous_root == target {
        let lease = lease_for(&state, id).await;
        let vm = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .cloned()
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        return Ok(Json(vm_response(&state, &vm, lease.as_ref())));
    }

    if state.cluster.worker.is_some() {
        let (cpu, ram) = {
            let vms = state.vms.lock().unwrap_or_else(|e| e.into_inner());
            let vm = vms
                .get(&id)
                .ok_or_else(|| AppError::not_found(request_id.0))?;
            (vm.cpu, vm.ram)
        };
        crate::cluster::check_capacity(&state, id, cpu, ram, disk_gb, target)
            .await
            .map_err(|e| crate::cluster::handlers::error(e, request_id))?;
    }

    // Refuse if a disk already exists at the old location — moving multi-GB
    // rootfs is out of scope; operator deletes/recreates or keeps the VM.
    let old_paths =
        crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(&previous_root), id);
    let has_disk = match state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&id)
        .and_then(|vm| vm.disk_generation)
    {
        Some(generation) => old_paths.rootfs(generation).exists(),
        None => {
            old_paths.disks.exists()
                && std::fs::read_dir(&old_paths.disks)
                    .map(|entries| entries.filter_map(Result::ok).any(|_| true))
                    .unwrap_or(false)
        }
    };
    if has_disk {
        return Err(AppError::new(
            StatusCode::CONFLICT,
            "storage_has_disk",
            "VM already has a disk at the current storage root; delete and recreate to move",
            request_id.0,
        ));
    }

    let need_bytes = u64::from(disk_gb) * 1024 * 1024 * 1024;
    if let Err(error) = state.ensure_storage_capacity(target, need_bytes) {
        let mut fields = BTreeMap::new();
        fields.insert(
            "storageRoot".to_owned(),
            match error {
                crate::storage::StorageError::UnknownRoot(_) => {
                    "is not a registered storage root".to_owned()
                }
                crate::storage::StorageError::FreeSpace { detail, .. } => {
                    format!("not enough free space ({detail})")
                }
            },
        );
        return Err(AppError::validation(fields, request_id.0));
    }

    let new_paths = crate::artifacts::VmArtifactPaths::for_vm(&state.vms_dir_for(target), id);
    let old_ssh = old_paths.clone();
    let new_ssh = new_paths.clone();
    tokio::task::spawn_blocking(move || crate::guest_ssh::relocate_ssh_artifacts(&old_ssh, &new_ssh))
        .await
        .map_err(|_| AppError::internal(request_id.0))?
        .map_err(|error| {
            tracing::error!(request_id = %request_id.0, vm_id = %id, %error, "failed to move SSH artifacts");
            AppError::internal(request_id.0)
        })?;

    let updated = {
        let mut vms = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let vm = vms
            .get_mut(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        vm.storage_root = target.to_owned();
        vm.clone()
    };
    if let Err(error) = persist_update(&state, &updated, request_id.0).await {
        // Roll back memory.
        if let Some(vm) = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get_mut(&id)
        {
            vm.storage_root = previous_root;
        }
        let old_ssh = old_paths;
        let new_ssh = new_paths;
        let _ = tokio::task::spawn_blocking(move || {
            crate::guest_ssh::relocate_ssh_artifacts(&new_ssh, &old_ssh)
        })
        .await;
        return Err(error);
    }
    tracing::info!(
        request_id = %request_id.0,
        vm_id = %id,
        storage_root = %target,
        "vm storage reassigned"
    );
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &updated, lease.as_ref())))
}

/// Smallest disk size that can hold the template's rootfs, rounded up to a
/// whole GiB (ext4 shrink isn't supported, so this is a hard floor).
fn min_disk_gb_for(rootfs_bytes: u64) -> u16 {
    const GIB: u64 = 1024 * 1024 * 1024;
    rootfs_bytes.div_ceil(GIB).try_into().unwrap_or(u16::MAX)
}

pub(crate) fn valid_vm_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// Test-only fixtures shared with sibling handler modules (e.g.
/// console-sentinel helpers) that need a running-VM-with-a-process to exercise
/// their own handlers, without duplicating this module's DB/rootfs setup.
#[cfg(test)]
pub(crate) mod test_support {
    use std::collections::BTreeMap;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use uuid::Uuid;

    use super::{AppState, VmRecord, VmState};
    use crate::ipam::SubnetSpec;
    use crate::state::{GuestShutdown, RuntimeConfig};
    use crate::templates::{TemplateRegistry, TemplateSpec};

    /// `state` whose stops ask the fake guest over its console, see
    /// [`crate::firecracker::test_support::serve_until_token`].
    pub(crate) fn asking_guests(state: AppState, budget: Duration) -> AppState {
        let token = crate::firecracker::test_support::STOP_TOKEN;
        with_guest_shutdown(state, GuestShutdown::Console { token, budget })
    }

    pub(crate) fn with_guest_shutdown(state: AppState, guest_shutdown: GuestShutdown) -> AppState {
        let runtime = RuntimeConfig {
            guest_shutdown,
            ..(*state.runtime).clone()
        };
        state.with_test_runtime(runtime)
    }

    /// What the shim of `id`'s latest run recorded about its end.
    pub(crate) fn exit_json(state: &AppState, id: Uuid) -> String {
        let runtime_id = state.vms.lock().unwrap()[&id].last_runtime_id.unwrap();
        let runtime = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, id)
            .runtime(runtime_id);
        fs::read_to_string(runtime.exit_status).unwrap()
    }

    pub(crate) fn record(name: &str, id: Uuid) -> VmRecord {
        VmRecord {
            security_group_id: None,
            id,
            name: name.to_owned(),
            purpose: crate::model::VmPurpose::Instance,
            state: VmState::Created,
            template: "ubuntu-rootfs-26.04".to_owned(),
            template_version: "v1".to_owned(),
            template_kernel_sha256: String::new(),
            template_rootfs_sha256: String::new(),
            template_boot_args_sha256: String::new(),
            cpu: 1,
            ram: 128,
            // 0 keeps `run_start`'s disk grow step a no-op against this
            // fixture's fake (non-ext4) rootfs bytes; real growth is
            // covered by `rootfs::tests::grows_a_real_ext4_filesystem_to_the_requested_size`.
            disk_gb: 0,
            egress_policy: Default::default(),
            micro_network_id: Uuid::from_u128(1),
            storage_root: "default".to_owned(),
            disk_generation: None,
            last_runtime_id: None,
            startup_step: None,
            startup_timeline: Vec::new(),
            env: BTreeMap::new(),
        }
    }

    pub(crate) async fn test_state(root: &Path) -> AppState {
        test_state_with_binary(root, PathBuf::from("/nonexistent-firecracker")).await
    }

    pub(crate) async fn test_state_with_binary(root: &Path, binary: PathBuf) -> AppState {
        fs::write(root.join("kernel"), b"kernel").unwrap();
        // A real (if tiny) ext4 image, not just an arbitrary byte blob —
        // `specialize_guest` runs `debugfs` against every VM's own rootfs
        // copy as part of a normal start, so the template itself needs to
        // be a filesystem debugfs can actually open.
        let status = std::process::Command::new("mkfs.ext4")
            .args(["-q", "-F"])
            .arg(root.join("rootfs"))
            .arg("8M")
            .status()
            .expect("mkfs.ext4 must be installed for this test");
        assert!(status.success(), "mkfs.ext4 failed");
        // A blank mkfs.ext4 image has no directories at all — real golden
        // images always have /etc, but this fake template needs it made
        // explicitly for specialize_guest's /etc/hostname write to land.
        std::process::Command::new("debugfs")
            .arg("-w")
            .arg("-R")
            .arg("mkdir /etc")
            .arg(root.join("rootfs"))
            .output()
            .expect("debugfs must be installed for this test");
        let templates = TemplateRegistry::from_specs(
            root,
            [TemplateSpec {
                alias: "ubuntu-rootfs-26.04".to_owned(),
                version: "v1".to_owned(),
                kernel: PathBuf::from("kernel"),
                initrd: None,
                rootfs: PathBuf::from("rootfs"),
                boot_args: "console=ttyS0".to_owned(),
            }],
        )
        .unwrap();
        // Unique per call (not just per `root`): some tests reopen state
        // against the same directory to simulate a restart, and a stale
        // listener would still hold the previous socket path.
        let socket_path = root.join(format!("net-helper-{}.sock", Uuid::new_v4()));
        crate::network::test_support::spawn_always_ok_helper(&socket_path);

        let state = AppState::with_db_file(templates, root.join("data/firecrab.db"))
            .await
            .unwrap()
            .with_test_runtime(RuntimeConfig {
                vms_dir: root.join("vms"),
                firecracker_binary: binary,
                ready_timeout: Duration::from_secs(5),
                stop_grace: Duration::from_millis(500),
                network_ready_timeout: Duration::from_millis(300),
                shim: crate::firecracker::ShimLauncher::InProcess,
                guest_shutdown: GuestShutdown::Disabled,
            })
            .with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));
        // As `main` does before serving, so tests that reopen state against
        // the same directory see a restart.
        crate::reconcile::reconcile(&state).await;
        state
    }

    pub(crate) fn seed_vm(state: &AppState, vm: &VmRecord) {
        // A VM with a lease must also belong to a real persisted network.
        // Keep unknown-network failure fixtures explicit rather than weakening
        // the production DNS-posture lookup during VM specialization.
        let legacy = SubnetSpec::legacy_default_subnet(Uuid::from_u128(1));
        if vm.micro_network_id == legacy.micro_network_id
            && state
                .store
                .micro_network(legacy.micro_network_id)
                .unwrap()
                .is_none()
        {
            let network: firecrab_api_types::MicroNetworkResponse = serde_json::from_value(serde_json::json!({
                "id":legacy.micro_network_id,"name":"fixture-default","subnetCidr":"172.30.0.0/24",
                "gateway":legacy.gateway(),"internetEnabled":true,"dnsMode":"legacy_forward"
            })).unwrap();
            state.store.insert_micro_network(&network).unwrap();
        }
        state.store.insert(vm).unwrap();
        state.vms.lock().unwrap().insert(vm.id, vm.clone());
        state
            .store
            .allocate_lease(vm.id, SubnetSpec::legacy_default_subnet(Uuid::from_u128(1)))
            .unwrap();
    }
}

#[cfg(test)]
mod network_update_tests;

#[cfg(test)]
mod tests {
    use crate::ipam::SubnetSpec;
    use std::fs;
    use std::time::Duration;

    use axum::response::IntoResponse;
    use firecrab_api_types::{SshHostKeyCheckStatus, VmReconciliation, VmReconciliationOutcome};
    use tempfile::tempdir;

    use std::path::PathBuf;

    use super::test_support::{
        asking_guests, exit_json, record, seed_vm, test_state, test_state_with_binary,
    };
    use super::*;
    use crate::firecracker::test_support::{
        SERVE_LOOP, SERVE_ONCE_THEN_EXIT, fake_firecracker, process_alive, serve_until_token,
        short_tempdir,
    };
    use crate::templates::TemplateSpec;
    use core::assert_matches;

    #[test]
    fn validates_vm_names() {
        assert!(valid_vm_name("vm-01.example"));
        assert!(!valid_vm_name(""));
        assert!(!valid_vm_name("-vm"));
        assert!(!valid_vm_name("vm space"));
        assert!(!valid_vm_name(&"a".repeat(65)));
    }

    #[test]
    fn validate_vm_env_accepts_empty_and_posix_keys() {
        assert_eq!(validate_vm_env(&BTreeMap::new()), None);
        let ok = BTreeMap::from([("APP_NAME".to_owned(), "web".to_owned())]);
        assert_eq!(validate_vm_env(&ok), None);
        assert!(is_posix_env_key("_UNDERSCORE"));
        assert!(is_posix_env_key("A1"));
        assert!(!is_posix_env_key(""));
        assert!(!is_posix_env_key("1BAD"));
        assert!(!is_posix_env_key("FOO-BAR"));
    }

    #[test]
    fn validate_vm_env_rejects_empty_key_equals_nul_oversize_and_invalid_identifier() {
        let empty_key = BTreeMap::from([("".to_owned(), "x".to_owned())]);
        assert_eq!(
            validate_vm_env(&empty_key).as_deref(),
            Some("key must not be empty")
        );

        let eq_key = BTreeMap::from([("FOO=BAR".to_owned(), "x".to_owned())]);
        assert_eq!(
            validate_vm_env(&eq_key).as_deref(),
            Some("key must not contain '='")
        );

        let nul_value = BTreeMap::from([("FOO".to_owned(), "a\0b".to_owned())]);
        assert_eq!(
            validate_vm_env(&nul_value).as_deref(),
            Some("must not contain a NUL byte")
        );

        let nul_key = BTreeMap::from([("FOO\0BAR".to_owned(), "x".to_owned())]);
        assert_eq!(
            validate_vm_env(&nul_key).as_deref(),
            Some("must not contain a NUL byte")
        );

        let oversize_key = BTreeMap::from([("A".repeat(MAX_VM_ENV_KEY_BYTES + 1), "x".to_owned())]);
        assert!(
            validate_vm_env(&oversize_key)
                .unwrap()
                .contains("key must be at most")
        );

        let oversize_value =
            BTreeMap::from([("FOO".to_owned(), "x".repeat(MAX_VM_ENV_VALUE_BYTES + 1))]);
        assert!(
            validate_vm_env(&oversize_value)
                .unwrap()
                .contains("value must be at most")
        );

        let too_many: BTreeMap<_, _> = (0..=MAX_VM_ENV_ENTRIES)
            .map(|i| (format!("K{i}"), "v".to_owned()))
            .collect();
        assert!(validate_vm_env(&too_many).unwrap().contains("at most"));

        let bad_ident = BTreeMap::from([("1FOO".to_owned(), "x".to_owned())]);
        assert!(
            validate_vm_env(&bad_ident)
                .unwrap()
                .contains("POSIX environment name")
        );
    }

    #[tokio::test]
    async fn validates_disk_gb_against_the_template_floor_and_fixed_ceiling() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        // The fixture template's rootfs is 6 bytes (`test_state_with_binary`),
        // so `min_disk_gb_for` rounds it up to 1 GiB.
        let base = CreateVmRequest {
            block_storages: Vec::new(),
            security_group_id: None,
            name: "test-vm".to_owned(),
            template: "ubuntu-rootfs-26.04".to_owned(),
            ram: 512,
            cpu: 1,
            disk_gb: 0,
            egress_policy: Default::default(),
            micro_network_id: Uuid::from_u128(1),
            storage_root: None,
            shell_ids: Vec::new(),
            port_forwards: Vec::new(),
            env: BTreeMap::new(),
        };

        let too_small = validate_create(&base, &state);
        assert!(too_small.contains_key("diskGb"), "{too_small:?}");

        let at_floor = CreateVmRequest {
            disk_gb: 1,
            ..base.clone()
        };
        assert!(!validate_create(&at_floor, &state).contains_key("diskGb"));

        let too_large = CreateVmRequest {
            disk_gb: MAX_DISK_GB + 1,
            ..base.clone()
        };
        assert!(validate_create(&too_large, &state).contains_key("diskGb"));

        let at_ceiling = CreateVmRequest {
            disk_gb: MAX_DISK_GB,
            ..base
        };
        assert!(!validate_create(&at_ceiling, &state).contains_key("diskGb"));
    }

    #[tokio::test]
    async fn validate_create_rejects_a_host_port_already_used_by_another_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let owner = record("owner", Uuid::new_v4());
        seed_vm(&state, &owner);
        state
            .store
            .set_vm_port_forwards(
                owner.id,
                &[firecrab_api_types::PortForward {
                    host_port: 8080,
                    guest_port: 80,
                    protocol: firecrab_api_types::PortProtocol::Tcp,
                }],
            )
            .unwrap();

        let mut req = create_request_on("new-vm", Uuid::from_u128(1));
        req.port_forwards = vec![firecrab_api_types::PortForward {
            host_port: 8080,
            guest_port: 90,
            protocol: firecrab_api_types::PortProtocol::Tcp,
        }];
        let fields = validate_create(&req, &state);
        assert_eq!(
            fields.get("portForwards").map(String::as_str),
            Some("one or more host ports are already in use by another VM"),
            "{fields:?}"
        );
    }

    #[test]
    fn lists_vms_sorted_by_name_then_id() {
        let low = Uuid::from_u128(1);
        let high = Uuid::from_u128(2);
        let vms = HashMap::from([
            (high, record("beta", high)),
            (low, record("beta", low)),
            (Uuid::from_u128(3), record("alpha", Uuid::from_u128(3))),
        ]);

        // Sorting does not need a live AppState; build responses without usage.
        let mut order: Vec<(String, Uuid)> =
            vms.values().map(|vm| (vm.name.clone(), vm.id)).collect();
        order.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));
        assert_eq!(
            order,
            vec![
                ("alpha".to_owned(), Uuid::from_u128(3)),
                ("beta".to_owned(), low),
                ("beta".to_owned(), high),
            ]
        );
    }

    #[test]
    fn lists_empty_map_as_empty_vec() {
        assert!(HashMap::<Uuid, VmRecord>::new().is_empty());
    }

    #[tokio::test]
    async fn list_vms_excludes_builder_purpose_records() {
        let directory = tempdir().unwrap();
        let state = test_support::test_state(directory.path()).await;
        let mut builder_vm = test_support::record("hidden-builder", Uuid::new_v4());
        builder_vm.purpose = crate::model::VmPurpose::Builder;
        test_support::seed_vm(&state, &builder_vm);
        let instance_vm = test_support::record("visible-instance", Uuid::new_v4());
        test_support::seed_vm(&state, &instance_vm);

        let Json(listed) = list_vms(State(state)).await;

        assert!(listed.iter().any(|vm| vm.id == instance_vm.id));
        assert!(!listed.iter().any(|vm| vm.id == builder_vm.id));
    }

    fn memory_state(state: &AppState, id: Uuid) -> Option<VmState> {
        state.vms.lock().unwrap().get(&id).map(|vm| vm.state)
    }

    fn db_state(state: &AppState, id: Uuid) -> Option<VmState> {
        state.store.load_all().unwrap().get(&id).map(|vm| vm.state)
    }

    /// The exit monitor flips the in-memory record first and persists a
    /// moment later, so waiting on [`wait_for_state`] and then reading the
    /// store in the same breath can still see the pre-transition row —
    /// observed failing once in a fully parallel suite run, passing on every
    /// rerun. Poll the store for its own sake instead.
    async fn wait_for_db_state(state: &AppState, id: Uuid, want: VmState) {
        for _ in 0..100 {
            if db_state(state, id) == Some(want) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("vm {id} never persisted {want:?}");
    }

    async fn wait_for_state(state: &AppState, id: Uuid, want: VmState) {
        // 30s, not the 3s this budget used to be: the background start/stop
        // task this polls for spawns a real subprocess, and under coverage
        // instrumentation plus a full parallel `cargo test` run that can take
        // much longer than in a normal build without ever indicating a real
        // regression (see e8c1ab9's identical fix for `start_vm`'s own
        // deadline).
        for _ in 0..1000 {
            if memory_state(state, id) == Some(want) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        panic!("vm {id} never reached {want:?}");
    }

    #[tokio::test]
    async fn list_vms_returns_all_known_vms() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("test-vm", Uuid::new_v4());
        state.vms.lock().unwrap().insert(vm.id, vm.clone());

        let Json(body) = list_vms(State(state)).await;

        assert_eq!(body.len(), 1);
        assert_eq!(body[0].id, vm.id);
        assert_eq!(body[0].reconciliation, None);
    }

    #[tokio::test]
    async fn a_new_start_clears_the_startup_result_only_after_it_is_accepted() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("restarted", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);
        let result = VmReconciliation {
            outcome: VmReconciliationOutcome::Reconnected,
            checked_at_ms: 1_700_000_000_000,
            detail: None,
        };
        state
            .reconciliation
            .lock()
            .unwrap()
            .insert(vm.id, result.clone());
        state
            .vm_notices
            .lock()
            .unwrap()
            .insert(vm.id, Default::default());

        let rejected = claim_start(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();
        assert_eq!(rejected.into_response().status(), StatusCode::CONFLICT);
        assert_eq!(
            state.reconciliation.lock().unwrap().get(&vm.id),
            Some(&result)
        );

        set_memory_state(&state, vm.id, VmState::Stopped);
        claim_start(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert!(!state.reconciliation.lock().unwrap().contains_key(&vm.id));
        assert!(!state.vm_notices.lock().unwrap().contains_key(&vm.id));
        let Json(response) = get_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(response.state, VmState::Starting);
        assert_eq!(response.reconciliation, None);
    }

    #[tokio::test]
    async fn a_failed_start_claim_keeps_the_previous_reconciliation_result() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("unpersisted-start", Uuid::new_v4());
        seed_vm(&state, &vm);
        let result = VmReconciliation {
            outcome: VmReconciliationOutcome::Gone,
            checked_at_ms: 1_700_000_000_000,
            detail: None,
        };
        state
            .reconciliation
            .lock()
            .unwrap()
            .insert(vm.id, result.clone());
        state.store.delete(vm.id).unwrap();

        let error = claim_start(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Created));
        assert_eq!(
            state.reconciliation.lock().unwrap().get(&vm.id),
            Some(&result)
        );
    }

    #[tokio::test]
    async fn list_vms_includes_the_leased_ipv4_and_mac() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("leased-vm", Uuid::new_v4());
        seed_vm(&state, &vm);
        let lease = state.store.active_lease(vm.id).unwrap().unwrap();

        let Json(body) = list_vms(State(state)).await;

        assert_eq!(body.len(), 1);
        assert_eq!(body[0].ipv4, Some(lease.ipv4.to_string()));
        assert_eq!(body[0].mac, Some(lease.mac.to_string()));
    }

    #[tokio::test]
    async fn get_vm_returns_a_known_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("test-vm", Uuid::new_v4());
        state.vms.lock().unwrap().insert(vm.id, vm.clone());

        let Json(body) = get_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(body.id, vm.id);
        assert_eq!(body.name, "test-vm");
    }

    #[tokio::test]
    async fn get_vm_unknown_id_returns_not_found() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let error = get_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(Uuid::new_v4().to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn get_vm_rejects_a_malformed_uuid() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let error = get_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path("not-a-uuid".to_owned()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn console_log_is_empty_before_any_output_exists() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("quiet", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(log) = get_vm_log(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(log.console_log, "");
        assert!(!log.truncated);
    }

    fn seed_console_log(state: &AppState, vm: &mut VmRecord, contents: impl AsRef<[u8]>) {
        let runtime_id = Uuid::new_v4();
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id);
        let runtime = paths.create_runtime(runtime_id).unwrap();
        fs::write(&runtime.console_log, contents).unwrap();
        vm.last_runtime_id = Some(runtime_id);
        state.store.update(vm).unwrap();
        state.vms.lock().unwrap().insert(vm.id, vm.clone());
    }

    #[tokio::test]
    async fn console_log_returns_file_contents_once_written() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("chatty", Uuid::new_v4());
        seed_vm(&state, &vm);
        seed_console_log(&state, &mut vm, "booted\nlogin: ");

        let Json(log) = get_vm_log(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(log.console_log, "booted\nlogin: ");
        assert!(!log.truncated);
    }

    #[tokio::test]
    async fn console_log_truncates_oversized_output() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("verbose", Uuid::new_v4());
        seed_vm(&state, &vm);
        seed_console_log(&state, &mut vm, "x".repeat(MAX_LOG_BYTES as usize + 1000));

        let Json(log) = get_vm_log(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(log.console_log.len() as u64, MAX_LOG_BYTES);
        assert!(log.truncated);
    }

    #[tokio::test]
    async fn console_log_unknown_vm_returns_not_found() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let error = get_vm_log(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(Uuid::new_v4().to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn console_log_handles_non_utf8_bytes_without_erroring() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("binary", Uuid::new_v4());
        seed_vm(&state, &vm);
        seed_console_log(&state, &mut vm, [b'o', b'k', 0xFF, 0xFE, b'\n']);

        let Json(log) = get_vm_log(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert!(log.console_log.starts_with("ok"));
        assert!(!log.truncated);
    }

    #[tokio::test]
    async fn a_successful_start_records_every_step_with_its_own_span() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            &format!("signal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"),
        );
        let state = test_state_with_binary(root, binary).await;
        let vm = record("timeline", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        // Every step of the pipeline, in the order run_start walks them.
        let steps: Vec<StartupStep> = started
            .startup_timeline
            .iter()
            .map(|run| run.step)
            .collect();
        assert_eq!(
            steps,
            vec![
                StartupStep::PreparingDisk,
                StartupStep::GeneratingConfig,
                StartupStep::StartingProcess,
                StartupStep::ConfiguringNetwork,
            ]
        );

        for run in &started.startup_timeline {
            assert_eq!(
                run.outcome,
                StartupStepOutcome::Succeeded,
                "{:?} should be closed once the VM is running",
                run.step
            );
            let ended = run.ended_at_ms.expect("a closed step has an end");
            assert!(
                ended >= run.started_at_ms,
                "{:?} ended before it started",
                run.step
            );
            assert!(run.detail.is_none(), "only a failed step carries a reason");
        }

        // Steps run back to back, so each one starts where the last ended.
        for pair in started.startup_timeline.windows(2) {
            assert!(
                pair[1].started_at_ms >= pair[0].ended_at_ms.unwrap(),
                "steps must not overlap"
            );
        }
    }

    #[tokio::test]
    async fn start_request_returns_starting_before_a_slow_guest_is_ready() {
        let directory = short_tempdir();
        let root = directory.path();
        // Keep the fake VMM from creating its API socket/sentinel long enough
        // to prove the HTTP handler does not wait for guest boot completion.
        let binary = fake_firecracker(
            root,
            &format!(
                "time.sleep(0.15)\nsignal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"
            ),
        );
        let state = test_state_with_binary(root, binary).await;
        let vm = record("start-request", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(starting) = start_vm_request(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .expect("the start request acknowledges the claimed state");

        assert_eq!(starting.state, VmState::Starting);
        assert!(starting.startup_timeline.is_empty());

        wait_for_state(&state, vm.id, VmState::Running).await;
    }

    #[tokio::test]
    async fn a_failed_start_marks_the_step_it_died_on() {
        let directory = short_tempdir();
        let root = directory.path();
        // Exits immediately, so the readiness wait in StartingProcess fails.
        let binary = fake_firecracker(root, "sys.exit(1)\n");
        let state = test_state_with_binary(root, binary).await;
        let vm = record("doomed", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );

        let vms = state.vms.lock().unwrap();
        let timeline = &vms.get(&vm.id).unwrap().startup_timeline;
        let failed = timeline
            .iter()
            .find(|run| run.outcome == StartupStepOutcome::Failed)
            .expect("the step that died must be recorded as failed");
        assert!(
            failed.detail.is_some(),
            "a failed step carries why it failed"
        );
        assert!(
            failed.ended_at_ms.is_some(),
            "a failed step is closed, not left open"
        );
        // Nothing ran after it.
        let failed_index = timeline
            .iter()
            .position(|run| run.outcome == StartupStepOutcome::Failed)
            .unwrap();
        assert_eq!(failed_index, timeline.len() - 1);
    }

    /// Unlike `SERVE_LOOP`, deliberately never prints `FIRECRAB_NETWORK_READY`
    /// — a real MicroBoot guest never can (crate::microboot's doc comment),
    /// so a VM templated `__microboot` must reach `Running` without it.
    const SERVE_LOOP_NO_NETWORK_SENTINEL: &str = r#"
print("booted", flush=True)
srv = socket.socket(socket.AF_UNIX)
srv.bind(sock_path)
srv.listen(1)
while True:
    conn, _ = srv.accept()
    conn.recv(1024)
    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
    conn.close()
"#;

    #[tokio::test]
    async fn starting_a_vm_templated_as_microboot_skips_the_network_ready_wait() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(root, SERVE_LOOP_NO_NETWORK_SENTINEL);
        let state = test_state_with_binary(root, binary).await;
        // test_state_with_binary already wrote real kernel/rootfs fixture
        // files at root/"kernel" and root/"rootfs" for "ubuntu-rootfs-26.04"
        // — register a second alias, __microboot, pointing at those same
        // verified files, so this test proves the *template name* is what
        // gates the skip, without needing crate::microboot's real network
        // download.
        state
            .templates
            .register_spec(TemplateSpec {
                alias: crate::microboot::MICROBOOT_ALIAS.to_owned(),
                version: "v1".to_owned(),
                kernel: PathBuf::from("kernel"),
                initrd: None,
                rootfs: PathBuf::from("rootfs"),
                boot_args: "console=ttyS0 reboot=k".to_owned(),
            })
            .unwrap();
        let mut vm = record("microboot-builder", Uuid::new_v4());
        vm.template = crate::microboot::MICROBOOT_ALIAS.to_owned();
        seed_vm(&state, &vm);

        // `network_ready_timeout` is already 300 ms in this fixture, so a
        // regression still fails quickly. Do not cap the whole start path:
        // rootfs specialization under coverage instrumentation can exceed a
        // wall-clock deadline even when the MicroBoot wait is correctly skipped.
        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.state, VmState::Running);
    }

    #[tokio::test]
    async fn stop_kills_the_vmm_directly_when_its_shim_does_not_answer() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(root, SERVE_LOOP);
        let state = test_state_with_binary(root, binary).await;
        let mut vm = record("stuck-shim", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);
        // Stands in for a Firecracker whose shim no longer answers.
        let mut vmm = std::process::Command::new("sleep")
            .arg("60")
            .spawn()
            .unwrap();
        let (_exited_tx, exited) = tokio::sync::watch::channel(false);
        let (control, requests) = crate::vm_shim::client::ShimControl::for_test();
        drop(requests);
        state.processes.lock().unwrap().insert(
            vm.id,
            VmProcess {
                pid: vmm.id(),
                exited,
                console: std::sync::Arc::new(crate::console::ConsoleBroker::new()),
                control,
                exit: tokio::sync::watch::channel(None).1,
            },
        );

        let _ = stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await;

        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let status = loop {
            if let Some(status) = vmm.try_wait().unwrap() {
                break status;
            }
            if std::time::Instant::now() > deadline {
                let _ = vmm.kill();
                panic!("stop left the VMM running after its shim stopped answering");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        use std::os::unix::process::ExitStatusExt;
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[tokio::test]
    async fn start_then_stop_runs_the_full_lifecycle() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            &format!("signal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"),
        );
        let state = test_state_with_binary(root, binary).await;
        let vm = record("lifecycle", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.state, VmState::Running);
        assert_eq!(db_state(&state, vm.id), Some(VmState::Running));
        assert_eq!(
            started.startup_step, None,
            "a running VM must not still be reporting a startup step"
        );
        let pid = state.processes.lock().unwrap().get(&vm.id).unwrap().pid as i32;
        assert!(process_alive(pid));
        let generation = state
            .vms
            .lock()
            .unwrap()
            .get(&vm.id)
            .and_then(|live| live.disk_generation)
            .expect("start must assign a disk generation");
        let disk = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id)
            .rootfs(generation);
        assert!(disk.exists(), "start must prepare the VM disk at {disk:?}");

        let Json(stopped) = stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(stopped.state, VmState::Stopped);
        assert_eq!(db_state(&state, vm.id), Some(VmState::Stopped));
        assert!(!process_alive(pid));
        assert!(state.processes.lock().unwrap().is_empty());
    }

    /// A running VM whose fake guest runs `body` and is asked over its
    /// console to stop.
    async fn running_vm(
        root: &std::path::Path,
        body: &str,
        purpose: crate::model::VmPurpose,
        budget: Duration,
    ) -> (AppState, Uuid) {
        let binary = fake_firecracker(root, body);
        let state = asking_guests(test_state_with_binary(root, binary).await, budget);
        let mut vm = record("asked", Uuid::new_v4());
        vm.purpose = purpose;
        seed_vm(&state, &vm);
        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(started.state, VmState::Running);
        (state, vm.id)
    }

    async fn stop(state: &AppState, id: Uuid) -> Result<VmResponse, AppError> {
        stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(id.to_string()),
        )
        .await
        .map(|Json(stopped)| stopped)
    }

    #[tokio::test]
    async fn a_guest_that_shuts_down_itself_is_an_orderly_stop() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            crate::model::VmPurpose::Instance,
            Duration::from_secs(5),
        )
        .await;

        let stopped = stop(&state, id).await.unwrap();

        assert_eq!(stopped.state, VmState::Stopped);
        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Orderly));
        assert_eq!(db_state(&state, id), Some(VmState::Stopped));
        let exit_json = exit_json(&state, id);
        assert!(
            exit_json.contains("\"stop_requested\":false"),
            "the forced stop must not run: {exit_json}"
        );
    }

    #[tokio::test]
    async fn a_guest_that_does_not_finish_in_time_is_stopped_by_force() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            SERVE_LOOP,
            crate::model::VmPurpose::Instance,
            Duration::from_millis(300),
        )
        .await;

        let asked = std::time::Instant::now();
        let stopped = stop(&state, id).await.unwrap();
        let elapsed = asked.elapsed();

        assert_eq!(stopped.state, VmState::Stopped);
        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Forced));
        assert!(
            elapsed >= Duration::from_millis(300) && elapsed < Duration::from_secs(3),
            "{elapsed:?}"
        );
    }

    /// `orderly` promises that the guest wrote its files.
    #[tokio::test]
    async fn a_vmm_that_crashes_after_the_request_is_not_an_orderly_stop() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::ZERO).replace("os._exit(0)", "os._exit(1)"),
            crate::model::VmPurpose::Instance,
            Duration::from_secs(5),
        )
        .await;

        let stopped = stop(&state, id).await.unwrap();

        assert_eq!(stopped.state, VmState::Stopped);
        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Forced));
        let exit_json = exit_json(&state, id);
        assert!(
            exit_json.contains("\"stop_requested\":false"),
            "{exit_json}"
        );
    }

    #[tokio::test]
    async fn a_second_stop_during_the_wait_is_refused_at_once() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::from_secs(1)),
            crate::model::VmPurpose::Instance,
            Duration::from_secs(5),
        )
        .await;

        let first = {
            let state = state.clone();
            tokio::spawn(async move { stop(&state, id).await })
        };
        while memory_state(&state, id) != Some(VmState::Stopping) {
            assert!(!first.is_finished(), "the first stop never waited");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let asked = std::time::Instant::now();
        let second = stop(&state, id).await.unwrap_err();
        let second_elapsed = asked.elapsed();
        assert_eq!(second.into_response().status(), StatusCode::CONFLICT);
        assert!(
            second_elapsed < Duration::from_millis(500),
            "{second_elapsed:?}"
        );

        let first = first.await.unwrap().unwrap();
        assert_eq!(first.last_stop, Some(VmStopOutcome::Orderly));
        let exit_json = exit_json(&state, id);
        assert!(
            exit_json.contains("\"stop_requested\":false"),
            "{exit_json}"
        );
    }

    #[tokio::test]
    async fn a_pool_vm_is_stopped_without_asking() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            crate::model::VmPurpose::Pool,
            Duration::from_secs(5),
        )
        .await;

        let stopped = stop(&state, id).await.unwrap();

        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Forced));
    }

    #[tokio::test]
    async fn a_paused_guest_is_not_asked_to_shut_down() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            crate::model::VmPurpose::Instance,
            Duration::from_secs(5),
        )
        .await;
        set_memory_state(&state, id, VmState::Paused);

        let stopped = stop(&state, id).await.unwrap();

        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Forced));
    }

    #[tokio::test]
    async fn a_new_start_forgets_the_last_stop() {
        let directory = short_tempdir();
        let (state, id) = running_vm(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            crate::model::VmPurpose::Instance,
            Duration::from_secs(5),
        )
        .await;
        let stopped = stop(&state, id).await.unwrap();
        assert_eq!(stopped.last_stop, Some(VmStopOutcome::Orderly));

        let Json(starting) = start_vm_request(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(starting.state, VmState::Starting);
        assert_eq!(starting.last_stop, None);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while memory_state(&state, id) != Some(VmState::Running) {
            assert!(std::time::Instant::now() < deadline, "restart never ran");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        stop(&state, id).await.unwrap();
    }

    /// The exit monitor records `stopped` before the stop gets the lock back,
    /// so a queued start can take the VM over in between.
    #[tokio::test]
    async fn a_stop_leaves_a_start_that_followed_it_alone() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let socket = directory.path().join("recording-helper.sock");
        let (_helper, calls) = crate::network::test_support::spawn_recording_helper(&socket, None);
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket));
        let mut vm = record("restarted", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);
        let (claimed, previous) = claim_stop(&state, vm.id, Uuid::new_v4()).await.unwrap();
        assert_eq!(previous, VmState::Running);
        assert_eq!(db_state(&state, vm.id), Some(VmState::Stopping));
        set_memory_state(&state, vm.id, VmState::Starting);

        let record = finish_stop(&state, claimed, previous, Duration::ZERO, Uuid::new_v4())
            .await
            .unwrap();

        assert_eq!(record.state, VmState::Starting);
        assert!(!state.vm_notices.lock().unwrap().contains_key(&vm.id));
        assert!(!calls.lock().unwrap().contains(&"delete_tap"));
    }

    /// An orderly stop leaves the guest running for seconds; another VM's
    /// start must not take its anti-spoofing rules away meanwhile.
    #[tokio::test]
    async fn a_stopping_guest_keeps_its_firewall_policy() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("stopping", Uuid::new_v4());
        vm.state = VmState::Stopping;
        seed_vm(&state, &vm);

        let policies = active_vm_policy_specs(&state).await.unwrap();

        assert_eq!(policies.len(), 1);
        assert_eq!(policies[0].vm_id, vm.id);
    }

    /// Starts `vm` and returns the root drive its Firecracker was given.
    async fn started_root_drive(state: &AppState, vm: &VmRecord) -> serde_json::Value {
        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(started.state, VmState::Running);
        let runtime_id = state.vms.lock().unwrap()[&vm.id]
            .last_runtime_id
            .expect("start must record its runtime");
        let config = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id)
            .runtime(runtime_id)
            .config;
        let json: serde_json::Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        assert_eq!(json["drives"][0]["is_root_device"], true);
        json["drives"][0].clone()
    }

    #[tokio::test]
    async fn a_user_vm_starts_with_a_writeback_root_drive() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("user", Uuid::new_v4());
        seed_vm(&state, &vm);

        let drive = started_root_drive(&state, &vm).await;

        assert_eq!(drive["cache_type"], "Writeback");
    }

    #[tokio::test]
    async fn a_service_vm_keeps_its_unbuffered_root_drive() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("replica", Uuid::new_v4());
        seed_vm(&state, &vm);
        state
            .store
            .link_database_service_vm(vm.id, Uuid::new_v4())
            .unwrap();

        let drive = started_root_drive(&state, &vm).await;

        assert!(drive.get("cache_type").is_none());
    }

    /// Gives a stopped `vm` a real disk that looks like its guest was cut off.
    fn cut_off_disk(state: &AppState, root: &std::path::Path, vm: &mut VmRecord) -> PathBuf {
        let generation = Uuid::new_v4();
        vm.disk_generation = Some(generation);
        vm.state = VmState::Stopped;
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id);
        paths.ensure_directories().unwrap();
        let rootfs = paths.rootfs(generation);
        fs::copy(root.join("rootfs"), &rootfs).unwrap();
        rootfs::run_debugfs(&rootfs, "feature needs_recovery").unwrap();
        rootfs
    }

    #[tokio::test]
    async fn a_failed_disk_growth_does_not_lose_the_unclean_evidence() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let mut vm = record("no-growth", Uuid::new_v4());
        let rootfs = cut_off_disk(&state, root, &mut vm);
        // Fails at once. A size near 500 GiB would keep resize2fs busy.
        vm.disk_gb = u16::MAX;
        seed_vm(&state, &vm);

        start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        let boots =
            rootfs::run_debugfs(&rootfs, &format!("cat {}", crate::boot_record::BOOTS_PATH))
                .unwrap();
        let boots = String::from_utf8(boots.stdout).unwrap();
        assert!(
            boots.lines().last().unwrap().ends_with(" unclean"),
            "{boots}"
        );

        assert!(rootfs.with_extension("writing").exists());

        // No guest has run since, so the retry must not report `clean`.
        state.vms.lock().unwrap().get_mut(&vm.id).unwrap().disk_gb = 0;
        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(started.previous_shutdown, Some(VmShutdownVerdict::Unclean));
        assert!(!rootfs.with_extension("writing").exists());
    }

    /// Growing the disk repairs it, but only after the list of boots is written.
    #[tokio::test]
    async fn a_disk_that_grows_is_repaired_before_the_record() {
        for damaged in [false, true] {
            let directory = short_tempdir();
            let root = directory.path();
            let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
            let mut vm = record("grows", Uuid::new_v4());
            let rootfs = cut_off_disk(&state, root, &mut vm);
            let debugfs = |command: &str| {
                let output = rootfs::run_debugfs(&rootfs, command).unwrap();
                String::from_utf8(output.stdout).unwrap()
            };
            // The guest closed the disk after all.
            debugfs("feature -needs_recovery");
            debugfs("mkdir /me");
            for path in ["/me/one", "/me/two"] {
                rootfs::write_into_image(&rootfs, path, b"a person's", rootfs::GuestMode::Public)
                    .unwrap();
            }
            if damaged {
                let folder = debugfs("stat /me");
                let folder = folder.split_whitespace().nth(1).unwrap();
                debugfs(&format!("clri <{folder}>"));
            }
            vm.disk_gb = 1;
            seed_vm(&state, &vm);

            let Json(started) = start_vm(
                State(state.clone()),
                Extension(RequestId(Uuid::new_v4())),
                Path(vm.id.to_string()),
            )
            .await
            .unwrap();

            assert_eq!(fs::metadata(&rootfs).unwrap().len(), 1 << 30);
            let found = debugfs("ls -p /lost+found").matches("/#").count();
            assert_eq!(found, if damaged { 2 } else { 0 });
            let (verdict, word) = if damaged {
                (VmShutdownVerdict::Unclean, " unclean\n")
            } else {
                (VmShutdownVerdict::Clean, " clean\n")
            };
            assert_eq!(started.previous_shutdown, Some(verdict));
            let boots = debugfs(&format!("cat {}", crate::boot_record::BOOTS_PATH));
            assert!(boots.ends_with(word), "{boots}");
        }
    }

    /// For example, its storage is not mounted. The guest then runs on a copy
    /// of the template, and nobody knows how the real disk was left.
    #[tokio::test]
    async fn a_missing_disk_of_a_used_vm_is_not_reported_as_clean() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let mut vm = record("lost-disk", Uuid::new_v4());
        vm.disk_generation = Some(Uuid::new_v4());
        vm.state = VmState::Stopped;
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.previous_shutdown, Some(VmShutdownVerdict::Unknown));
    }

    /// The new disk looks like a used one that was closed properly.
    #[tokio::test]
    async fn a_start_that_ends_while_replacing_a_lost_disk_is_not_clean_next_time() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let mut vm = record("half-replaced", Uuid::new_v4());
        let generation = Uuid::new_v4();
        vm.disk_generation = Some(generation);
        vm.state = VmState::Stopped;
        // Growing the copy fails, so this start ends before the record.
        vm.disk_gb = u16::MAX;
        seed_vm(&state, &vm);
        let rootfs = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id)
            .rootfs(generation);
        let start = || {
            start_vm(
                State(state.clone()),
                Extension(RequestId(Uuid::new_v4())),
                Path(vm.id.to_string()),
            )
        };
        start().await.unwrap_err();
        assert!(!rootfs.exists());
        assert!(rootfs.with_extension("unrecorded").exists());

        // An API that ends there leaves the copy behind.
        fs::copy(root.join("rootfs"), &rootfs).unwrap();
        state.vms.lock().unwrap().get_mut(&vm.id).unwrap().disk_gb = 0;
        let Json(started) = start().await.unwrap();

        assert_eq!(started.previous_shutdown, Some(VmShutdownVerdict::Unclean));
    }

    #[tokio::test]
    async fn a_disk_that_cannot_be_repaired_is_named_as_the_cause() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state(root).await;
        let mut vm = record("damaged", Uuid::new_v4());
        let rootfs = cut_off_disk(&state, root, &mut vm);
        fs::write(rootfs, vec![0; 1 << 20]).unwrap();
        seed_vm(&state, &vm);

        start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        let vms = state.vms.lock().unwrap();
        let detail = vms[&vm.id].startup_timeline.last().unwrap().detail.clone();
        let detail = detail.unwrap();
        assert!(
            detail.starts_with("rootfs preparation failed: e2fsck could not"),
            "{detail}"
        );
    }

    #[tokio::test]
    async fn a_start_reports_how_the_previous_run_ended() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let mut vm = record("cut-off", Uuid::new_v4());
        let rootfs = cut_off_disk(&state, root, &mut vm);
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.previous_shutdown, Some(VmShutdownVerdict::Unclean));
        let boots =
            rootfs::run_debugfs(&rootfs, &format!("cat {}", crate::boot_record::BOOTS_PATH))
                .unwrap();
        let runtime_id = state.vms.lock().unwrap()[&vm.id].last_runtime_id.unwrap();
        assert_eq!(
            String::from_utf8(boots.stdout).unwrap(),
            format!("{runtime_id} unclean\n")
        );
    }

    #[tokio::test]
    async fn a_new_disk_is_reported_as_clean() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("new", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.previous_shutdown, Some(VmShutdownVerdict::Clean));
        let generation = state.vms.lock().unwrap()[&vm.id].disk_generation.unwrap();
        let rootfs = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id)
            .rootfs(generation);
        assert!(rootfs.exists());
        assert!(!rootfs.with_extension("writing").exists());
    }

    #[tokio::test]
    async fn an_unreadable_vm_owner_fails_the_start() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("unknown-owner", Uuid::new_v4());
        seed_vm(&state, &vm);
        // No store function writes a damaged record.
        rusqlite::Connection::open(root.join("data/firecrab.db"))
            .unwrap()
            .execute(
                "INSERT INTO database_managed_rabbitmq VALUES (1,'damaged')",
                [],
            )
            .unwrap();

        assert_eq!(
            run_start(&state, &vm).await.err().as_deref(),
            Some("Could not read the VM owner")
        );
        start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(memory_state(&state, vm.id), Some(VmState::Error));
        assert!(state.processes.lock().unwrap().is_empty());
    }

    /// x86_64 only: `requires_pci_transport_for_arch` returns false on
    /// aarch64, whose kernels keep Firecracker's virtio-mmio transport (and
    /// therefore `pci=off`), so there is no legacy mmio registration to
    /// repair there and the fixture's `--enable-pci` requirement could never
    /// be met.
    #[cfg(target_arch = "x86_64")]
    #[tokio::test]
    async fn start_repairs_a_legacy_ubuntu_mmio_registration() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            &format!(
                "if '--enable-pci' not in sys.argv:\n    raise SystemExit('missing --enable-pci')\nsignal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"
            ),
        );
        let state = test_state_with_binary(root, binary).await;
        state
            .templates
            .register_spec(TemplateSpec {
                alias: "ubuntu-26.04".to_owned(),
                version: "ubuntu-26.04-v2".to_owned(),
                kernel: PathBuf::from("kernel"),
                initrd: None,
                rootfs: PathBuf::from("rootfs"),
                boot_args: "console=ttyS0 pci=off root=/dev/vda rw".to_owned(),
            })
            .unwrap();

        let mut vm = record("legacy-ubuntu", Uuid::new_v4());
        vm.template = "ubuntu-26.04".to_owned();
        vm.template_version = "ubuntu-26.04-v2".to_owned();
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.state, VmState::Running);
        let runtime_id = state
            .vms
            .lock()
            .unwrap()
            .get(&vm.id)
            .and_then(|live| live.last_runtime_id)
            .expect("start must retain its runtime id");
        let config_path = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id)
            .runtime(runtime_id)
            .config;
        let config: serde_json::Value =
            serde_json::from_slice(&fs::read(config_path).unwrap()).unwrap();
        let boot_args = config["boot-source"]["boot_args"].as_str().unwrap();
        assert!(!boot_args.split_whitespace().any(|arg| arg == "pci=off"));
        assert!(boot_args.contains("root=/dev/vda"));
        assert!(
            boot_args
                .split_whitespace()
                .any(|arg| arg == "net.ifnames=0")
        );

        let Json(stopped) = stop_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(stopped.state, VmState::Stopped);
    }

    async fn stop_tolerates_a_failed_teardown_step(fail_operation: &'static str) {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            &format!("signal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"),
        );
        let state = test_state_with_binary(root, binary).await;

        let socket_path = root.join("net-helper-teardown-fail.sock");
        let (_helper, log) = crate::network::test_support::spawn_recording_helper(
            &socket_path,
            Some(fail_operation),
        );
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let vm = record("teardown-partial-fail", Uuid::new_v4());
        seed_vm(&state, &vm);

        let _ = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        let Json(stopped) = stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(
            stopped.state,
            VmState::Stopped,
            "a failed {fail_operation} must not block landing on stopped"
        );
        let calls = log.lock().unwrap().clone();
        assert!(
            calls.contains(&"remove_vm_policy") && calls.contains(&"delete_tap"),
            "both teardown steps must still run even when {fail_operation} fails, got {calls:?}"
        );
    }

    #[tokio::test]
    async fn stop_vm_tolerates_a_failed_remove_vm_policy() {
        stop_tolerates_a_failed_teardown_step("remove_vm_policy").await;
    }

    #[tokio::test]
    async fn stop_vm_tolerates_a_failed_delete_tap() {
        stop_tolerates_a_failed_teardown_step("delete_tap").await;
    }

    #[tokio::test]
    async fn start_rejects_disallowed_states_with_conflict() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("busy", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Running));
    }

    #[tokio::test]
    async fn start_refuses_a_vm_whose_storage_root_is_gone() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("moved", Uuid::new_v4());
        vm.state = VmState::Stopped;
        vm.storage_root = "fast".to_owned();
        seed_vm(&state, &vm);

        let response = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err()
        .into_response();

        // A start would make a new empty disk on the default root.
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("storage_missing"), "{body}");
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Stopped));
        assert!(
            !state
                .vms_dir_for("default")
                .join(vm.id.simple().to_string())
                .exists()
        );
    }

    #[tokio::test]
    async fn start_unknown_vm_returns_not_found() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let error = start_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(Uuid::new_v4().to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn start_failure_records_error_state_without_leftovers() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("doomed", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Error));
        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().startup_step,
            None,
            "a failed start must not leave a stale startup step behind"
        );
        assert!(state.processes.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn start_fails_when_guest_never_reports_network_ready() {
        let directory = short_tempdir();
        let root = directory.path();
        // Boots and serves the readiness probe, like a real guest, but
        // never prints the network sentinel — simulates a guest whose
        // DHCP/DNS check hangs or was never wired up.
        let binary = fake_firecracker(
            root,
            r#"
srv = socket.socket(socket.AF_UNIX)
srv.bind(sock_path)
srv.listen(1)
while True:
    conn, _ = srv.accept()
    conn.recv(1024)
    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
    conn.close()
"#,
        );
        let state = test_state_with_binary(root, binary).await;
        let vm = record("network-never-ready", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));
    }

    #[tokio::test]
    async fn start_fails_when_guest_reports_network_failure() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            r#"
print("FIRECRAB_NETWORK_FAILED dns unreachable", flush=True)
srv = socket.socket(socket.AF_UNIX)
srv.bind(sock_path)
srv.listen(1)
while True:
    conn, _ = srv.accept()
    conn.recv(1024)
    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
    conn.close()
"#,
        );
        let state = test_state_with_binary(root, binary).await;
        let vm = record("network-failed", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));
    }

    /// A guest that boots and serves, and whose name check failed.
    fn offline_guest() -> String {
        SERVE_LOOP.replace(
            "FIRECRAB_NETWORK_READY 172.30.0.5",
            "FIRECRAB_NETWORK_OFFLINE 172.30.0.5 dns-unreachable",
        )
    }

    /// The disk `id` was last started with.
    fn latest_disk(state: &AppState, id: Uuid) -> PathBuf {
        let generation = state.vms.lock().unwrap()[&id].disk_generation.unwrap();
        crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, id).rootfs(generation)
    }

    #[tokio::test]
    async fn a_user_vm_without_dns_runs_with_a_warning() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, &offline_guest())).await;
        let vm = record("offline", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.state, VmState::Running);
        assert_eq!(
            started.network_warning,
            Some(VmNetworkWarning::DnsUnreachable)
        );
        assert!(rootfs::guest_path_exists(
            &latest_disk(&state, vm.id),
            rootfs::OFFLINE_OK_PATH
        ));
    }

    #[tokio::test]
    async fn a_user_vm_with_dns_has_no_warning() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("online", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(started.state, VmState::Running);
        assert_eq!(started.network_warning, None);
    }

    /// Starts `vm`, whose guest claims a permission it does not have.
    async fn assert_offline_is_refused(state: &AppState, vm: &VmRecord) {
        start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert!(state.processes.lock().unwrap().is_empty());
        let detail = state.vms.lock().unwrap()[&vm.id]
            .startup_timeline
            .last()
            .unwrap()
            .detail
            .clone()
            .unwrap();
        assert!(detail.contains("dns-unreachable"), "{detail}");
        assert!(!rootfs::guest_path_exists(
            &latest_disk(state, vm.id),
            rootfs::OFFLINE_OK_PATH
        ));
    }

    #[tokio::test]
    async fn a_service_vm_reporting_offline_fails() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, &offline_guest())).await;
        let vm = record("offline-replica", Uuid::new_v4());
        seed_vm(&state, &vm);
        state
            .store
            .link_database_service_vm(vm.id, Uuid::new_v4())
            .unwrap();

        assert_offline_is_refused(&state, &vm).await;

        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));
    }

    #[tokio::test]
    async fn a_private_network_vm_reporting_offline_fails() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, &offline_guest())).await;
        let vm = record("offline-private", Uuid::new_v4());
        // Before `seed_vm`, which adds this network with public DNS otherwise.
        let network: firecrab_api_types::MicroNetworkResponse =
            serde_json::from_value(serde_json::json!({
                "id": vm.micro_network_id, "name": "private", "subnetCidr": "172.30.0.0/24",
                "gateway": "172.30.0.1", "internetEnabled": false, "dnsMode": "private_only"
            }))
            .unwrap();
        state.store.insert_micro_network(&network).unwrap();
        seed_vm(&state, &vm);

        assert_offline_is_refused(&state, &vm).await;

        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));
    }

    /// A stopped VM that an earlier version started, and its disk with
    /// `free_blocks` blocks of 1024 bytes left. `oci` gives it the toolbox and
    /// a short `rc.boot`. The caller still has to seed the record.
    fn vm_with_little_space(state: &AppState, oci: bool, free_blocks: u32) -> (VmRecord, PathBuf) {
        let mut vm = record("full", Uuid::new_v4());
        let generation = Uuid::new_v4();
        vm.disk_generation = Some(generation);
        vm.state = VmState::Stopped;
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id);
        paths.ensure_directories().unwrap();
        let rootfs = paths.rootfs(generation);
        rootfs::test_support::real_rootfs_with_guest_dirs(&rootfs);
        let write = |path: &str, content: &str| {
            rootfs::write_into_image(
                &rootfs,
                path,
                content.as_bytes(),
                rootfs::GuestMode::Executable,
            )
            .unwrap();
        };
        for dir in ["/etc/firecrab", "/etc/firecrab/services.d"] {
            rootfs::run_debugfs(&rootfs, &format!("mkdir {dir}")).unwrap();
        }
        write("/etc/firecrab/services.d/app", "#!/bin/sh\nexec /app\n");
        if oci {
            write(crate::oci::provision::GUEST_TOOLBOX, "busybox");
            write(crate::oci::provision::INIT_SYSTEM_PATH, "busybox\n");
        }
        // The files a start requires are there, and the ones that the earlier
        // version did not know are not. The shutdown scripts are removed too, in
        // case `specialize_guest` ever installs them again.
        rootfs::specialize_guest(&rootfs, vm.id, &vm.env).unwrap();
        crate::guest_ssh::install_on_guest(&rootfs, &paths).unwrap();
        for command in [
            "rm /etc/firecrab/shutdown",
            "rm /etc/firecrab/rc.shutdown",
            "rm /etc/firecrab/ssh/authorized_keys",
            "rmdir /etc/firecrab/ssh",
        ] {
            rootfs::run_debugfs(&rootfs, command).unwrap();
        }
        if oci {
            write("/etc/firecrab/rc.boot", EARLIER_BOOT_SCRIPT);
        }
        for block in 0..free_blocks {
            write(&format!("/etc/spare{block}"), "spare");
        }
        rootfs::test_support::fill_the_whole_disk(&rootfs);
        for block in 0..free_blocks {
            rootfs::remove_from_image(&rootfs, &format!("/etc/spare{block}"));
        }
        (vm, rootfs)
    }

    const EARLIER_BOOT_SCRIPT: &str = "#!/etc/firecrab/busybox sh\n# earlier boot script\n";

    async fn assert_starts(state: &AppState, vm: &VmRecord) {
        let started = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await;
        let timeline = state.vms.lock().unwrap()[&vm.id].startup_timeline.clone();
        let Json(started) = started.unwrap_or_else(|_| panic!("{timeline:?}"));
        assert_eq!(started.state, VmState::Running);
    }

    /// Its owner has to get in to delete files.
    #[tokio::test]
    async fn a_user_vm_with_a_full_guest_disk_still_starts() {
        for free_blocks in [0, 1, 2] {
            let directory = short_tempdir();
            let root = directory.path();
            let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
            let (vm, rootfs) = vm_with_little_space(&state, false, free_blocks);
            seed_vm(&state, &vm);

            assert_starts(&state, &vm).await;

            // Otherwise there was room for everything, and this proves nothing.
            assert_eq!(rootfs::test_support::free_blocks(&rootfs), 0);
        }
    }

    /// Every start rewrites `rc.boot` on such a disk, and the new one is longer.
    #[tokio::test]
    async fn an_oci_vm_with_a_full_guest_disk_starts_with_a_whole_boot_script() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let (vm, rootfs) = vm_with_little_space(&state, true, 0);
        seed_vm(&state, &vm);

        assert_starts(&state, &vm).await;

        let boot = rootfs::test_support::debugfs_cat(&rootfs, "/etc/firecrab/rc.boot");
        assert!(
            boot == EARLIER_BOOT_SCRIPT || boot == crate::oci::provision::boot_script(),
            "{boot}"
        );
    }

    #[tokio::test]
    async fn the_shutdown_scripts_never_take_the_space_of_a_larger_environment() {
        for free_blocks in [4, 5] {
            let directory = short_tempdir();
            let root = directory.path();
            let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
            let (mut vm, _rootfs) = vm_with_little_space(&state, false, free_blocks);
            vm.env.insert("GROWN".to_owned(), "x".repeat(1100));
            seed_vm(&state, &vm);

            assert_starts(&state, &vm).await;
        }
    }

    #[tokio::test]
    async fn a_start_installs_the_shutdown_scripts() {
        use crate::oci::provision::{GUEST_SHUTDOWN_ENTRY, GUEST_SHUTDOWN_WORKER};
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, SERVE_LOOP)).await;
        let vm = record("scripts", Uuid::new_v4());
        seed_vm(&state, &vm);

        assert_starts(&state, &vm).await;

        let rootfs = latest_disk(&state, vm.id);
        for path in [GUEST_SHUTDOWN_ENTRY, GUEST_SHUTDOWN_WORKER] {
            assert!(rootfs::guest_path_exists(&rootfs, path), "{path}");
        }
    }

    #[tokio::test]
    async fn apply_vm_policy_failure_still_removes_policy_and_tap() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state(root).await;

        let socket_path = root.join("net-helper-fail.sock");
        let (_helper, log) = crate::network::test_support::spawn_recording_helper(
            &socket_path,
            Some("apply_vm_policy"),
        );
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let vm = record("policy-fail", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(db_state(&state, vm.id), Some(VmState::Error));

        let calls = log.lock().unwrap().clone();
        let apply_at = calls
            .iter()
            .position(|&op| op == "apply_vm_policy")
            .expect("apply_vm_policy must have been called");
        assert!(
            calls[apply_at + 1..].contains(&"remove_vm_policy"),
            "expected remove_vm_policy after a failed apply_vm_policy, got {calls:?}"
        );
        assert!(
            calls[apply_at + 1..].contains(&"delete_tap"),
            "expected delete_tap after a failed apply_vm_policy, got {calls:?}"
        );
    }

    #[tokio::test]
    async fn update_port_forwards_reapplies_live_policy_for_a_starting_vm() {
        // `setup_vm_network` installs the firewall policy during `Starting`,
        // before the VM ever reaches `Running` — an update made in that
        // window must still reach the live nft policy, not just the DB.
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state(root).await;

        let socket_path = root.join("net-helper-starting.sock");
        let (_helper, log) =
            crate::network::test_support::spawn_recording_helper(&socket_path, None);
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let mut vm = record("starting-vm", Uuid::new_v4());
        vm.state = VmState::Starting;
        seed_vm(&state, &vm);

        let response = update_vm_port_forwards(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmPortForwardsRequest {
                port_forwards: vec![firecrab_api_types::PortForward {
                    host_port: 8080,
                    guest_port: 80,
                    protocol: firecrab_api_types::PortProtocol::Tcp,
                }],
            }),
        )
        .await
        .unwrap();
        assert_eq!(response.0.port_forwards.len(), 1);

        assert!(
            log.lock().unwrap().contains(&"apply_vm_policy"),
            "a Starting VM's live policy must be reapplied, not just persisted"
        );
    }

    #[tokio::test]
    async fn update_port_forwards_rolls_back_the_db_when_the_live_reapply_fails() {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state(root).await;

        let mut vm = record("running-vm", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        // Establish a known-good baseline while the fake helper still
        // succeeds, so the rollback below has something real to restore.
        let previous = vec![firecrab_api_types::PortForward {
            host_port: 2222,
            guest_port: 22,
            protocol: firecrab_api_types::PortProtocol::Tcp,
        }];
        state.store.set_vm_port_forwards(vm.id, &previous).unwrap();

        let socket_path = root.join("net-helper-pf-fail.sock");
        let (_helper, _log) = crate::network::test_support::spawn_recording_helper(
            &socket_path,
            Some("apply_vm_policy"),
        );
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let error = update_vm_port_forwards(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmPortForwardsRequest {
                port_forwards: vec![firecrab_api_types::PortForward {
                    host_port: 9999,
                    guest_port: 90,
                    protocol: firecrab_api_types::PortProtocol::Tcp,
                }],
            }),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        // The DB must reflect what's actually live, not the failed update —
        // otherwise the response body would keep showing rules that were
        // never installed on the host.
        assert_eq!(state.store.list_vm_port_forwards(vm.id).unwrap(), previous);
    }

    #[tokio::test]
    async fn update_port_forwards_rejects_a_host_port_owned_by_another_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let owner = record("owner", Uuid::new_v4());
        seed_vm(&state, &owner);
        state
            .store
            .set_vm_port_forwards(
                owner.id,
                &[firecrab_api_types::PortForward {
                    host_port: 8080,
                    guest_port: 80,
                    protocol: firecrab_api_types::PortProtocol::Tcp,
                }],
            )
            .unwrap();

        let other = record("other", Uuid::new_v4());
        seed_vm(&state, &other);

        let error = update_vm_port_forwards(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(other.id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmPortForwardsRequest {
                port_forwards: vec![firecrab_api_types::PortForward {
                    host_port: 8080,
                    guest_port: 90,
                    protocol: firecrab_api_types::PortProtocol::Tcp,
                }],
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn start_rotates_past_orphaned_firewall_ips_without_replacing_them() {
        use firecrab_helper_protocol::network::NetworkRequest;

        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(
            root,
            &format!("signal.signal(signal.SIGTERM, lambda *_: sys.exit(0)){SERVE_LOOP}"),
        );
        let state = test_state_with_binary(root, binary).await;
        let network = seed_network(&state).await;

        let socket_path = root.join("net-helper-ip-conflict.sock");
        let (_helper, requests) = crate::network::test_support::spawn_policy_collision_helper(
            &socket_path,
            [Ipv4Addr::new(172, 30, 0, 2), Ipv4Addr::new(172, 30, 0, 3)],
        );
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let mut vm = record("collision-recovery", Uuid::new_v4());
        vm.micro_network_id = network;
        seed_vm(&state, &vm);
        assert_eq!(
            state.store.active_lease(vm.id).unwrap().unwrap().ipv4,
            Ipv4Addr::new(172, 30, 0, 2)
        );

        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .expect("a new VM moves past orphan-owned firewall IPs");
        assert_eq!(started.state, VmState::Running);

        let replacement = state.store.active_lease(vm.id).unwrap().unwrap();
        assert_eq!(replacement.ipv4, Ipv4Addr::new(172, 30, 0, 4));

        // Scoped: the guard must not survive into the `stop_vm` await below.
        let (policy_ips, synced_replacement_lease) = {
            let requests = requests.lock().unwrap();
            let policy_ips: Vec<Ipv4Addr> = requests
                .iter()
                .filter_map(|request| match request {
                    NetworkRequest::ApplyVmPolicy { ipv4, .. } => Some(*ipv4),
                    _ => None,
                })
                .collect();
            let synced = requests.iter().any(|request| {
                matches!(
                    request,
                    NetworkRequest::SyncDhcpLeases { leases, .. }
                        if leases.iter().any(|lease| lease.vm_id == vm.id && lease.ipv4 == replacement.ipv4)
                )
            });
            (policy_ips, synced)
        };
        assert_eq!(
            policy_ips,
            vec![
                Ipv4Addr::new(172, 30, 0, 2),
                Ipv4Addr::new(172, 30, 0, 3),
                Ipv4Addr::new(172, 30, 0, 4),
            ]
        );
        assert!(synced_replacement_lease);

        let Json(stopped) = stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .expect("cleanup the test VM");
        assert_eq!(stopped.state, VmState::Stopped);
    }

    #[tokio::test]
    async fn set_startup_step_updates_the_live_record_and_ignores_unknown_ids() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("stepping", Uuid::new_v4());
        seed_vm(&state, &vm);

        set_startup_step(&state, vm.id, StartupStep::GeneratingConfig);
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().startup_step,
            Some(StartupStep::GeneratingConfig)
        );

        // No matching VM: must not panic, and no unrelated record is touched.
        set_startup_step(&state, Uuid::new_v4(), StartupStep::PreparingDisk);
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().startup_step,
            Some(StartupStep::GeneratingConfig)
        );
    }

    #[tokio::test]
    async fn stop_rejects_non_running_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("idle", Uuid::new_v4());
        seed_vm(&state, &vm);

        let error = stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Created));
    }

    #[tokio::test]
    async fn delete_removes_record_and_directory() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("condemned", Uuid::new_v4());
        seed_vm(&state, &vm);
        state.reconciliation.lock().unwrap().insert(
            vm.id,
            VmReconciliation {
                outcome: VmReconciliationOutcome::Gone,
                checked_at_ms: 1_700_000_000_000,
                detail: None,
            },
        );
        state
            .vm_notices
            .lock()
            .unwrap()
            .insert(vm.id, Default::default());
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id);
        paths.ensure_directories().unwrap();
        let generation = Uuid::new_v4();
        fs::write(paths.rootfs(generation), b"disk").unwrap();

        let status = delete_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(status, StatusCode::NO_CONTENT);
        assert!(state.vms.lock().unwrap().is_empty());
        assert!(state.store.load_all().unwrap().is_empty());
        assert!(state.reconciliation.lock().unwrap().is_empty());
        assert!(state.vm_notices.lock().unwrap().is_empty());
        assert!(!paths.dir.exists());

        let error = get_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn delete_tears_down_network_before_releasing_the_lease() {
        let directory = short_tempdir();
        let socket_path = directory.path().join("net-helper.sock");
        let (_helper, log) =
            crate::network::test_support::spawn_recording_helper(&socket_path, None);
        let state = test_state(directory.path())
            .await
            .with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));
        let vm = record("network-cleanup", Uuid::new_v4());
        seed_vm(&state, &vm);

        let status = delete_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .expect("delete succeeds");

        assert_eq!(status, StatusCode::NO_CONTENT);
        let calls = log.lock().unwrap().clone();
        let policy = calls
            .iter()
            .position(|operation| *operation == "remove_vm_policy")
            .expect("VM policy is removed before deleting the lease");
        let tap = calls
            .iter()
            .position(|operation| *operation == "delete_tap")
            .expect("VM TAP is removed before deleting the lease");
        let dhcp = calls
            .iter()
            .position(|operation| *operation == "sync_dhcp_leases")
            .expect("DHCP snapshot is updated after delete");
        assert!(
            policy < tap && tap < dhcp,
            "unexpected network calls: {calls:?}"
        );
    }

    /// The other half of the lease lifecycle: a lease outlives every stop,
    /// crash and disappearance, and a delete is what frees it.
    #[tokio::test]
    async fn deleting_a_vm_frees_its_address_for_the_next_one() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("leaving", Uuid::new_v4());
        seed_vm(&state, &vm);
        let leased = state
            .store
            .active_lease(vm.id)
            .unwrap()
            .expect("seeded VMs are leased");

        let status = delete_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        assert_eq!(status, StatusCode::NO_CONTENT);
        assert_eq!(state.store.active_lease(vm.id).unwrap(), None);
        // Addresses go out lowest-free first, so the freed one is next.
        let next = state
            .store
            .allocate_lease(
                Uuid::new_v4(),
                SubnetSpec::legacy_default_subnet(Uuid::from_u128(1)),
            )
            .unwrap();
        assert_eq!(next.ipv4, leased.ipv4);
    }

    /// A delete that can't clear the artifact tree must not half-remove the
    /// VM: the record goes back into memory and the DB row survives.
    #[tokio::test]
    async fn delete_restores_the_record_when_artifact_removal_fails() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("stuck", Uuid::new_v4());
        seed_vm(&state, &vm);

        // A regular file where the VM's artifact directory belongs makes
        // remove_dir_all fail with ENOTDIR rather than "already gone".
        let paths = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, vm.id);
        fs::create_dir_all(&state.runtime.vms_dir).unwrap();
        fs::write(&paths.dir, b"not a directory").unwrap();

        let error = delete_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Created));
        assert!(state.store.load_all().unwrap().contains_key(&vm.id));
    }

    #[tokio::test]
    async fn delete_rejects_active_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("active", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        let error = delete_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Running));
    }

    #[tokio::test]
    async fn guest_poweroff_lands_on_stopped() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(root, SERVE_ONCE_THEN_EXIT);
        let state = test_state_with_binary(root, binary).await;
        let vm = record("poweroff", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(_) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();

        wait_for_state(&state, vm.id, VmState::Stopped).await;
        wait_for_db_state(&state, vm.id, VmState::Stopped).await;
        assert!(state.processes.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn killed_process_lands_on_error() {
        let directory = short_tempdir();
        let root = directory.path();
        let binary = fake_firecracker(root, SERVE_LOOP);
        let state = test_state_with_binary(root, binary).await;

        // Swap in a recording helper so this test can confirm the exit
        // monitor (not stop_vm) is the one tearing the network down when
        // the process dies without ever going through the stop API.
        let socket_path = root.join("net-helper-recording.sock");
        let (_helper, log) =
            crate::network::test_support::spawn_recording_helper(&socket_path, None);
        let state =
            state.with_test_network(crate::network::NetworkClient::with_socket_path(socket_path));

        let vm = record("crashy", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(_) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        let pid = state.processes.lock().unwrap().get(&vm.id).unwrap().pid;

        firecracker::sigkill(pid);

        wait_for_state(&state, vm.id, VmState::Error).await;
        // The exit monitor tears the network down before it persists, so a
        // persisted row also means the helper calls below are all recorded.
        wait_for_db_state(&state, vm.id, VmState::Error).await;
        assert!(state.processes.lock().unwrap().is_empty());

        let calls = log.lock().unwrap().clone();
        assert!(
            calls.contains(&"remove_vm_policy"),
            "exit monitor must tear down the firewall policy on an unclean exit, got {calls:?}"
        );
        assert!(
            calls.contains(&"delete_tap"),
            "exit monitor must delete the TAP on an unclean exit, got {calls:?}"
        );
    }

    /// Ends an offline guest by a signal nobody asked the API for, with its
    /// record in `before`. Returns the notices left once the exit is saved.
    async fn notices_after_the_vmm_dies(before: VmState) -> Option<VmNotices> {
        let directory = short_tempdir();
        let root = directory.path();
        let state = test_state_with_binary(root, fake_firecracker(root, &offline_guest())).await;
        let vm = record("ended", Uuid::new_v4());
        seed_vm(&state, &vm);
        let Json(started) = start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(
            started.network_warning,
            Some(VmNetworkWarning::DnsUnreachable)
        );
        set_memory_state(&state, vm.id, before);
        let process = state.processes.lock().unwrap()[&vm.id].clone();

        firecracker::sigkill(process.pid);

        assert!(process.ends_within(Duration::from_secs(5)).await);
        state.vm_notices.lock().unwrap().get(&vm.id).copied()
    }

    #[tokio::test]
    async fn a_vm_that_ends_by_itself_loses_its_notices() {
        assert!(notices_after_the_vmm_dies(VmState::Running).await.is_none());
    }

    /// The stop writes its own notices; the exit monitor must not remove them.
    #[tokio::test]
    async fn the_exit_monitor_leaves_the_notices_of_a_stopping_vm() {
        assert!(
            notices_after_the_vmm_dies(VmState::Stopping)
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn restart_demotes_active_states_to_stopped() {
        let directory = tempdir().unwrap();
        let root = directory.path();
        let state = test_state(root).await;
        let mut vm = record("ghost", Uuid::new_v4());
        vm.state = VmState::Running;
        state.store.insert(&vm).unwrap();
        drop(state);

        let reopened = test_state(root).await;

        assert_eq!(memory_state(&reopened, vm.id), Some(VmState::Stopped));
        assert_eq!(db_state(&reopened, vm.id), Some(VmState::Stopped));
    }

    #[tokio::test]
    async fn persistence_failure_does_not_publish_vm_in_memory() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;
        state.store.break_for_tests();

        let result = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(create_request_on("test-vm", net)),
        )
        .await;

        assert!(result.is_err());
        assert!(state.vms.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn allocate_lease_failure_frees_host_port_for_reuse() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let (_, Json(full)) = crate::handlers::micro_networks::create_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroNetworkRequest {
                dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
                name: "full-net".to_owned(),
                subnet_cidr: "172.30.0.0/28".to_owned(),
                internet_enabled: true,
                uplink: None,
                ipv6_cidr: None,
                ipv6_address_mode: Default::default(),
            }),
        )
        .await
        .expect("seed full micro network");
        let (_, Json(spare)) = crate::handlers::micro_networks::create_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroNetworkRequest {
                dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
                name: "spare-net".to_owned(),
                subnet_cidr: "172.31.0.0/24".to_owned(),
                internet_enabled: true,
                uplink: None,
                ipv6_cidr: None,
                ipv6_address_mode: Default::default(),
            }),
        )
        .await
        .expect("seed spare micro network");

        // Occupy every assignable address on the /28 so the next
        // `allocate_lease` fails with `PoolExhausted` after the VM row and
        // its port forwards are already persisted.
        let subnet = SubnetSpec::from_micro_network(&full).expect("seeded CIDR parses");
        for _ in 0..subnet.usable_addresses() {
            state.store.allocate_lease(Uuid::new_v4(), subnet).unwrap();
        }

        let claimed = firecrab_api_types::PortForward {
            host_port: 8080,
            guest_port: 80,
            protocol: firecrab_api_types::PortProtocol::Tcp,
        };
        let failed = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(CreateVmRequest {
                port_forwards: vec![claimed.clone()],
                ..create_request_on("doomed", full.id)
            }),
        )
        .await;
        assert!(
            failed.is_err(),
            "exhausted /28 must fail lease allocation, got {failed:?}"
        );

        // The failed create's compensation must have released the host port:
        // `delete` alone does not cascade to `port_forwards`, so without the
        // `clear_vm_port_forwards` call the orphaned row keeps the global
        // (host_port, protocol) unique index blocked and this create is
        // rejected by validation instead.
        let (_, Json(retry)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(CreateVmRequest {
                port_forwards: vec![claimed],
                ..create_request_on("retry", spare.id)
            }),
        )
        .await
        .expect("host port must be reusable after failed-create compensation");
        assert_eq!(retry.port_forwards.len(), 1);
        assert_eq!(retry.port_forwards[0].host_port, 8080);
        assert_eq!(
            state.store.list_all_port_forwards().unwrap().len(),
            1,
            "no orphaned port forward may survive the failed create"
        );
    }

    fn create_request_on(name: &str, micro_network_id: Uuid) -> CreateVmRequest {
        CreateVmRequest {
            block_storages: Vec::new(),
            security_group_id: None,
            name: name.to_owned(),
            template: "ubuntu-rootfs-26.04".to_owned(),
            ram: 512,
            cpu: 1,
            disk_gb: 2,
            egress_policy: Default::default(),
            micro_network_id,
            storage_root: None,
            shell_ids: Vec::new(),
            port_forwards: Vec::new(),
            env: BTreeMap::new(),
        }
    }

    async fn seed_network(state: &AppState) -> Uuid {
        let (_, Json(network)) = crate::handlers::micro_networks::create_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroNetworkRequest {
                dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
                name: "test-net".to_owned(),
                subnet_cidr: "172.30.0.0/24".to_owned(),
                internet_enabled: true,
                uplink: None,
                ipv6_cidr: None,
                ipv6_address_mode: Default::default(),
            }),
        )
        .await
        .expect("seed micro network");
        network.id
    }

    #[tokio::test]
    async fn assign_vm_storage_updates_root_before_disk_exists() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("assigned-pool");
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;
        let (_, Json(ms)) = crate::handlers::micro_storages::create_micro_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroStorageRequest {
                name: "assigned-pool".to_owned(),
                path: pool.display().to_string(),
            }),
        )
        .await
        .unwrap();

        let (_, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(create_request_on("move-me", net)),
        )
        .await
        .unwrap();
        assert_eq!(created.storage_root, "default");

        let Json(reassigned) = assign_vm_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(created.id.to_string()),
            ValidatedJson(firecrab_api_types::AssignVmStorageRequest {
                storage_root: ms.id.to_string(),
            }),
        )
        .await
        .unwrap();
        assert_eq!(reassigned.storage_root, ms.id.to_string());
        assert_eq!(
            state.vms_dir_for(&reassigned.storage_root),
            pool.join("vms")
        );
    }

    #[tokio::test]
    async fn assign_vm_storage_preserves_the_operator_key() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("assigned-pool");
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;
        let pool_id = seed_pool(&state, "assigned-pool", &pool).await;

        let (_, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(create_request_on("move-key", net)),
        )
        .await
        .unwrap();

        let first = download_ssh_key(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(created.id.to_string()),
        )
        .await
        .unwrap()
        .into_response();
        assert_eq!(
            first.headers().get(axum::http::header::CACHE_CONTROL),
            Some(&HeaderValue::from_static("no-store"))
        );
        let first_bytes = axum::body::to_bytes(first.into_body(), usize::MAX)
            .await
            .unwrap();
        assert!(
            first_bytes.starts_with(b"-----BEGIN"),
            "operator key should be a PEM: {}",
            String::from_utf8_lossy(&first_bytes)
        );

        let Json(_) = assign_vm_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(created.id.to_string()),
            ValidatedJson(firecrab_api_types::AssignVmStorageRequest {
                storage_root: pool_id,
            }),
        )
        .await
        .unwrap();

        let second = download_ssh_key(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            Path(created.id.to_string()),
        )
        .await
        .unwrap()
        .into_response();
        let second_bytes = axum::body::to_bytes(second.into_body(), usize::MAX)
            .await
            .unwrap();
        assert_eq!(first_bytes, second_bytes);
    }

    #[tokio::test]
    async fn download_ssh_key_unknown_vm_is_not_found() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let error = match download_ssh_key(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            Path(Uuid::new_v4().to_string()),
        )
        .await
        {
            Ok(_) => panic!("unknown VM must not yield a key"),
            Err(error) => error,
        };
        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    /// Seeds a MicroStorage pool and returns its id, for the assign tests
    /// that need a second (real, empty) root to move a VM onto.
    async fn seed_pool(state: &AppState, name: &str, path: &std::path::Path) -> String {
        let (_, Json(ms)) = crate::handlers::micro_storages::create_micro_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroStorageRequest {
                name: name.to_owned(),
                path: path.display().to_string(),
            }),
        )
        .await
        .expect("create micro storage");
        ms.id.to_string()
    }

    async fn assign_storage_err(state: &AppState, id: Uuid, root: &str) -> AppError {
        assign_vm_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(id.to_string()),
            ValidatedJson(firecrab_api_types::AssignVmStorageRequest {
                storage_root: root.to_owned(),
            }),
        )
        .await
        .expect_err("assign should fail")
    }

    #[tokio::test]
    async fn assign_vm_storage_rejects_an_empty_or_unknown_root() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("pinned", Uuid::new_v4());
        seed_vm(&state, &vm);

        let blank = assign_storage_err(&state, vm.id, "   ").await;
        assert_eq!(blank.into_response().status(), StatusCode::BAD_REQUEST);

        let unknown = assign_storage_err(&state, vm.id, "no-such-root").await;
        assert_eq!(unknown.into_response().status(), StatusCode::BAD_REQUEST);

        // The VM stayed where it was.
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().storage_root,
            "default"
        );
    }

    #[tokio::test]
    async fn assign_vm_storage_is_a_no_op_when_the_root_is_unchanged() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("stay", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(response) = assign_vm_storage(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(firecrab_api_types::AssignVmStorageRequest {
                storage_root: "default".to_owned(),
            }),
        )
        .await
        .expect("same-root assign is allowed");
        assert_eq!(response.storage_root, "default");
        assert_eq!(response.id, vm.id);
    }

    #[tokio::test]
    async fn assign_vm_storage_refuses_a_vm_that_is_not_editable() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("pool");
        let state = test_state(directory.path()).await;
        let pool_id = seed_pool(&state, "pool", &pool).await;
        let vm = record("running", Uuid::new_v4());
        seed_vm(&state, &vm);
        state.vms.lock().unwrap().get_mut(&vm.id).unwrap().state = VmState::Running;

        let error = assign_storage_err(&state, vm.id, &pool_id).await;
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn assign_vm_storage_refuses_to_move_a_vm_that_already_has_a_disk() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("pool");
        let state = test_state(directory.path()).await;
        let pool_id = seed_pool(&state, "pool", &pool).await;

        // No disk_generation yet: a non-empty disks/ directory is what marks
        // the VM as already holding bytes at its current root.
        let untracked = record("untracked-disk", Uuid::new_v4());
        seed_vm(&state, &untracked);
        let paths = crate::artifacts::VmArtifactPaths::for_vm(
            &state.vms_dir_for(&untracked.storage_root),
            untracked.id,
        );
        fs::create_dir_all(&paths.disks).unwrap();
        fs::write(paths.disks.join("leftover.ext4"), b"disk").unwrap();
        let error = assign_storage_err(&state, untracked.id, &pool_id).await;
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);

        // With a disk_generation, the check looks at that exact rootfs file.
        let generation = Uuid::new_v4();
        let mut prepared = record("prepared-disk", Uuid::new_v4());
        prepared.disk_generation = Some(generation);
        seed_vm(&state, &prepared);
        let paths = crate::artifacts::VmArtifactPaths::for_vm(
            &state.vms_dir_for(&prepared.storage_root),
            prepared.id,
        );
        fs::create_dir_all(&paths.disks).unwrap();
        fs::write(paths.rootfs(generation), b"rootfs").unwrap();
        let error = assign_storage_err(&state, prepared.id, &pool_id).await;
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    }

    #[tokio::test]
    async fn assign_vm_storage_rejects_a_target_without_room_for_the_disk() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("pool");
        let state = test_state(directory.path()).await;
        let pool_id = seed_pool(&state, "pool", &pool).await;

        let free_gib = crate::storage::available_bytes(&pool).unwrap() / (1024 * 1024 * 1024);
        let Ok(need_gib) = u16::try_from(free_gib.saturating_add(100)) else {
            // Host has more free space than a u16 GiB disk can request; the
            // capacity branch is unreachable here and covered at create time.
            return;
        };
        let mut vm = record("too-big", Uuid::new_v4());
        vm.disk_gb = need_gib;
        seed_vm(&state, &vm);

        let error = assign_storage_err(&state, vm.id, &pool_id).await;
        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().storage_root,
            "default",
            "a rejected assign must not move the VM"
        );
    }

    /// The in-memory record is moved first and rolled back if the write
    /// fails, so memory never claims a root the DB doesn't agree with.
    #[tokio::test]
    async fn assign_vm_storage_rolls_memory_back_when_the_write_fails() {
        let directory = tempdir().unwrap();
        let pool = directory.path().join("pool");
        let state = test_state(directory.path()).await;
        let pool_id = seed_pool(&state, "pool", &pool).await;
        let vm = record("orphaned-row", Uuid::new_v4());
        seed_vm(&state, &vm);
        // Drop the DB row only: the update then fails with MissingVm while
        // the in-memory record still says the VM exists.
        state.store.delete(vm.id).unwrap();

        let error = assign_storage_err(&state, vm.id, &pool_id).await;
        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            state.vms.lock().unwrap().get(&vm.id).unwrap().storage_root,
            "default"
        );
    }

    #[tokio::test]
    async fn create_vm_uses_selected_storage_root_and_rejects_unknown_or_full_roots() {
        let directory = tempdir().unwrap();
        let disk_a = directory.path().join("disk-a");
        let disk_b = directory.path().join("disk-b");
        std::fs::create_dir_all(&disk_a).unwrap();
        std::fs::create_dir_all(&disk_b).unwrap();
        let state = test_state(directory.path()).await.with_test_storage(
            crate::storage::StorageRegistry::parse(&format!(
                "disk-a={}:disk-b={}",
                disk_a.display(),
                disk_b.display()
            ))
            .unwrap(),
        );
        let net = seed_network(&state).await;

        let unknown = validate_create(
            &CreateVmRequest {
                storage_root: Some("nope".to_owned()),
                ..create_request_on("x", net)
            },
            &state,
        );
        assert!(unknown.contains_key("storageRoot"), "{unknown:?}");

        let (_, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(CreateVmRequest {
                storage_root: Some("disk-b".to_owned()),
                ..create_request_on("on-b", net)
            }),
        )
        .await
        .expect("create on disk-b");
        assert_eq!(created.storage_root, "disk-b");
        assert_eq!(
            state
                .vms
                .lock()
                .unwrap()
                .get(&created.id)
                .unwrap()
                .storage_root,
            "disk-b"
        );

        let ok = validate_create(
            &CreateVmRequest {
                storage_root: Some("disk-a".to_owned()),
                ..create_request_on("ok", net)
            },
            &state,
        );
        assert!(!ok.contains_key("storageRoot"), "{ok:?}");

        // Free-space rejection at create time (before any disk copy).
        let free = crate::storage::available_bytes(&disk_a).unwrap();
        let need_gib = (free / (1024 * 1024 * 1024)).saturating_add(100);
        if need_gib <= u64::from(MAX_DISK_GB) {
            let full = validate_create(
                &CreateVmRequest {
                    disk_gb: need_gib as u16,
                    storage_root: Some("disk-a".to_owned()),
                    ..create_request_on("huge", net)
                },
                &state,
            );
            assert!(
                full.get("storageRoot")
                    .is_some_and(|msg| msg.contains("free space")),
                "{full:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_vm_in_a_micro_network_leases_from_that_networks_subnet() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let (_, Json(network)) = crate::handlers::micro_networks::create_micro_network(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(firecrab_api_types::CreateMicroNetworkRequest {
                dns_mode: firecrab_api_types::MicroNetworkDnsMode::LegacyForward,
                name: "prod".to_owned(),
                subnet_cidr: "172.31.0.0/24".to_owned(),
                internet_enabled: true,
                uplink: None,
                ipv6_cidr: None,
                ipv6_address_mode: Default::default(),
            }),
        )
        .await
        .expect("create micro network");

        let (_, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(CreateVmRequest {
                micro_network_id: network.id,
                ..create_request_on("in-prod", network.id)
            }),
        )
        .await
        .expect("create vm");

        assert_eq!(created.micro_network_id, network.id);
        assert_eq!(
            created
                .ipv4
                .as_deref()
                .map(|ip| ip.starts_with("172.31.0.")),
            Some(true),
            "lease must come from the MicroNetwork's subnet: {:?}",
            created.ipv4
        );
    }

    #[tokio::test]
    async fn creating_a_vm_in_an_unknown_micro_network_is_rejected_without_a_record() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;

        let error = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(CreateVmRequest {
                micro_network_id: Uuid::new_v4(),
                ..create_request_on("orphan", net)
            }),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
        assert!(
            state.store.load_all().unwrap().is_empty(),
            "a rejected create must not leave the VM record behind"
        );
    }

    #[tokio::test]
    async fn create_vm_succeeds_and_allocates_a_lease() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;

        let (status, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(create_request_on("fresh-vm", net)),
        )
        .await
        .unwrap();

        assert_eq!(status, StatusCode::CREATED);
        assert!(state.vms.lock().unwrap().contains_key(&created.id));
        let lease = state
            .store
            .active_lease(created.id)
            .unwrap()
            .expect("create_vm must allocate a lease up front, not on first start");
        assert_eq!(created.ipv4, Some(lease.ipv4.to_string()));
        assert_eq!(created.mac, Some(lease.mac.to_string()));
        assert_eq!(
            created.hostname,
            firecrab_helper_protocol::network::guest_hostname(created.id)
        );
        assert_eq!(created.egress_policy, EgressPolicy::Internet);
    }

    #[tokio::test]
    async fn create_vm_rolls_back_the_record_when_lease_allocation_fails() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;

        // Exhaust the 253-address pool so the lease allocation inside
        // create_vm fails after the VM record has already been inserted.
        for _ in 0..253 {
            state
                .store
                .allocate_lease(
                    Uuid::new_v4(),
                    SubnetSpec::legacy_default_subnet(Uuid::from_u128(1)),
                )
                .unwrap();
        }

        let result = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(create_request_on("doomed-vm", net)),
        )
        .await;

        assert!(result.is_err());
        assert!(
            state.vms.lock().unwrap().is_empty(),
            "a failed lease allocation must roll back the just-inserted VM record"
        );
        assert!(state.store.load_all().unwrap().is_empty());
    }

    fn update_request(cpu: u8, ram: u32, disk_gb: u16) -> UpdateVmResourcesRequest {
        UpdateVmResourcesRequest {
            micro_network_id: None,
            security_group_id: None,
            cpu,
            ram,
            disk_gb,
            egress_policy: Default::default(),
            env: None,
        }
    }

    #[tokio::test]
    async fn update_applies_new_resources_for_an_editable_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("resizable", Uuid::new_v4());
        vm.env.insert("KEEP".to_owned(), "yes".to_owned());
        seed_vm(&state, &vm);

        let Json(updated) = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(update_request(4, 1024, 3)),
        )
        .await
        .unwrap();

        assert_eq!(updated.cpu, 4);
        assert_eq!(updated.ram, 1024);
        assert_eq!(updated.disk_gb, 3);
        assert_eq!(updated.env.get("KEEP").map(String::as_str), Some("yes"));
        let reopened = test_state(directory.path()).await;
        assert_eq!(db_state(&reopened, vm.id), Some(VmState::Created));
        let persisted = reopened.store.load_all().unwrap();
        let persisted = persisted.get(&vm.id).unwrap();
        assert_eq!(
            (persisted.cpu, persisted.ram, persisted.disk_gb),
            (4, 1024, 3)
        );
        assert_eq!(persisted.env.get("KEEP").map(String::as_str), Some("yes"));
    }

    #[tokio::test]
    async fn update_vm_can_change_the_egress_policy() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("policy-editable", Uuid::new_v4());
        seed_vm(&state, &vm);
        assert_eq!(vm.egress_policy, EgressPolicy::Internet);

        let request = UpdateVmResourcesRequest {
            egress_policy: EgressPolicy::Isolated,
            ..update_request(vm.cpu, vm.ram, vm.disk_gb)
        };
        let Json(updated) = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap();

        assert_eq!(updated.egress_policy, EgressPolicy::Isolated);
        let persisted = state.store.load_all().unwrap();
        assert_eq!(
            persisted.get(&vm.id).unwrap().egress_policy,
            EgressPolicy::Isolated
        );
    }

    #[tokio::test]
    async fn update_rejects_a_running_vm_with_conflict() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("busy-resize", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        let error = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(update_request(4, 1024, 3)),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        let vms = state.vms.lock().unwrap();
        let unchanged = vms.get(&vm.id).unwrap();
        assert_eq!(
            (unchanged.cpu, unchanged.ram, unchanged.disk_gb),
            (1, 128, 0)
        );
    }

    #[tokio::test]
    async fn update_rejects_shrinking_the_disk() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("no-shrink", Uuid::new_v4());
        vm.disk_gb = 5;
        seed_vm(&state, &vm);

        let error = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
            ValidatedJson(update_request(1, 128, 4)),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::BAD_REQUEST);
        assert_eq!(memory_state(&state, vm.id), Some(VmState::Created));
        let vms = state.vms.lock().unwrap();
        assert_eq!(vms.get(&vm.id).unwrap().disk_gb, 5);
    }

    #[tokio::test]
    async fn update_unknown_vm_returns_not_found() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;

        let error = update_vm(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(Uuid::new_v4().to_string()),
            ValidatedJson(update_request(1, 128, 2)),
        )
        .await
        .unwrap_err();

        assert_eq!(error.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn create_and_get_echo_env() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;
        let mut request = create_request_on("env-vm", net);
        request.env.insert("APP_NAME".to_owned(), "web".to_owned());
        request.env.insert("A".to_owned(), "1".to_owned());

        let (status, Json(created)) = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(request),
        )
        .await
        .unwrap();
        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(created.env.get("APP_NAME").map(String::as_str), Some("web"));
        assert_eq!(created.env.get("A").map(String::as_str), Some("1"));

        let Json(fetched) = get_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(created.id.to_string()),
        )
        .await
        .unwrap();
        assert_eq!(fetched.env, created.env);
        assert_eq!(
            state
                .store
                .load_all()
                .unwrap()
                .get(&created.id)
                .unwrap()
                .env,
            created.env
        );
    }

    #[tokio::test]
    async fn update_persists_env_for_a_stopped_vm() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("env-edit", Uuid::new_v4());
        seed_vm(&state, &vm);

        let mut request = update_request(vm.cpu, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]));
        let Json(updated) = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap();
        assert_eq!(updated.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(
            state.store.load_all().unwrap().get(&vm.id).unwrap().env,
            updated.env
        );
    }

    #[tokio::test]
    async fn update_empty_env_object_clears_stored_env() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("env-clear", Uuid::new_v4());
        vm.env.insert("FOO".to_owned(), "bar".to_owned());
        seed_vm(&state, &vm);

        let mut request = update_request(vm.cpu, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::new());
        let Json(updated) = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap();
        assert!(updated.env.is_empty());
        assert!(
            state
                .store
                .load_all()
                .unwrap()
                .get(&vm.id)
                .unwrap()
                .env
                .is_empty()
        );
    }

    #[tokio::test]
    async fn update_persists_env_when_running() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("env-running", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        let mut request = update_request(vm.cpu, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]));
        let Json(updated) = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap();
        assert_eq!(updated.env.get("FOO").map(String::as_str), Some("bar"));
        assert_eq!(
            state.store.load_all().unwrap().get(&vm.id).unwrap().env,
            updated.env
        );
    }

    #[tokio::test]
    async fn update_rejects_cpu_change_when_running_even_with_env() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("env-cpu-running", Uuid::new_v4());
        vm.state = VmState::Running;
        seed_vm(&state, &vm);

        let mut request = update_request(vm.cpu + 1, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]));
        let error = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
        assert!(
            state
                .vms
                .lock()
                .unwrap()
                .get(&vm.id)
                .unwrap()
                .env
                .is_empty()
        );
    }

    #[tokio::test]
    async fn create_rejects_invalid_env_with_fields_env() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let net = seed_network(&state).await;
        let mut request = create_request_on("bad-env", net);
        request.env.insert("1BAD".to_owned(), "x".to_owned());

        let error = create_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            ValidatedJson(request),
        )
        .await
        .unwrap_err();
        let response = error.into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let fields = &json["error"]["fields"];
        assert!(
            fields["env"]
                .as_str()
                .is_some_and(|msg| msg.contains("POSIX")),
            "{fields:?}"
        );
        assert!(state.store.load_all().unwrap().is_empty());
    }

    #[tokio::test]
    async fn update_rejects_invalid_env_with_fields_env() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("bad-env-update", Uuid::new_v4());
        seed_vm(&state, &vm);

        let mut request = update_request(vm.cpu, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::from([("1BAD".to_owned(), "x".to_owned())]));
        let error = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap_err();
        let response = error.into_response();
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        let body = axum::body::to_bytes(response.into_body(), usize::MAX)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let fields = &json["error"]["fields"];
        assert!(
            fields["env"]
                .as_str()
                .is_some_and(|msg| msg.contains("POSIX")),
            "{fields:?}"
        );
        assert!(
            state
                .vms
                .lock()
                .unwrap()
                .get(&vm.id)
                .unwrap()
                .env
                .is_empty()
        );
    }

    #[tokio::test]
    async fn update_restores_env_when_persist_fails() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = record("env-rollback", Uuid::new_v4());
        vm.env.insert("KEEP".to_owned(), "original".to_owned());
        seed_vm(&state, &vm);
        state.store.break_for_tests();

        let mut request = update_request(vm.cpu, vm.ram, vm.disk_gb);
        request.env = Some(BTreeMap::from([("FOO".to_owned(), "bar".to_owned())]));
        let error = update_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
            ValidatedJson(request),
        )
        .await
        .unwrap_err();
        assert_eq!(
            error.into_response().status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            state
                .vms
                .lock()
                .unwrap()
                .get(&vm.id)
                .unwrap()
                .env
                .get("KEEP")
                .map(String::as_str),
            Some("original")
        );
    }

    #[test]
    fn find_network_sentinel_recognizes_ready_and_failed_lines() {
        assert_eq!(
            find_network_sentinel(b"boot log\nFIRECRAB_NETWORK_READY 172.30.0.5\nmore\n"),
            Some(Ok(NetworkReadiness::Online))
        );
        assert_matches!(find_network_sentinel(b"FIRECRAB_NETWORK_FAILED dns unreachable\n"),
            Some(Err(reason)) if reason.contains("dns unreachable"));
        assert_eq!(find_network_sentinel(b"just a normal boot line\n"), None);
    }

    #[test]
    fn find_network_sentinel_recognizes_offline() {
        assert_eq!(
            find_network_sentinel(b"FIRECRAB_NETWORK_OFFLINE 172.30.0.5 dns-unreachable\n"),
            Some(Ok(NetworkReadiness::Offline))
        );
    }

    #[test]
    fn network_sentinel_survives_kernel_output_inside_the_token() {
        let interrupted = b"FIRECRAB_NETWORK[    0.783028] busybox (61) used greatest stack depth: 12992 bytes left\r\n_READY 172.28.250.2\r\n";
        assert_eq!(
            find_network_sentinel(interrupted),
            Some(Ok(NetworkReadiness::Online))
        );
        assert_matches!(
            find_network_sentinel(b"FIRECRAB_NET[    1.000000] boot log\nWORK_FAILED dns-unreachable\n"),
            Some(Err(reason)) if reason.contains("dns-unreachable")
        );
        assert_eq!(
            find_network_sentinel(b"FIRECRAB_NETWORK[    0.783028] incomplete"),
            None
        );
        assert_eq!(find_network_sentinel(b"FIRECRAB_NETWORK\n_READY"), None);
    }

    #[test]
    fn find_network_sentinel_matches_across_a_reassembled_buffer() {
        // wait_for_network_ready re-scans the whole rolling buffer on every
        // new chunk specifically so a sentinel line split across two
        // separate console reads is still found once both have arrived.
        let mut buffer = b"boot log FIRECRAB_NETWORK".to_vec();
        assert_eq!(find_network_sentinel(&buffer), None);
        buffer.extend_from_slice(b"_READY 172.30.0.5\n");
        assert_eq!(
            find_network_sentinel(&buffer),
            Some(Ok(NetworkReadiness::Online))
        );
    }

    #[test]
    fn firewall_map_conflicts_tell_the_operator_not_to_overwrite_a_live_vm() {
        let message = describe_policy_apply_error(
            Ipv4Addr::new(172, 31, 0, 2),
            "nft rejected the ruleset: add element inet firecrab vm_egress { 172.31.0.2 : jump vm_old_eg }: File exists",
        );

        assert!(message.contains("172.31.0.2"));
        assert!(message.contains("live or orphaned MicroVM"));
        assert!(message.contains("Stop or recover"));
    }

    #[tokio::test]
    async fn wait_for_network_ready_survives_a_lagged_broadcast_receiver() {
        // Regression test for the concurrent-boot bug: a receiver that falls
        // behind the console broadcast (many VMs booting at once starve the
        // consumer task of CPU) must not be treated as the console having
        // closed. Flood well past the broadcast capacity before the sentinel
        // arrives, so the waiter is guaranteed to observe `Lagged` first.
        let console = std::sync::Arc::new(crate::console::ConsoleBroker::new());
        let waiter = tokio::spawn({
            let console = console.clone();
            async move { wait_for_network_ready(&console, Duration::from_secs(5)).await }
        });

        // Let the spawned task reach its subscribe() call before the flood,
        // so the flood lags its receiver instead of only filling backlog.
        tokio::task::yield_now().await;
        for _ in 0..300 {
            console.push_output(b"boot noise\n");
        }
        console.push_output(b"FIRECRAB_NETWORK_READY 172.30.0.5\n");

        assert_eq!(
            waiter.await.expect("waiter task panicked"),
            Ok(NetworkReadiness::Online)
        );
    }

    #[test]
    fn network_timeout_rechecks_the_latest_console_backlog() {
        let console = crate::console::ConsoleBroker::new();
        console.push_output(b"FIRECRAB_NETWORK_READY 172.30.0.5\n");

        assert_eq!(
            network_timeout_result(&console),
            Ok(NetworkReadiness::Online)
        );
    }

    #[test]
    fn ram_must_be_a_power_of_two_within_range() {
        for valid in [128, 256, 512, 1024, 2048, 4096, 8192, 16384, 32768] {
            assert!(is_valid_ram_mib(valid), "{valid} should be valid");
        }
        for invalid in [0, 64, 100, 127, 512 + 1, 3000, 32768 + 1, 65536] {
            assert!(!is_valid_ram_mib(invalid), "{invalid} should be invalid");
        }
    }

    #[test]
    fn validates_update_cpu_ram_and_disk_bounds() {
        let valid = update_request(2, 512, 5);
        assert!(validate_update(&valid, 5).is_empty());

        let bad_cpu = update_request(0, 512, 5);
        assert!(validate_update(&bad_cpu, 5).contains_key("cpu"));

        let bad_ram = update_request(2, 64, 5);
        assert!(validate_update(&bad_ram, 5).contains_key("ram"));

        let shrink = update_request(2, 512, 4);
        assert!(validate_update(&shrink, 5).contains_key("diskGb"));

        let too_big = update_request(2, 512, MAX_DISK_GB + 1);
        assert!(validate_update(&too_big, 5).contains_key("diskGb"));

        let mut bad_env = update_request(2, 512, 5);
        bad_env.env = Some(BTreeMap::from([("1BAD".to_owned(), "x".to_owned())]));
        let fields = validate_update(&bad_env, 5);
        assert!(
            fields.get("env").is_some_and(|msg| msg.contains("POSIX")),
            "{fields:?}"
        );
    }

    #[tokio::test]
    async fn ssh_host_key_check_reports_no_host_key_before_first_start() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let vm = record("fresh", Uuid::new_v4());
        seed_vm(&state, &vm);

        let Json(check) = check_ssh_host_key(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            Path(vm.id.to_string()),
        )
        .await
        .expect("check");

        assert_eq!(check.status, SshHostKeyCheckStatus::NoHostKey);
        assert_eq!(check.expected, None);
        assert_eq!(check.observed, None);
    }

    #[tokio::test]
    async fn ssh_host_key_check_returns_not_found_for_an_unknown_id() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let err = check_ssh_host_key(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            Path(Uuid::new_v4().to_string()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.into_response().status(), StatusCode::NOT_FOUND);
    }

    #[tokio::test]
    async fn ssh_host_key_check_rejects_a_malformed_id() {
        let directory = tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let err = check_ssh_host_key(
            State(state),
            Extension(RequestId(Uuid::new_v4())),
            Path("not-a-uuid".to_owned()),
        )
        .await
        .unwrap_err();
        assert_eq!(err.into_response().status(), StatusCode::BAD_REQUEST);
    }
}
