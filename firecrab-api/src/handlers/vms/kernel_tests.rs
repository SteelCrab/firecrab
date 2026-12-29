use super::*;
use crate::firecracker::test_support::{SERVE_LOOP, fake_firecracker, short_tempdir};
use crate::image_install::{Architecture, ImageInstallTracker};
use crate::kernel_manager::cache_path;
use crate::oci::kernel_tests::install_fixture_kernel;
use crate::templates::TemplateSpec;
use std::fs;
use std::path::Path as FsPath;
use test_support::{record, seed_vm, test_state_with_binary};

const OLD: &str = "7.3.7";
const NEW: &str = "7.4";

fn request() -> Extension<RequestId> {
    Extension(RequestId(Uuid::new_v4()))
}

async fn fixture(root: &FsPath, behavior: &str, manual: bool) -> (AppState, Uuid) {
    let serve = SERVE_LOOP.replace(
        "print(\"FIRECRAB_NETWORK_READY",
        "if ready: print(\"FIRECRAB_NETWORK_READY",
    );
    let guest = format!(
        r#"
import json
config = json.load(open(sys.argv[sys.argv.index("--config-file") + 1]))
new = "7.4-" in config["boot-source"]["kernel_image_path"]
ready = True
{behavior}
{serve}
"#
    );
    let mut state = test_state_with_binary(root, fake_firecracker(root, &guest)).await;
    state.kernel_installs = ImageInstallTracker::disabled();
    for version in [OLD, NEW] {
        install_fixture_kernel(root, Architecture::HOST, version).await;
    }
    let mut vm = record("dev", Uuid::new_v4());
    vm.template = "managed".into();
    let template = state
        .templates
        .register_spec(TemplateSpec {
            alias: vm.template.clone(),
            version: vm.template_version.clone(),
            kernel: cache_path(OLD).unwrap(),
            initrd: None,
            rootfs: "rootfs".into(),
            boot_args: "console=ttyS0".into(),
        })
        .unwrap();
    vm.template_kernel_sha256 = template.kernel.sha256().to_owned();
    vm.kernel_next = manual.then(|| NEW.to_owned());
    seed_vm(&state, &vm);
    (state, vm.id)
}

async fn start(state: &AppState, id: Uuid) -> Result<Json<VmResponse>, AppError> {
    start_vm(State(state.clone()), request(), Path(id.to_string())).await
}

async fn stop(state: &AppState, id: Uuid) {
    let Json(vm) = stop_vm(State(state.clone()), request(), Path(id.to_string()))
        .await
        .unwrap();
    assert_eq!(vm.state, VmState::Stopped);
}

#[tokio::test]
async fn rollback_keeps_the_shutdown_verdict_from_before_both_attempts() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), r#"
if new:
    import subprocess
    subprocess.run(["debugfs", "-w", "-R", "feature needs_recovery", config["drives"][0]["path_on_host"]], check=True)
    ready = False
"#, true).await;
    let Json(vm) = start(&state, id).await.unwrap();
    stop(&state, id).await;
    let record = state.store.load_all().unwrap().remove(&id).unwrap();
    assert!(
        record
            .kernel_refused
            .unwrap()
            .reason
            .starts_with("no_ready_line")
    );
    let disk = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, id)
        .rootfs(record.disk_generation.unwrap());
    let list = rootfs::run_debugfs(&disk, &format!("cat {}", boot_record::BOOTS_PATH)).unwrap();
    let boots = String::from_utf8(list.stdout).unwrap();
    assert_eq!(
        vm.previous_shutdown,
        Some(VmShutdownVerdict::Clean),
        "{boots}"
    );
    assert!(
        boots.ends_with(&format!("{} clean\n", record.last_runtime_id.unwrap())),
        "{boots}"
    );
}

