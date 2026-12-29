//! Shared application state: the in-memory VM record cache, live process
//! table, and runtime configuration every handler operates against.

use firecrab_api_types::{
    UpdateCheckResponse, VmNetworkWarning, VmReconciliation, VmShutdownVerdict, VmStopOutcome,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as AsyncMutex, Notify, Semaphore};
use uuid::Uuid;

use crate::firecracker::{self, ShimLauncher, VmProcess};
use crate::image_install::ImageInstallTracker;
use crate::model::VmRecord;
use crate::network::NetworkClient;
use crate::persistence::{self, PersistenceError, Store};
use crate::process_metrics::ProcessMetricsTracker;
use crate::storage::StorageRegistry;
use crate::templates::TemplateRegistry;

/// Environment-derived settings for spawning/stopping Firecracker.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    /// Default root directory for per-VM state (disk, config, console log).
    /// Prefer [`AppState::vms_dir_for`] so multi-disk VMs resolve correctly.
    pub vms_dir: PathBuf,
    /// Path to the Firecracker binary.
    pub firecracker_binary: PathBuf,
    /// How long to wait for the API socket to become ready on start.
    pub ready_timeout: Duration,
    /// Grace period before escalating SIGTERM to SIGKILL on stop.
    pub stop_grace: Duration,
    /// How long to wait for the guest's network-readiness sentinel on its
    /// serial console before failing the start (see
    /// `handlers::vms::wait_for_network_ready`).
    ///
    /// This is a hang detector, not a latency budget, so it is sized for the
    /// slowest guest rather than the typical one. Every supported template's
    /// readiness script reports *both* outcomes — `FIRECRAB_NETWORK_READY`
    /// or `FIRECRAB_NETWORK_FAILED <reason>` — so a guest that boots and
    /// simply has no working network still fails in its own good time and
    /// never reaches this bound. Only a guest that never gets far enough to
    /// run the script at all does.
    pub network_ready_timeout: Duration,
    /// How each VM's shim is started.
    pub shim: ShimLauncher,
    /// How a guest is asked to shut itself down before its VMM is stopped.
    pub guest_shutdown: GuestShutdown,
}

/// How `vm stop` asks a guest to shut itself down, and how long it waits.
#[derive(Debug, Clone, Copy)]
pub enum GuestShutdown {
    /// Runs the guest's shutdown script over SSH.
    Ssh { budget: Duration },
    /// Never asks: every stop is a forced one.
    #[cfg(test)]
    Disabled,
    /// Writes `token` to the console of a fake guest.
    #[cfg(test)]
    Console {
        token: &'static [u8],
        budget: Duration,
    },
}

impl GuestShutdown {
    /// The longest a stop waits for the guest before it uses force.
    pub(crate) fn budget(&self) -> Duration {
        match self {
            Self::Ssh { budget } => *budget,
            #[cfg(test)]
            Self::Disabled => Duration::ZERO,
            #[cfg(test)]
            Self::Console { budget, .. } => *budget,
        }
    }
}

impl RuntimeConfig {
    /// Builds config from environment-derived defaults.
    fn from_defaults(storage: &StorageRegistry, network: &NetworkClient) -> Self {
        Self {
            vms_dir: storage.default_vms_dir(),
            firecracker_binary: firecracker::default_firecracker_binary(),
            ready_timeout: Duration::from_secs(10),
            stop_grace: Duration::from_secs(5),
            // 30s used to live here, which no Rocky VM could ever meet:
            // timed on an aarch64 host at 1 vCPU / 2048 MiB, its dracut
            // initramfs alone runs past 21s, and the readiness verdict lands
            // at 67.5s (52s of that before the script's own 15s
            // wait-for-IPv4 loop). Every rocky-9.8 start failed with "timed
            // out waiting for network readiness" while the guest was still
            // booting perfectly normally. Alpine reaches its verdict in ~4s
            // and Ubuntu in between, so this bound is set by the slowest
            // template plus room for a loaded host — see the field's doc for
            // why overshooting costs nothing in the ordinary failure case.
            network_ready_timeout: Duration::from_secs(180),
            shim: default_shim_launcher(network),
            // Real guests need 4-8 s from the request to the end of the VMM.
            guest_shutdown: GuestShutdown::Ssh {
                budget: Duration::from_secs(15),
            },
        }
    }
}

