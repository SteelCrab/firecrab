use std::os::unix::fs::MetadataExt;

use super::*;
use crate::artifacts::VmArtifactPaths;
use firecrab_api_types::{UsageResponse, VmStats};

/// One read for the whole page, without listing leases, SSH keys or environment.
pub(crate) async fn usage(State(state): State<AppState>) -> Json<UsageResponse> {
    let host = crate::host_usage::measured(&state).await;
    let mut vms = tokio::task::spawn_blocking(move || {
        let records: Vec<_> = state
            .vms
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|vm| {
                matches!(
                    vm.purpose,
                    crate::model::VmPurpose::Instance | crate::model::VmPurpose::Queue
                )
            })
            .cloned()
            .collect();
        records
            .iter()
            .map(|vm| stats(&state, vm))
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    vms.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    Json(UsageResponse { host, vms })
}

fn stats(state: &AppState, vm: &VmRecord) -> VmStats {
    let data = host_process_usage(state, vm);
    let paths = VmArtifactPaths::for_vm(&state.vms_dir_for(&vm.storage_root), vm.id);
    VmStats {
        id: vm.id.to_string(),
        name: vm.name.clone(),
        state: vm.state,
        cpu: vm.cpu,
        ram: vm.ram,
        disk_gb: vm.disk_gb,
        cpu_usage_percent: data.cpu_usage_percent,
        memory_used_mib: data.memory_used_mib,
        memory_cached_mib: data.memory_cached_mib,
        memory_total_mib: data.memory_total_mib,
        disk_used_mib: data.disk_used_mib,
        disk_total_mib: data.disk_total_mib,
        disk_held_mib: held_mib(&paths, vm.disk_generation),
        usage_history: data.history,
    }
}

pub(super) fn held_mib(paths: &VmArtifactPaths, generation: Option<Uuid>) -> Option<u64> {
    let disk = paths.rootfs(generation?).symlink_metadata().ok()?;
    disk.is_file().then(|| disk.blocks() / 2048)
}