#[tokio::test]
async fn a_host_stop_during_a_failed_attempt_prevents_a_second_boot() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "sys.exit(1)", true).await;
    let permits = state
        .disk_prep_permits
        .clone()
        .acquire_many_owned(state.disk_prep_permits.available_permits() as u32)
        .await
        .unwrap();
    let task_state = state.clone();
    let task = tokio::spawn(async move { start(&task_state, id).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !state.kernel_boots.lock().unwrap().contains_key(&id) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    state.begin_host_stop();
    drop(permits);
    assert!(task.await.unwrap().is_err());
    let vm = &state.vms.lock().unwrap()[&id];
    assert_eq!(vm.state, VmState::Error);
    assert!(vm.kernel_refused.is_none());
    assert_eq!(vm.kernel_next.as_deref(), Some(NEW));
    assert_eq!(
        vm.startup_timeline
            .iter()
            .filter(|s| s.step == StartupStep::StartingProcess)
            .count(),
        1
    );
}

#[tokio::test]
async fn choosing_a_kernel_does_not_block_vm_operations_while_waiting() {
    use futures_util::FutureExt;
    let dir = short_tempdir();
    let (mut state, id) = fixture(dir.path(), "", false).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.kernel_installs =
        ImageInstallTracker::with_base_url(format!("http://{}", listener.local_addr().unwrap()));
    let choose = |version: &str| {
        update_vm_kernel(
            State(state.clone()),
            request(),
            Path(id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmKernelRequest {
                version: Some(version.into()),
            }),
        )
    };
    let pending = choose("newest");
    tokio::pin!(pending);
    tokio::select! {
        _ = &mut pending => panic!("selection completed before the catalog arrived"),
        connection = listener.accept() => {
            let _connection = connection.unwrap();
            assert!(state.lock_vm(id).now_or_never().is_some());
        }
    }
    let version_lock = state.kernel_installs.operation_lock(NEW).lock_owned().await;
    let blocked = choose(NEW);
    tokio::pin!(blocked);
    assert!(blocked.as_mut().now_or_never().is_none());
    assert!(state.lock_vm(id).now_or_never().is_some());
    take_over(&state, id, true);
    drop(version_lock);
    let error = blocked.await.unwrap_err();
    assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    assert!(state.vms.lock().unwrap()[&id].kernel_next.is_none());
}

#[tokio::test]
async fn a_missing_current_override_suggests_only_a_verified_image_kernel() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "assert new", true).await;
    let Json(_) = start(&state, id).await.unwrap();
    stop(&state, id).await;
    fs::remove_file(dir.path().join(cache_path(NEW).unwrap())).unwrap();
    for valid in [true, false] {
        if !valid {
            fs::write(dir.path().join(cache_path(OLD).unwrap()), b"damaged").unwrap();
        }
        assert!(start(&state, id).await.is_err());
        let vm = &state.vms.lock().unwrap()[&id];
        let detail = vm
            .startup_timeline
            .last()
            .unwrap()
            .detail
            .as_deref()
            .unwrap();
        assert!(detail.contains(NEW));
        assert_eq!(
            detail.contains(&format!("firecrab kernel update dev --version {OLD}")),
            valid,
            "{detail}"
        );
    }
}

#[tokio::test]
async fn auto_update_commits_only_at_readiness_and_stop_keeps_the_kernel() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "assert new", false).await;
    let Json(vm) = start(&state, id).await.unwrap();
    assert_eq!(vm.state, VmState::Running);
    assert_eq!(
        state.store.load_all().unwrap()[&id].kernel.as_deref(),
        Some(NEW)
    );
    assert!(start(&state, id).await.is_err());
    stop(&state, id).await;
    let vm = state.store.load_all().unwrap().remove(&id).unwrap();
    assert_eq!(vm.kernel.as_deref(), Some(NEW));
    assert!(vm.kernel_next.is_none() && vm.kernel_refused.is_none());
    let reopened = crate::persistence::Store::open(&dir.path().join("data/firecrab.db")).unwrap();
    assert_eq!(reopened.load_all().unwrap()[&id].kernel, vm.kernel);
}

