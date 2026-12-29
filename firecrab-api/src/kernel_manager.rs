//! Catalog and installation jobs for prebuilt registry kernels.

use crate::image_install::{Architecture, ImageInstallTracker};
use crate::model::{VmRecord, VmState};
use crate::oci::{kernel, kernel_legacy};
use crate::persistence::PersistenceError;
use crate::state::AppState;
use crate::templates::TemplateRegistry;
use firecrab_api_types::{KernelInstallResponse, KernelResponse};
use std::path::{Path, PathBuf};

/// An explicit version wins even if it is older or failed on the last boot.
pub(crate) fn target<'a>(
    present: &'a str,
    next: Option<&'a str>,
    installed: Option<&'a str>,
    refused: Option<&str>,
    auto: bool,
    updatable: bool,
) -> &'a str {
    if !updatable {
        return present;
    }
    if let Some(next) = next {
        return next;
    }
    installed
        .filter(|&v| {
            auto && Some(v) != refused && kernel::version_key(v) > kernel::version_key(present)
        })
        .unwrap_or(present)
}

pub(crate) fn image_version(
    state: &crate::state::AppState,
    vm: &crate::model::VmRecord,
) -> Option<String> {
    if let Some(template) = state
        .templates
        .resolve_version(&vm.template, &vm.template_version)
    {
        return version_for_path(template.kernel.relative_path());
    }
    // Missing files skip registration on service restart. Their durable image pin still counts.
    let spec = state
        .templates
        .registered_spec(&vm.template, &vm.template_version)?;
    version_for_path(&spec.kernel)
}

pub(crate) fn can_update(state: &AppState, vm: &VmRecord) -> Result<bool, PersistenceError> {
    Ok(state.store.is_user_vm(vm)? && state.store.vm_stack_name(vm.id)?.is_none())
}

pub(crate) fn versions<'a>(
    vm: &'a VmRecord,
    image: Option<&'a str>,
    updatable: bool,
) -> (Option<&'a str>, Option<&'a str>) {
    // Taking ownership cannot replace the kernel of a live guest. Its next boot uses the image.
    let live = vm.state.has_live_runtime() && vm.state != VmState::Starting;
    let current = vm.kernel.as_deref().filter(|_| updatable || live).or(image);
    (current, vm.kernel_next.as_deref().filter(|_| updatable))
}

pub(crate) struct Reference {
    pub id: uuid::Uuid,
    pub name: String,
    pub current: bool,
    pub next: bool,
}

pub(crate) fn references(state: &AppState, version: &str) -> Vec<Reference> {
    // Snapshot pins and VM records together. Check ownership outside these locks.
    let candidates: Vec<_> = {
        let pins = state.kernel_boots.lock().unwrap_or_else(|p| p.into_inner());
        let vms = state.vms.lock().unwrap_or_else(|p| p.into_inner());
        vms.values()
            .filter_map(|vm| {
                let image = image_version(state, vm);
                let pinned = pins.get(&vm.id).is_some_and(|v| v == version)
                    || image.as_deref() == Some(version);
                (pinned
                    || vm.kernel.as_deref() == Some(version)
                    || vm.kernel_next.as_deref() == Some(version))
                .then(|| (vm.clone(), image, pinned))
            })
            .collect()
    };
    candidates
        .into_iter()
        .filter_map(|(vm, image, pinned)| {
            // Keep a possible reference when the owner cannot be read.
            let updatable = (vm.kernel.is_some() || vm.kernel_next.is_some())
                && image.is_some()
                && can_update(state, &vm).unwrap_or(true);
            let (current, next) = versions(&vm, image.as_deref(), updatable);
            let current = current == Some(version);
            let next = next == Some(version);
            (current || next || pinned).then_some(Reference {
                id: vm.id,
                name: vm.name,
                current,
                next,
            })
        })
        .collect()
}

/// The start has already finished. A registry stall cannot delay this guest.
pub(crate) fn fetch_newest(state: &crate::state::AppState) {
    let Some(base) = state.kernel_installs.base_url().map(str::to_owned) else {
        return;
    };
    let tracker = state.kernel_installs.clone();
    let templates = (*state.templates).clone();
    let Ok(single) = tracker.operation_lock("automatic").try_lock_owned() else {
        return;
    };
    tokio::spawn(async move {
        let _single = single;
        let root = templates.image_root_path();
        let Ok((packages, true)) = kernel::registry::catalog_status(root, Some(&base)).await else {
            tracing::debug!("skipping automatic download without a current kernel catalog");
            return;
        };
        let Some(package) = packages
            .iter()
            .find(|p| p.architecture == Architecture::HOST && p.end_of_life != Some(true))
        else {
            return;
        };
        let version = &package.version;
        if kernel::newest_installed(root, Architecture::HOST)
            .await
            .is_some_and(|v| kernel::version_key(&v) >= kernel::version_key(version))
        {
            return;
        }
        {
            let _guard = tracker.operation_lock(version).lock_owned().await;
            if tracker.any_running()
                || tracker
                    .begin_with(version, "kernel package installation started")
                    .is_err()
            {
                return;
            }
        }
        // The installer shares the cache lock with OCI imports and checks the receipt again.
        run_install(tracker.clone(), templates, version.clone(), Some(base)).await;
        if tracker.snapshot(version).status == firecrab_api_types::ImageInstallStatus::Failed {
            tracing::warn!(version, "automatic kernel download failed");
        }
    });
}