#[cfg(not(test))]
fn default_shim_launcher(network: &NetworkClient) -> ShimLauncher {
    ShimLauncher::from_setting(
        std::env::var("FIRECRAB_VM_LAUNCHER").ok().as_deref(),
        network,
    )
}

/// A test binary re-executed as `vm-shim` would run the test suite instead,
/// so tests always keep their shims in-process.
#[cfg(test)]
fn default_shim_launcher(_network: &NetworkClient) -> ShimLauncher {
    ShimLauncher::InProcess
}

/// How many `run_start` calls may copy/grow a rootfs disk at once. Each
/// copy is a multi-GB sequential read+write; letting every concurrently
/// starting VM race for disk bandwidth at once makes all of them slower
/// (seek thrashing) instead of finishing any of them sooner, which reads to
/// dashboard users as VMs "stuck" in the disk-prep step
/// (`public-docs/guides/dashboard.md`).
const DISK_PREP_CONCURRENCY: usize = 2;

/// How long no VM starts after a host shutdown asked for every VM to stop.
/// Ends by itself, because that shutdown can be cancelled.
const HOST_STOP_LIMIT: Duration = Duration::from_secs(120);

/// The optional [`firecrab_api_types::VmResponse`] fields that describe the
/// latest stop and start of one VM.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct VmNotices {
    pub(crate) last_stop: Option<VmStopOutcome>,
    pub(crate) previous_shutdown: Option<VmShutdownVerdict>,
    pub(crate) network_warning: Option<VmNetworkWarning>,
    pub(crate) guest_ipv4: Option<std::net::Ipv4Addr>,
}