#[tokio::test]
async fn a_guest_exit_or_silence_retries_on_the_same_disk_and_keeps_the_failed_log() {
    for (behavior, reason) in [
        (
            "if new: print('Kernel panic - not syncing: test', flush=True); sys.exit(1)",
            "guest_ended",
        ),
        (
            "if new: ready = False; print('silent guest', flush=True)",
            "no_ready_line",
        ),
    ] {
        let dir = short_tempdir();
        let (state, id) = fixture(dir.path(), behavior, true).await;
        let Json(vm) = start(&state, id).await.unwrap();
        assert_eq!(vm.state, VmState::Running);
        assert_eq!(
            vm.startup_timeline
                .iter()
                .filter(|s| s.step == StartupStep::PreparingDisk)
                .count(),
            2
        );
        assert_eq!(
            vm.startup_timeline
                .iter()
                .filter(|s| s.outcome == StartupStepOutcome::Failed)
                .count(),
            1
        );
        let record = state.store.load_all().unwrap().remove(&id).unwrap();
        let failed = record.kernel_refused.unwrap();
        assert!(record.kernel.is_none() && record.kernel_next.is_none());
        assert_eq!(failed.version, NEW);
        assert!(failed.reason.starts_with(reason), "{}", failed.reason);
        assert_ne!(Some(failed.runtime_id), record.last_runtime_id);
        let Json(log) =
            get_refused_kernel_log(State(state.clone()), request(), Path(id.to_string()))
                .await
                .unwrap();
        let Json(active_log) = get_vm_log(State(state.clone()), request(), Path(id.to_string()))
            .await
            .unwrap();
        assert!(active_log.console_log.contains("FIRECRAB_NETWORK_READY"));
        assert_eq!(vm.kernel_version.as_deref(), Some(OLD));
        assert_eq!(vm.kernel_refused.unwrap().version, NEW);
        assert!(log.console_log.contains(if reason == "guest_ended" {
            "Kernel panic"
        } else {
            "silent guest"
        }));
        stop(&state, id).await;
        let Json(retry) = start(&state, id).await.unwrap();
        assert!(
            retry
                .startup_timeline
                .iter()
                .all(|s| s.outcome == StartupStepOutcome::Succeeded)
        );
        assert_eq!(
            state.store.load_all().unwrap()[&id].disk_generation,
            record.disk_generation
        );
        stop(&state, id).await;
    }
}

#[tokio::test]
async fn two_failed_guests_or_a_host_error_do_not_consume_the_choice() {
    for host_failure in [false, true] {
        let dir = short_tempdir();
        let (state, id) = fixture(dir.path(), "sys.exit(1)", true).await;
        if host_failure {
            fs::remove_file(dir.path().join("rootfs")).unwrap();
        }
        assert!(start(&state, id).await.is_err());
        let vm = state.vms.lock().unwrap()[&id].clone();
        assert_eq!(vm.state, VmState::Error);
        assert_eq!(vm.kernel_next.as_deref(), Some(NEW));
        assert!(vm.kernel_refused.is_none());
        assert_eq!(
            vm.startup_timeline
                .iter()
                .filter(|s| s.step == StartupStep::PreparingDisk)
                .count(),
            if host_failure { 1 } else { 2 }
        );
    }
}