/// Three recent published releases plus locally installed versions for rollback.
pub async fn list(
    image_root: &Path,
    templates: &TemplateRegistry,
    downloads: &ImageInstallTracker,
) -> Result<Vec<KernelResponse>, crate::oci::ResolveError> {
    let architecture = Architecture::HOST;
    let mut versions = kernel::installed_versions(image_root, architecture).await;
    let (mut packages, online) =
        kernel::registry::catalog_for_list(image_root, downloads.base_url())
            .await
            .unwrap_or_else(|_| {
                tracing::debug!("kernel registry unavailable, listing local kernels");
                (Vec::new(), false)
            });
    packages.retain(|p| p.architecture == architecture);
    let newest = online
        .then(|| packages.iter().find(|p| p.end_of_life != Some(true)))
        .flatten();
    for package in packages.iter().take(3).chain(newest) {
        if !versions.contains(&package.version) {
            versions.push(package.version.clone());
        }
    }
    versions.sort_by_key(|version| std::cmp::Reverse(kernel::version_key(version)));
    let mut chosen_offline = false;
    let mut result = Vec::new();
    for version in versions {
        let installed = kernel::cached_kernel_is_valid(image_root, architecture, &version).await;
        let relative =
            kernel::cache_relative(architecture, &version).expect("validated catalog version");
        let receipt = kernel::built_kernel(image_root, architecture, &version).await;
        let legacy = kernel_legacy::image_digest(architecture, &version);
        let image_sha256 = receipt
            .as_ref()
            .map(|receipt| receipt.image_sha256.clone())
            .or_else(|| legacy.as_ref().map(|pin| digest_body(pin)))
            .unwrap_or_default();
        let package = packages.iter().find(|package| package.version == version);
        let package_sha256 = receipt
            .as_ref()
            .and_then(|receipt| receipt.package_sha256.clone())
            .or_else(|| package.map(|package| package.sha256.encoded().to_owned()))
            .unwrap_or_default();
        result.push(KernelResponse {
            catalog_online: downloads.base_url().map(|_| online),
            newest: if online {
                newest.is_some_and(|p| p.version == version)
            } else if !chosen_offline
                && installed
                && package.is_none_or(|p| p.end_of_life != Some(true))
            {
                chosen_offline = true;
                true
            } else {
                false
            },
            sandboxes: Vec::new(),
            version: version.clone(),
            released_at: None,
            published_at: package.and_then(|package| package.published_at.clone()),
            install_source: Some("registry".to_owned()),
            end_of_life: package.and_then(|package| package.end_of_life),
            architecture: architecture.as_str().to_owned(),
            image: kernel::image_name(architecture, &version).expect("validated image name"),
            image_sha256,
            package_sha256,
            size_bytes: if installed {
                tokio::fs::metadata(image_root.join(&relative))
                    .await
                    .ok()
                    .map(|metadata| metadata.len())
            } else {
                None
            },
            installed,
            in_use: templates
                .list_aliases()
                .into_iter()
                .any(|template| template.kernel.relative_path() == relative),
            package_url: receipt
                .as_ref()
                .and_then(|receipt| receipt.package_url.clone())
                .or_else(|| {
                    package
                        .filter(|_| downloads.base_url().is_some())
                        .map(|package| package.url.clone())
                }),
        });
    }
    Ok(result)
}

/// Version validation is independent from network availability.
pub fn cache_path(version: &str) -> Option<PathBuf> {
    kernel::cache_relative(Architecture::HOST, version)
}

/// Recover a kernel version only from a managed path for the host architecture.
pub fn version_for_path(path: &Path) -> Option<String> {
    kernel::version_for_path(Architecture::HOST, path)
}

