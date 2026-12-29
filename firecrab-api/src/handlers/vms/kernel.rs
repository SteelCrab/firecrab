//! One boot decision. A failed attempt never overwrites the last successful kernel.
use super::*;
use crate::image_install::Architecture;
use crate::kernel_manager;
use crate::model::KernelRefusal;
use crate::oci::kernel as cache;
use crate::templates::TemplateVersion;
use std::path::PathBuf;

fn selectable_vm(state: &AppState, id: Uuid, request_id: Uuid) -> Result<VmRecord, AppError> {
    let vm = state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .get(&id)
        .cloned()
        .ok_or_else(|| AppError::not_found(request_id))?;
    if kernel_manager::image_version(state, &vm).is_none()
        || !kernel_manager::can_update(state, &vm).map_err(|_| AppError::internal(request_id))?
    {
        return Err(AppError::conflict(
            "kernel_fixed",
            "This sandbox has a fixed kernel.",
            request_id,
        ));
    }
    if vm.state == VmState::Starting {
        return Err(AppError::invalid_state(vm.state, request_id));
    }
    Ok(vm)
}

pub async fn update_vm_kernel(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    ValidatedJson(request): ValidatedJson<firecrab_api_types::UpdateVmKernelRequest>,
) -> Result<Json<VmResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let unavailable = || {
        AppError::conflict(
            "kernel_not_installed",
            "Install the selected kernel before choosing it.",
            request_id.0,
        )
    };
    // Reject fixed images before consulting a slow or unavailable registry.
    if request.version.is_some() {
        selectable_vm(&state, id, request_id.0)?;
    }
    let version = match request.version.as_deref() {
        Some("newest") => {
            let Json(rows) =
                crate::handlers::kernels::list_kernels(State(state.clone()), Extension(request_id))
                    .await?;
            Some(
                rows.into_iter()
                    .find(|row| row.newest)
                    .ok_or_else(unavailable)?
                    .version,
            )
        }
        _ => request.version,
    };
    let _operation = if let Some(version) = version.as_deref() {
        if kernel_manager::cache_path(version).is_none() {
            return Err(unavailable());
        }
        let guard = state
            .kernel_installs
            .operation_lock(version)
            .lock_owned()
            .await;
        if !cache::cached_kernel_is_valid(
            state.templates.image_root_path(),
            Architecture::HOST,
            version,
        )
        .await
        {
            return Err(unavailable());
        }
        Some(guard)
    } else {
        None
    };
    // The VM may have started or changed owners while we waited for the catalog or file.
    let _guard = state.lock_vm(id).await;
    let mut vm = selectable_vm(&state, id, request_id.0)?;
    vm.kernel_next = version;
    // Publish the durable choice and the in-memory reference together, even if HTTP is cancelled.
    state
        .store
        .update(&vm)
        .map_err(|_| AppError::internal(request_id.0))?;
    state
        .vms
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(id, vm.clone());
    drop(_operation);
    let lease = lease_for(&state, id).await;
    Ok(Json(vm_response(&state, &vm, lease.as_ref())))
}

pub async fn get_refused_kernel_log(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
) -> Result<Json<VmLogResponse>, AppError> {
    let id = parse_id(&id, request_id.0)?;
    let (dir, runtime) = {
        let vms = state.vms.lock().unwrap_or_else(|p| p.into_inner());
        let vm = vms
            .get(&id)
            .ok_or_else(|| AppError::not_found(request_id.0))?;
        let runtime = vm.kernel_refused.as_ref().map(|r| r.runtime_id);
        (state.vms_dir_for(&vm.storage_root), runtime)
    };
    tokio::task::spawn_blocking(move || read_console_log(&dir, id, runtime, true))
        .await
        .map(Json)
        .map_err(|_| AppError::internal(request_id.0))
}

pub(super) struct Attempt {
    pub path: PathBuf,
    pub retry: Option<(Uuid, VmShutdownVerdict)>,
}

pub(super) enum AttemptError {
    Host(String),
    Guest {
        message: String,
        code: &'static str,
        runtime_id: Uuid,
        previous_shutdown: VmShutdownVerdict,
    },
}

impl From<String> for AttemptError {
    fn from(error: String) -> Self {
        Self::Host(error)
    }
}