#[tokio::test]
async fn guest_poweroff_preserves_the_kernel_for_the_next_start() {
    let dir = short_tempdir();
    let guest = format!(
        "assert new\n{}",
        crate::firecracker::test_support::SERVE_ONCE_THEN_EXIT
    );
    let (state, id) = fixture(dir.path(), &guest, true).await;
    state.store.set_kernel_auto_update(false).unwrap();
    for _ in 0..2 {
        let Json(running) = start(&state, id).await.unwrap();
        assert_eq!(running.kernel_version.as_deref(), Some(NEW));
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                let vm = &state.store.load_all().unwrap()[&id];
                if vm.state == VmState::Stopped {
                    assert_eq!(vm.kernel.as_deref(), Some(NEW));
                    assert!(vm.kernel_next.is_none());
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn a_host_api_timeout_does_not_retry_a_kernel() {
    let dir = short_tempdir();
    let (mut state, id) = fixture(dir.path(), "time.sleep(60)", true).await;
    Arc::make_mut(&mut state.runtime).ready_timeout = std::time::Duration::from_millis(500);
    assert!(start(&state, id).await.is_err());
    let vm = &state.vms.lock().unwrap()[&id];
    assert_eq!(
        vm.startup_timeline
            .iter()
            .filter(|s| s.step == StartupStep::StartingProcess)
            .count(),
        1
    );
    assert!(vm.kernel_refused.is_none());
    assert_eq!(vm.kernel_next.as_deref(), Some(NEW));
}

#[tokio::test]
async fn a_corrupt_choice_is_skipped_and_missing_current_is_named_offline() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "assert not new", true).await;
    fs::write(dir.path().join(cache_path(NEW).unwrap()), b"bad").unwrap();
    let Json(_) = start(&state, id).await.unwrap();
    stop(&state, id).await;
    fs::remove_file(dir.path().join(cache_path(OLD).unwrap())).unwrap();
    assert!(start(&state, id).await.is_err());
    let vm = &state.vms.lock().unwrap()[&id];
    assert!(
        vm.startup_timeline
            .last()
            .unwrap()
            .detail
            .as_ref()
            .unwrap()
            .contains(OLD)
    );
}

#[tokio::test]
async fn delete_cannot_remove_an_automatic_choice_before_the_guest_is_ready() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "assert new", false).await;
    let permits = state
        .disk_prep_permits
        .clone()
        .acquire_many_owned(state.disk_prep_permits.available_permits() as u32)
        .await
        .unwrap();
    let task_state = state.clone();
    let task = tokio::spawn(async move { start(&task_state, id).await });
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        while !state.kernel_boots.lock().unwrap().contains_key(&id) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let remove = || {
        crate::handlers::kernels::delete_kernel(State(state.clone()), Path(NEW.into()), request())
    };
    assert_eq!(
        remove().await.unwrap_err().into_response().status(),
        StatusCode::CONFLICT
    );
    drop(permits);
    let Json(_) = task.await.unwrap().unwrap();
    stop(&state, id).await;
    assert_eq!(
        remove().await.unwrap_err().into_response().status(),
        StatusCode::CONFLICT
    );
    assert!(dir.path().join(cache_path(NEW).unwrap()).is_file());
}

#[tokio::test]
async fn reconciliation_between_attempts_preserves_the_choice_and_releases_the_runtime() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "", true).await;
    let mut vm = state.vms.lock().unwrap()[&id].clone();
    vm.state = VmState::Starting;
    vm.last_runtime_id = Some(Uuid::new_v4());
    vm.disk_generation = Some(Uuid::new_v4());
    let runtime = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, id)
        .create_runtime(vm.last_runtime_id.unwrap())
        .unwrap();
    fs::write(
        runtime.exit_status,
        r#"{"code":1,"signal":null,"stop_requested":false}"#,
    )
    .unwrap();
    state.store.update(&vm).unwrap();
    state.vms.lock().unwrap().insert(id, vm.clone());
    crate::reconcile::reconcile(&state).await;
    let after = &state.store.load_all().unwrap()[&id];
    assert_eq!(after.state, VmState::Error);
    assert_eq!(after.kernel_next, vm.kernel_next);
    assert_eq!(after.disk_generation, vm.disk_generation);
    assert!(after.kernel.is_none() && after.kernel_refused.is_none());
    assert!(!state.processes.lock().unwrap().contains_key(&id));
}