/// Shared state handed to every handler: in-memory VM cache, live process
/// table, template registry, and runtime config.
#[derive(Debug, Clone)]
pub struct AppState {
    /// Authenticated cluster transport and worker enrollment; journals live in SQLite.
    pub(crate) cluster: Arc<crate::cluster::Runtime>,
    /// Loopback fixture override, absent from production builds.
    #[cfg(test)]
    pub(crate) s3_test_origin: Option<String>,
    /// Port of the bound HTTP listener, set before serving requests.
    pub(crate) api_port: u16,
    /// In-memory cache of every VM record, mirrored to [`AppState::store`].
    pub vms: Arc<Mutex<HashMap<Uuid, VmRecord>>>,
    /// Results from startup or explicit network retry; never persisted as live health.
    pub(crate) reconciliation: Arc<Mutex<HashMap<Uuid, VmReconciliation>>>,
    /// What the latest stop and start of each VM found out; never persisted.
    pub(crate) vm_notices: Arc<Mutex<HashMap<Uuid, VmNotices>>>,
    /// When the host last began to shut down.
    pub(crate) host_stop_began: Arc<Mutex<Option<Instant>>>,
    /// Verified boot template registry.
    pub templates: Arc<TemplateRegistry>,
    /// SQLite-backed durable storage.
    pub(crate) store: Store,
    /// Fixed-endpoint provider client; credentials remain in the private store.
    pub(crate) pipe_ai: crate::pipe_ai::OpenAi,
    pub(crate) pipe_ai_anthropic: crate::pipe_ai::anthropic::Anthropic,
    pub(crate) pipe_ai_logins: Arc<crate::pipe_ai::LoginRegistry>,
    /// Serializes inference with disconnect/rotation, so successful disconnect blocks new calls.
    pub(crate) pipe_ai_mutations: Arc<AsyncMutex<()>>,
    /// Durable AI projects and bounded model/guest execution coordination.
    pub(crate) sandbox: Arc<crate::ai_sandbox::Runtime>,
    /// Encrypted, host-local PipeSecrets vault; opened lazily on first use.
    pub(crate) secrets: Arc<crate::secrets::Vault>,
    /// Active per-VM lifecycle locks; weak entries do not retain deleted VM IDs.
    pub(crate) vm_mutations: Arc<Mutex<HashMap<Uuid, Weak<AsyncMutex<()>>>>>,
    /// Short service configuration/operation claims; never held while booting a guest.
    pub(crate) service_mutations: Arc<AsyncMutex<()>>,
    /// Per-service bounded observation exporters.
    pub(crate) observations: Arc<crate::service_observation::Runtime>,
    /// Serializes durable apply admission and identical retry lookup, never worker execution.
    pub(crate) stack_apply_admission: Arc<AsyncMutex<()>>,
    /// Serializes RabbitMQ engine lifecycle and queue declarations.
    pub(crate) queue_mutations: Arc<AsyncMutex<()>>,
    /// Bound Git network work across all sources; checks never mutate host resources.
    pub(crate) stack_source_permits: Arc<Semaphore>,
    /// One image/VM deployment at a time bounds replica surge on one host.
    pub(crate) service_deploy_permits: Arc<Semaphore>,
    /// Wakes waiting Deploy workers after queue order or ownership changes.
    pub(crate) service_deploy_changed: Arc<Notify>,
    /// Live VM id -> its running Firecracker process handle.
    pub(crate) processes: Arc<Mutex<HashMap<Uuid, VmProcess>>>,
    /// Environment-derived runtime settings.
    pub(crate) runtime: Arc<RuntimeConfig>,
    /// Admin-registered storage roots (`FIRECRAB_STORAGE_ROOTS`).
    pub(crate) storage: Arc<StorageRegistry>,
    /// Bounds how many `start_vm` calls copy/grow a rootfs disk at once.
    pub(crate) disk_prep_permits: Arc<Semaphore>,
    /// Client for the privileged `firecrab-helper` (bridge/TAP/firewall).
    pub(crate) network: NetworkClient,
    /// Serializes desired-state firewall snapshots with per-VM policy/TAP
    /// mutations. Without this, an older snapshot from one concurrent start
    /// could arrive after a newer one and remove the newer VM's policy.
    pub(crate) network_mutations: Arc<AsyncMutex<()>>,
    /// Async image registration jobs (`POST /api/images/{alias}/install`).
    pub(crate) image_installs: ImageInstallTracker,
    /// Async package acquisition jobs (`POST /api/images/{alias}/package`).
    pub(crate) image_packages: ImageInstallTracker,
    /// Async digest-pinned kernel acquisition jobs (`POST /api/kernels/{version}/install`).
    pub(crate) kernel_installs: ImageInstallTracker,
    /// Automatic choices in flight, before the guest confirms the new version.
    pub(crate) kernel_boots: Arc<Mutex<HashMap<Uuid, String>>>,
    /// Async from-scratch distro bootstrap sessions (`POST /api/images/{alias}/bootstrap`).
    pub(crate) bootstraps: crate::bootstrap::BootstrapTracker,
    /// Async OCI import jobs (`POST /api/oci/import`).
    pub(crate) oci_imports: ImageInstallTracker,
    /// Original OCI transfers run separately from M2Image conversion.
    pub(crate) registry_transfers: ImageInstallTracker,
    pub(crate) registry_transfer_permits: Arc<Semaphore>,
    /// Async MicroRegistry register jobs (`POST /api/microregistry/register`).
    pub(crate) microregistry_registers: ImageInstallTracker,
    pub(crate) host_usage: Arc<AsyncMutex<Option<crate::host_usage::Sampler>>>,
    pub(crate) process_metrics: Arc<Mutex<ProcessMetricsTracker>>,
    /// Last successful `GET /api/update` result and when it was taken; GitHub's
    /// unauthenticated rate limit is 60/hour per IP, so the dashboard's poll
    /// must not reach GitHub on every tick.
    pub(crate) update_check: Arc<AsyncMutex<Option<(std::time::Instant, UpdateCheckResponse)>>>,
    pub(crate) workspace_setups: Arc<crate::workspace_setup::Runtime>,
}

impl AppState {
    /// Builds state backed by the default SQLite database path.
    pub async fn new(templates: TemplateRegistry) -> Result<Self, PersistenceError> {
        Self::with_db_file(templates, persistence::default_db_file()).await
    }