pub(super) struct Choice<'a> {
    state: &'a AppState,
    id: Uuid,
    image: String,
    present: String,
    target: String,
    refused: Option<KernelRefusal>,
    auto: bool,
}

impl Drop for Choice<'_> {
    fn drop(&mut self) {
        self.state
            .kernel_boots
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.id);
    }
}

impl Choice<'_> {
    fn changed(&self) -> bool {
        self.present != self.target
    }

    pub(super) fn commit(&mut self, vm: &mut VmRecord) {
        vm.kernel_next = None;
        if let Some(failed) = self.refused.take() {
            vm.kernel_refused = Some(failed);
        } else if self.changed() {
            vm.kernel = (self.target != self.image).then(|| self.target.clone());
            vm.kernel_refused = None;
        }
    }

    pub(super) fn after_start(&self) {
        if self.auto {
            kernel_manager::fetch_newest(self.state);
        }
    }
}

pub(super) async fn choose<'a>(
    state: &'a AppState,
    vm: &VmRecord,
    user_vm: bool,
) -> Result<Option<Choice<'a>>, String> {
    let Some(image) = kernel_manager::image_version(state, vm) else {
        return Ok(None);
    };
    if !user_vm
        || state
            .store
            .vm_stack_name(vm.id)
            .map_err(|_| "Could not read the VM owner".to_owned())?
            .is_some()
    {
        return Ok(None);
    }
    let auto = state
        .store
        .kernel_auto_update()
        .map_err(|_| "Could not read automatic kernel updates".to_owned())?;
    let present = vm.kernel.as_deref().unwrap_or(&image);
    let root = state.templates.image_root_path();
    let installed = if auto && vm.kernel_next.is_none() {
        cache::newest_installed(root, Architecture::HOST).await
    } else {
        None
    };
    let target = kernel_manager::target(
        present,
        vm.kernel_next.as_deref(),
        installed.as_deref(),
        vm.kernel_refused.as_ref().map(|r| r.version.as_str()),
        auto,
        true,
    );
    let mut choice = Choice {
        state,
        id: vm.id,
        image: image.clone(),
        present: present.to_owned(),
        target: target.to_owned(),
        refused: None,
        auto,
    };
    if choice.changed() {
        let operation = state.kernel_installs.operation_lock(target);
        let _guard = operation.lock().await;
        if cache::cached_kernel_is_valid(root, Architecture::HOST, target).await {
            state
                .kernel_boots
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .insert(vm.id, target.to_owned());
        } else {
            tracing::warn!(vm_id = %vm.id, version = target, "skipping missing or damaged kernel");
            choice.target.clone_from(&choice.present);
        }
    }
    Ok(Some(choice))
}

pub(super) async fn resolve_template(
    state: &AppState,
    vm: &VmRecord,
    choice: Option<&Choice<'_>>,
) -> Result<Arc<TemplateVersion>, String> {
    if let Some(template) = state
        .templates
        .resolve_version(&vm.template, &vm.template_version)
    {
        return Ok(template);
    }
    let missing = || {
        format!(
            "template {}/{} is not registered",
            vm.template, vm.template_version
        )
    };
    let choice = choice.ok_or_else(missing)?;
    let _image = state
        .image_installs
        .operation_lock(&vm.template)
        .lock_owned()
        .await;
    let mut spec = state
        .templates
        .registered_spec(&vm.template, &vm.template_version)
        .ok_or_else(missing)?;
    let version = &choice.target;
    if version != &choice.image {
        // Verify a temporary version against the chosen file. Never repin the image.
        present_path(vm, choice, version).await?;
        spec.kernel = kernel_manager::cache_path(version).ok_or_else(missing)?;
        let templates = state.templates.clone();
        return tokio::task::spawn_blocking(move || templates.build_version(&spec))
            .await
            .map_err(|_| missing())?
            .map_err(|_| missing());
    }
    let _version = state
        .kernel_installs
        .operation_lock(version)
        .lock_owned()
        .await;
    present_path(vm, choice, version).await?;
    let templates = state.templates.clone();
    tokio::task::spawn_blocking(move || templates.register_spec(spec))
        .await
        .map_err(|_| missing())?
        .map_err(|_| missing())
}