#[tokio::test]
async fn choosing_while_running_protects_the_next_kernel_and_can_be_cleared() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "assert not new", false).await;
    state.store.set_kernel_auto_update(false).unwrap();
    let Json(vm) = start(&state, id).await.unwrap();
    assert_eq!(vm.kernel_version.as_deref(), Some(OLD));
    assert_eq!(vm.kernel_updatable, Some(true));
    let choose = |v: Option<&str>| {
        update_vm_kernel(
            State(state.clone()),
            request(),
            Path(id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmKernelRequest {
                version: v.map(str::to_owned),
            }),
        )
    };
    let Json(marked) = choose(Some("newest")).await.unwrap();
    assert_eq!(marked.kernel_version, vm.kernel_version);
    assert_eq!(marked.kernel_next.as_deref(), Some(NEW));
    let Json(rows) = crate::handlers::kernels::list_kernels(State(state.clone()), request())
        .await
        .unwrap();
    let latest = rows.iter().find(|row| row.newest).unwrap();
    assert!(latest.in_use && latest.sandboxes[0].next);
    assert_eq!(latest.sandboxes[0].id, id);
    let err = choose(Some("7.5")).await.unwrap_err();
    assert_eq!(err.into_response().status(), StatusCode::CONFLICT);
    assert!(choose(None).await.unwrap().0.kernel_next.is_none());
    stop(&state, id).await;
    assert!(
        crate::handlers::kernels::delete_kernel(State(state.clone()), Path(NEW.into()), request())
            .await
            .is_ok()
    );
}

fn take_over(state: &AppState, id: Uuid, stack: bool) {
    if stack {
        state.store.register_stack("demo").unwrap();
        state
            .store
            .bind_stack_resource(
                "demo",
                &firecrab_stack::Binding {
                    kind: firecrab_stack::ResourceKind::Vm,
                    key: "worker".into(),
                    resource_id: id,
                },
            )
            .unwrap();
    } else {
        state.vms.lock().unwrap().get_mut(&id).unwrap().purpose = crate::model::VmPurpose::Builder;
    }
}

#[tokio::test]
async fn a_sandbox_taken_over_keeps_its_running_kernel_then_uses_only_the_image() {
    for stack in [true, false] {
        let dir = short_tempdir();
        let (state, id) = fixture(dir.path(), "", true).await;
        let Json(_) = start(&state, id).await.unwrap();
        let Json(_) = update_vm_kernel(
            State(state.clone()),
            request(),
            Path(id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmKernelRequest {
                version: Some(NEW.into()),
            }),
        )
        .await
        .unwrap();
        take_over(&state, id, stack);
        let response = || {
            let record = state.vms.lock().unwrap()[&id].clone();
            vm_response(&state, &record, None)
        };
        let running = response();
        let active = crate::kernel_manager::references(&state, NEW);
        stop(&state, id).await;
        assert_eq!(running.kernel_version.as_deref(), Some(NEW));
        assert_eq!(running.kernel_updatable, Some(false));
        assert!(active.iter().any(|r| r.current));
        let stopped = response();
        assert_eq!(stopped.kernel_version.as_deref(), Some(OLD));
        assert!(stopped.kernel_next.is_none());
        assert!(crate::kernel_manager::references(&state, NEW).is_empty());
        let Json(restarted) = start(&state, id).await.unwrap();
        stop(&state, id).await;
        assert_eq!(restarted.kernel_version.as_deref(), Some(OLD));
        assert!(restarted.kernel_next.is_none());
        let stored = &state.store.load_all().unwrap()[&id];
        assert!(stored.kernel.is_none() && stored.kernel_next.is_none());
        assert!(crate::kernel_manager::references(&state, NEW).is_empty());
    }
}

#[tokio::test]
async fn stack_bindings_and_feature_owners_override_manual_and_automatic_choices() {
    for stack in [true, false] {
        let dir = short_tempdir();
        let (state, id) = fixture(dir.path(), "", true).await;
        take_over(&state, id, stack);
        let record = state.vms.lock().unwrap()[&id].clone();
        let user = state.store.is_user_vm(&record).unwrap();
        assert_eq!(user, stack);
        assert!(!crate::kernel_manager::can_update(&state, &record).unwrap());
        assert!(
            kernel::choose(&state, &record, user)
                .await
                .unwrap()
                .is_none()
        );
        let error = update_vm_kernel(
            State(state),
            request(),
            Path(id.to_string()),
            ValidatedJson(firecrab_api_types::UpdateVmKernelRequest {
                version: Some(NEW.into()),
            }),
        )
        .await
        .unwrap_err();
        assert_eq!(error.into_response().status(), StatusCode::CONFLICT);
    }
}