    /// Builds state backed by an explicit database path, loading every
    /// record into the in-memory cache. Records the previous run left
    /// active are settled by [`crate::reconcile::reconcile`].
    pub(crate) async fn with_db_file(
        templates: TemplateRegistry,
        db_file: PathBuf,
    ) -> Result<Self, PersistenceError> {
        let secrets = Arc::new(crate::secrets::Vault::new(
            db_file.with_extension("secrets"),
        ));
        let sandbox_root = db_file.with_extension("sandbox");
        let sandbox_database = db_file.clone();
        let (store, vms) = tokio::task::spawn_blocking(move || {
            let store = Store::open(&db_file)?;
            // Live states from the previous run stay as they are: the VM
            // may still be running, and `reconcile::reconcile` decides.
            let vms = store.load_all()?;
            Ok::<_, PersistenceError>((store, vms))
        })
        .await
        .expect("persistence startup task panicked")?;

        let storage = StorageRegistry::from_env();
        let network = NetworkClient::from_env();
        let runtime = RuntimeConfig::from_defaults(&storage, &network);
        Ok(AppState {
            cluster: Arc::new(crate::cluster::Runtime::default()),
            #[cfg(test)]
            s3_test_origin: None,
            api_port: 5523,
            vms: Arc::new(Mutex::new(vms)),
            templates: Arc::new(templates),
            store,
            stack_apply_admission: Arc::new(AsyncMutex::new(())),
            stack_source_permits: Arc::new(Semaphore::new(4)),
            pipe_ai: crate::pipe_ai::OpenAi::new(),
            pipe_ai_anthropic: crate::pipe_ai::anthropic::Anthropic::new(),
            pipe_ai_logins: Arc::new(crate::pipe_ai::LoginRegistry::default()),
            pipe_ai_mutations: Arc::new(AsyncMutex::new(())),
            sandbox: Arc::new(crate::ai_sandbox::Runtime::new(
                sandbox_root,
                sandbox_database,
            )),
            vm_mutations: Arc::new(Mutex::new(HashMap::new())),
            secrets,
            service_mutations: Arc::new(AsyncMutex::new(())),
            observations: Arc::new(crate::service_observation::Runtime::default()),
            queue_mutations: Arc::new(AsyncMutex::new(())),
            service_deploy_permits: Arc::new(Semaphore::new(1)),
            service_deploy_changed: Arc::new(Notify::new()),
            processes: Arc::new(Mutex::new(HashMap::new())),
            reconciliation: Arc::new(Mutex::new(HashMap::new())),
            vm_notices: Arc::new(Mutex::new(HashMap::new())),
            host_stop_began: Arc::new(Mutex::new(None)),
            runtime: Arc::new(runtime),
            storage: Arc::new(storage),
            disk_prep_permits: Arc::new(Semaphore::new(DISK_PREP_CONCURRENCY)),
            network,
            network_mutations: Arc::new(AsyncMutex::new(())),
            image_installs: ImageInstallTracker::from_env(),
            image_packages: ImageInstallTracker::from_env(),
            kernel_boots: Arc::default(),
            kernel_installs: ImageInstallTracker::with_base_url(
                crate::oci::kernel::configured_registry_url().unwrap_or_else(|| "none".to_owned()),
            ),
            bootstraps: crate::bootstrap::BootstrapTracker::default(),
            oci_imports: ImageInstallTracker::default(),
            registry_transfers: ImageInstallTracker::default(),
            registry_transfer_permits: Arc::new(Semaphore::new(2)),
            microregistry_registers: ImageInstallTracker::default(),
            host_usage: Arc::default(),
            process_metrics: Arc::new(Mutex::new(ProcessMetricsTracker::default())),
            update_check: Arc::new(AsyncMutex::new(None)),
            workspace_setups: Arc::new(crate::workspace_setup::Runtime::default()),
        })
    }