/// Download or reuse a kernel and record the install job's final result.
pub async fn run_install(
    tracker: ImageInstallTracker,
    templates: TemplateRegistry,
    version: String,
    releases_url: Option<String>,
) {
    tracker.append_log(
        &version,
        format!("kernel package installation started for {version}"),
    );
    match kernel::ensure_managed_kernel(
        templates.image_root_path(),
        Architecture::HOST,
        &version,
        releases_url.as_deref(),
        Some(&tracker),
    )
    .await
    {
        Ok(path) => {
            tracker.append_log(&version, format!("verified and cached {}", path.display()));
            tracker.finish_ok_with(
                &version,
                "kernel ready — registry package and image verified",
            );
        }
        Err(crate::oci::ResolveError::Cancelled) => {
            tracker.finish_cancelled(&version, "kernel installation cancelled")
        }
        Err(error) => tracker.finish_err_with(&version, format!("kernel install failed: {error}")),
    }
}

/// Expose the current install status, log, timing, and package download progress.
pub fn snapshot(tracker: &ImageInstallTracker, version: &str) -> KernelInstallResponse {
    let snapshot = tracker.snapshot(version);
    KernelInstallResponse {
        started_by_request: None,
        version: version.to_owned(),
        status: snapshot.status,
        cancelling: Some(tracker.is_cancelling(version)),
        log: snapshot.log,
        started_at_ms: snapshot.started_at_ms,
        ended_at_ms: snapshot.ended_at_ms,
        downloaded_bytes: snapshot.downloaded_bytes,
        total_bytes: snapshot.total_bytes,
    }
}

/// Convert a prefixed legacy digest to the API's bare hexadecimal form.
fn digest_body(value: &str) -> String {
    value.strip_prefix("sha256:").unwrap_or(value).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn only_an_explicit_choice_can_downgrade_or_retry_a_refused_kernel() {
        let current = "7.3.11";
        let old = "7.3.7";
        let new = "7.4";
        for (next, installed, refused, auto, allowed, expected) in [
            (None, None, None, true, true, current),
            (None, Some(old), None, true, true, current),
            (None, Some(new), None, true, true, new),
            (None, Some(new), Some(new), true, true, current),
            (None, Some(new), Some(old), true, true, new),
            (None, Some(new), None, false, true, current),
            (Some(old), Some(new), None, true, true, old),
            (Some(new), Some(new), Some(new), false, true, new),
            (Some(current), Some(new), None, true, true, current),
            (None, Some(new), None, true, false, current),
            (Some(new), Some(new), None, true, false, current),
        ] {
            assert_eq!(
                target(current, next, installed, refused, auto, allowed),
                expected
            );
        }
        for (present, newest, expected) in [
            ("7.4", "7.4.0", "7.4"),
            ("7.4", "7.4.1", "7.4.1"),
            ("7.2.2-vsock1", "7.3.10", "7.3.10"),
            ("7.10", "7.9.9", "7.10"),
        ] {
            assert_eq!(
                target(present, None, Some(newest), None, true, true),
                expected
            );
        }
    }

    #[test]
    fn cache_path_accepts_numeric_releases_and_rejects_paths_and_prereleases() {
        assert!(cache_path("7.2.12").is_some());
        for version in ["not-a-kernel", "../7.2.12", "7.3-rc1"] {
            assert!(cache_path(version).is_none());
        }
    }

    #[test]
    fn managed_paths_round_trip_for_new_and_legacy_releases() {
        for version in ["7.2.12", "7.2.2-vsock1"] {
            let path = cache_path(version).unwrap();
            assert_eq!(version_for_path(&path).as_deref(), Some(version));
        }
        assert!(version_for_path(Path::new("kernel/vmlinux-7.2.12-x86_64")).is_none());
    }

    #[tokio::test]
    async fn disabled_source_lists_only_local_kernels_and_fails_a_new_build() {
        let directory = tempdir().unwrap();
        let templates = TemplateRegistry::from_specs(directory.path(), std::iter::empty()).unwrap();
        let tracker = ImageInstallTracker::disabled();
        assert!(
            list(directory.path(), &templates, &tracker)
                .await
                .unwrap()
                .is_empty()
        );
        tracker.begin_with("7.2.12", "test install").unwrap();
        run_install(tracker.clone(), templates, "7.2.12".to_owned(), None).await;
        let result = snapshot(&tracker, "7.2.12");
        assert_eq!(
            result.status,
            firecrab_api_types::ImageInstallStatus::Failed
        );
        assert!(
            result
                .log
                .contains("kernel registry downloads are disabled")
        );
    }

    #[tokio::test]
    async fn an_unavailable_upstream_and_empty_cache_give_an_empty_list() {
        let directory = tempdir().unwrap();
        let templates = TemplateRegistry::from_specs(directory.path(), std::iter::empty()).unwrap();
        let downloads = ImageInstallTracker::with_base_url("http://127.0.0.1:1");
        assert!(
            list(directory.path(), &templates, &downloads)
                .await
                .unwrap()
                .is_empty()
        );
    }
}