#[tokio::test]
async fn a_fixed_image_refuses_even_newest_when_the_catalog_is_empty() {
    let dir = short_tempdir();
    let mut state = test_support::test_state(dir.path()).await;
    state.kernel_installs = ImageInstallTracker::disabled();
    let vm = record("fixed", Uuid::new_v4());
    seed_vm(&state, &vm);
    let response = update_vm_kernel(
        State(state),
        request(),
        Path(vm.id.to_string()),
        ValidatedJson(firecrab_api_types::UpdateVmKernelRequest {
            version: Some("newest".into()),
        }),
    )
    .await
    .unwrap_err()
    .into_response();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["error"]["code"],
        "kernel_fixed"
    );
}

#[tokio::test]
async fn a_missing_image_kernel_does_not_block_a_working_override_after_restart() {
    let dir = short_tempdir();
    let (mut state, id) = fixture(dir.path(), "assert new", true).await;
    state.store.set_kernel_auto_update(false).unwrap();
    fs::remove_file(dir.path().join(cache_path(OLD).unwrap())).unwrap();
    state.templates = Arc::new(crate::templates::TemplateRegistry::load_from(dir.path()).unwrap());
    for _ in 0..2 {
        let Json(vm) = start(&state, id).await.unwrap();
        assert_eq!(vm.kernel_version.as_deref(), Some(NEW));
        assert_eq!(vm.kernel_updatable, Some(true));
        assert!(vm.kernel_next.is_none());
        stop(&state, id).await;
        assert!(
            crate::kernel_manager::references(&state, OLD)
                .iter()
                .any(|r| r.id == id)
        );
    }
}

#[tokio::test]
async fn the_rejected_console_includes_a_late_panic_in_a_long_log() {
    let dir = short_tempdir();
    let (state, id) = fixture(dir.path(), "", false).await;
    let runtime_id = Uuid::new_v4();
    let runtime = crate::artifacts::VmArtifactPaths::for_vm(&state.runtime.vms_dir, id)
        .create_runtime(runtime_id)
        .unwrap();
    fs::write(
        firecracker::console_log_path(&runtime),
        format!(
            "{}\nKernel panic - late\n",
            "a".repeat(MAX_LOG_BYTES as usize)
        ),
    )
    .unwrap();
    let mut vm = state.vms.lock().unwrap()[&id].clone();
    vm.kernel_refused = Some(crate::model::KernelRefusal {
        version: NEW.into(),
        reason: "guest_ended".into(),
        at_ms: 42,
        runtime_id,
    });
    state.vms.lock().unwrap().insert(id, vm);
    let Json(log) = get_refused_kernel_log(State(state), request(), Path(id.to_string()))
        .await
        .unwrap();
    assert!(log.truncated && log.console_log.contains("Kernel panic - late"));
}

#[tokio::test]
async fn a_missing_managed_image_after_service_restart_names_the_kernel_to_restore() {
    let dir = short_tempdir();
    let (mut state, id) = fixture(dir.path(), "", false).await;
    state.store.set_kernel_auto_update(false).unwrap();
    fs::remove_file(dir.path().join(cache_path(OLD).unwrap())).unwrap();
    state.templates = Arc::new(crate::templates::TemplateRegistry::load_from(dir.path()).unwrap());
    assert!(start(&state, id).await.is_err());
    let vm = state.vms.lock().unwrap()[&id].clone();
    assert!(
        vm.startup_timeline
            .last()
            .unwrap()
            .detail
            .as_ref()
            .unwrap()
            .contains(OLD)
    );
}

#[test]
fn the_last_panic_line_is_bounded_and_contains_no_controls() {
    let log = format!(
        "Kernel panic - first\nother\nKernel panic - last\t{}\r\n",
        "가".repeat(255)
    );
    let reason = kernel::reason("guest_ended", &log);
    assert!(reason.starts_with("guest_ended: Kernel panic - last"));
    assert_eq!(reason.chars().count(), 200);
    assert!(!reason.chars().any(char::is_control));
    assert_eq!(kernel::reason("no_ready_line", "other"), "no_ready_line");
}