    /// Serializes lifecycle requests for one VM without blocking other VMs.
    pub(crate) async fn lock_vm(&self, id: Uuid) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = {
            let mut locks = self.vm_mutations.lock().unwrap_or_else(|p| p.into_inner());
            locks.retain(|_, lock| lock.strong_count() > 0);
            if let Some(lock) = locks.get(&id).and_then(Weak::upgrade) {
                lock
            } else {
                let lock = Arc::new(AsyncMutex::new(()));
                locks.insert(id, Arc::downgrade(&lock));
                lock
            }
        };
        lock.lock_owned().await
    }

    /// Refuses VM starts from now on, for [`HOST_STOP_LIMIT`].
    pub(crate) fn begin_host_stop(&self) {
        *self
            .host_stop_began
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Instant::now());
    }

    pub(crate) fn host_is_stopping(&self) -> bool {
        self.last_host_stop()
            .is_some_and(|began| began.elapsed() < HOST_STOP_LIMIT)
    }

    /// When a host stop last began, also after it ran out.
    pub(crate) fn last_host_stop(&self) -> Option<Instant> {
        *self
            .host_stop_began
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// `{storage_root}/vms` for this VM. Resolves env/default roots first,
    /// then MicroStorage rows in the DB. Falls back to the default root if
    /// the id vanished (delete still works; start fails with a clear error
    /// when capacity/path is checked at create).
    pub(crate) fn vms_dir_for(&self, storage_root: &str) -> PathBuf {
        if let Ok(dir) = self.storage.vms_dir(storage_root) {
            return dir;
        }
        if let Ok(uuid) = Uuid::parse_str(storage_root)
            && let Ok(Some((_, _, path))) = self.store.micro_storage(uuid)
        {
            return PathBuf::from(path).join("vms");
        }
        self.runtime.vms_dir.clone()
    }

    /// Resolves a selectable storage id to its host path (not the `vms/`
    /// child). Used for free-space checks and list labels.
    pub(crate) fn storage_path_for(
        &self,
        storage_root: &str,
    ) -> Result<PathBuf, crate::storage::StorageError> {
        if let Some(root) = self.storage.get(storage_root) {
            return Ok(root.path.clone());
        }
        if let Ok(uuid) = Uuid::parse_str(storage_root)
            && let Ok(Some((_, _, path))) = self.store.micro_storage(uuid)
        {
            return Ok(PathBuf::from(path));
        }
        Err(crate::storage::StorageError::UnknownRoot(
            storage_root.to_owned(),
        ))
    }

    /// Whether `storage_root` is known (env/default or MicroStorage).
    pub(crate) fn storage_root_known(&self, storage_root: &str) -> bool {
        self.storage_path_for(storage_root).is_ok()
    }

    /// Free-space gate for create/assign.
    pub(crate) fn ensure_storage_capacity(
        &self,
        storage_root: &str,
        need_bytes: u64,
    ) -> Result<(), crate::storage::StorageError> {
        let path = self.storage_path_for(storage_root)?;
        crate::storage::StorageRegistry::ensure_capacity_at(&path, need_bytes)
    }

    /// Overrides the net-helper client, for tests that spin up a fake
    /// net-helper (see `network::test_support`) instead of a real one.
    #[cfg(test)]
    pub(crate) fn with_test_network(mut self, network: NetworkClient) -> Self {
        self.network = network;
        self
    }

    /// Overrides the runtime config, for tests that need a fake Firecracker
    /// binary or a short timeout. Also rewires storage so the default root's
    /// `vms` dir matches `runtime.vms_dir`.
    #[cfg(test)]
    pub(crate) fn with_test_runtime(mut self, runtime: RuntimeConfig) -> Self {
        let root_path = runtime
            .vms_dir
            .parent()
            .map(PathBuf::from)
            .unwrap_or_else(|| runtime.vms_dir.clone());
        self.storage = Arc::new(StorageRegistry::single("default", root_path));
        self.runtime = Arc::new(runtime);
        self
    }

    /// Replaces the storage registry (multi-disk create tests).
    #[cfg(test)]
    pub(crate) fn with_test_storage(mut self, storage: StorageRegistry) -> Self {
        let runtime = RuntimeConfig {
            vms_dir: storage.default_vms_dir(),
            firecracker_binary: self.runtime.firecracker_binary.clone(),
            ready_timeout: self.runtime.ready_timeout,
            stop_grace: self.runtime.stop_grace,
            network_ready_timeout: self.runtime.network_ready_timeout,
            shim: self.runtime.shim.clone(),
            guest_shutdown: self.runtime.guest_shutdown,
        };
        self.storage = Arc::new(storage);
        self.runtime = Arc::new(runtime);
        self
    }
}