async fn present_path(
    vm: &VmRecord,
    choice: &Choice<'_>,
    version: &str,
) -> Result<PathBuf, String> {
    let state = choice.state;
    let root = state.templates.image_root_path();
    let missing = || format!("Kernel {version} is missing or damaged and could not be downloaded");
    let relative = kernel_manager::cache_path(version).ok_or_else(missing)?;
    if !cache::cached_kernel_is_valid(root, Architecture::HOST, version).await
        && cache::ensure_managed_kernel(
            root,
            Architecture::HOST,
            version,
            state.kernel_installs.base_url(),
            None,
        )
        .await
        .is_err()
    {
        if version == choice.present
            && version != choice.image
            && cache::cached_kernel_is_valid(root, Architecture::HOST, &choice.image).await
        {
            return Err(format!(
                "{}. To use the image kernel, run `firecrab kernel update {} --version {}`",
                missing(),
                vm.name,
                choice.image
            ));
        }
        return Err(missing());
    }
    Ok(root.join(relative))
}

pub(super) fn reason(code: &str, log: &str) -> String {
    let Some(panic) = log.lines().rev().find(|line| line.contains("Kernel panic")) else {
        return code.to_owned();
    };
    format!("{code}: {panic}")
        .chars()
        .filter(|c| !c.is_control())
        .take(200)
        .collect()
}

async fn refusal(
    state: &AppState,
    vm: &VmRecord,
    runtime_id: Uuid,
    version: String,
    code: &'static str,
) -> KernelRefusal {
    let dir = state.vms_dir_for(&vm.storage_root);
    let id = vm.id;
    let reason = tokio::task::spawn_blocking(move || {
        let log = read_console_log(&dir, id, Some(runtime_id), true);
        reason(code, &log.console_log)
    })
    .await
    .unwrap_or_else(|_| code.to_owned());
    KernelRefusal {
        version,
        reason,
        at_ms: epoch_millis(),
        runtime_id,
    }
}

pub(super) async fn start<'a>(
    state: &'a AppState,
    vm: &VmRecord,
    template: Arc<TemplateVersion>,
    user_vm: bool,
    guest_env: BTreeMap<String, String>,
    mut choice: Option<Choice<'a>>,
) -> Result<(StartedVm, Option<Choice<'a>>), String> {
    let mut record = vm.clone();
    let path = match &choice {
        Some(c) if c.changed() => state
            .templates
            .image_root_path()
            .join(kernel_manager::cache_path(&c.target).ok_or("Invalid managed kernel")?),
        Some(c) => present_path(vm, c, &c.present).await?,
        None => state.templates.artifact_path(&template.kernel),
    };
    let mut attempt = Attempt { path, retry: None };
    loop {
        let network = setup_vm_network(state, &record).await?;
        let result = finish_run_start(
            state,
            &record,
            template.clone(),
            &network,
            guest_env.clone(),
            user_vm,
            attempt,
        )
        .await;
        if result.is_err() {
            teardown_vm_network(state, vm.id).await;
        }
        let (message, code, runtime_id, previous_shutdown) = match result {
            Ok(started) => return Ok((started, choice)),
            Err(AttemptError::Host(error)) => return Err(error),
            Err(AttemptError::Guest {
                message,
                code,
                runtime_id,
                previous_shutdown,
            }) => (message, code, runtime_id, previous_shutdown),
        };
        let Some(c) = choice
            .as_mut()
            .filter(|c| c.changed() && c.refused.is_none())
        else {
            return Err(message);
        };
        if state.host_is_stopping() {
            return Err(message);
        }
        let failed = refusal(state, vm, runtime_id, c.target.clone(), code).await;
        finish_startup_timeline(
            state,
            vm.id,
            StartupStepOutcome::Failed,
            Some(format!(
                "Kernel {} failed ({}). Retrying with {}",
                c.target, failed.reason, c.present
            )),
        );
        c.refused = Some(failed);
        // Preparation allocated the durable disk. Only the runtime is new on retry.
        record = state
            .vms
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&vm.id)
            .filter(|live| {
                live.state == VmState::Starting && live.last_runtime_id == Some(runtime_id)
            })
            .cloned()
            .ok_or("Start interrupted before kernel rollback")?;
        set_startup_step(state, vm.id, StartupStep::PreparingDisk);
        attempt = Attempt {
            path: present_path(vm, c, &c.present).await?,
            retry: Some((runtime_id, previous_shutdown)),
        };
    }
}
