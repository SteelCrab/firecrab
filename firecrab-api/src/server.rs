use std::collections::HashSet;
use std::env;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use axum::extract::{DefaultBodyLimit, Request, State};
use axum::http::{HeaderName, HeaderValue, Method, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, delete, get, post};
use axum::{Extension, Router};
use thiserror::Error;
use tokio::sync::Semaphore;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::services::{ServeDir, ServeFile};
use uuid::Uuid;

use crate::error::AppError;
use crate::handlers;
use crate::state::AppState;

const MAX_REQUEST_BODY: usize = 64 * 1024;
const X_REQUEST_ID: HeaderName = HeaderName::from_static("x-request-id");

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("invalid FIRECRAB_BIND_ADDR: {0}")]
    InvalidBindAddress(String),
    #[error("invalid FIRECRAB_ALLOWED_ORIGINS value: {0}")]
    InvalidOrigin(String),
}

#[derive(Debug, Clone)]
pub struct HttpConfig {
    pub bind_addr: SocketAddr,
    pub allowed_origins: Vec<HeaderValue>,
    pub max_concurrent_requests: usize,
    pub request_timeout: Duration,
    /// Directory of built dashboard assets to serve, or `None` to serve none
    /// (`public-docs/guides/dashboard.md`). Set when an installed deploy
    /// should answer the browser itself instead of needing a Vite dev server
    /// alongside it; unset during development, where `npm run dev` proxies
    /// to this API.
    pub static_root: Option<PathBuf>,
}

impl HttpConfig {
    pub fn load() -> Result<Self, ConfigError> {
        let bind = bind_addr_or_default(env::var("FIRECRAB_BIND_ADDR").ok());
        let production = env::var("FIRECRAB_ENV").is_ok_and(|value| value == "production");
        let origins = env::var("FIRECRAB_ALLOWED_ORIGINS").unwrap_or_else(|_| {
            if production {
                String::new()
            } else {
                "http://localhost:8080".to_owned()
            }
        });

        let mut config = Self::from_values(&bind, &origins)?;
        config.static_root = resolve_static_root(env::var("FIRECRAB_STATIC_ROOT").ok());
        Ok(config)
    }

    fn from_values(bind: &str, origins: &str) -> Result<Self, ConfigError> {
        let bind_addr = SocketAddr::from_str(bind)
            .map_err(|_| ConfigError::InvalidBindAddress(bind.to_owned()))?;

        let allowed_origins = origins
            .split(',')
            .map(str::trim)
            .filter(|origin| !origin.is_empty())
            .map(|origin| {
                HeaderValue::from_str(origin)
                    .map_err(|_| ConfigError::InvalidOrigin(origin.to_owned()))
            })
            .collect::<Result<Vec<_>, _>>()?;

        Ok(Self {
            bind_addr,
            allowed_origins,
            max_concurrent_requests: 128,
            request_timeout: Duration::from_secs(10),
            static_root: None,
        })
    }
}

/// The dashboard assets to serve, if any. A configured directory that has no
/// `index.html` is treated as absent and logged rather than failing startup:
/// the API is still fully usable over HTTP, and a half-built `dist/` should
/// not stop VMs from being managed.
fn resolve_static_root(configured: Option<String>) -> Option<PathBuf> {
    let root = PathBuf::from(configured?);
    if root.join("index.html").is_file() {
        return Some(root);
    }
    tracing::warn!(
        path = %root.display(),
        "FIRECRAB_STATIC_ROOT has no index.html; serving the API only"
    );
    None
}

pub(crate) fn bind_addr_or_default(configured: Option<String>) -> String {
    configured.unwrap_or_else(|| "127.0.0.1:5523".to_owned())
}

#[derive(Clone)]
struct HttpPolicy {
    allowed_origins: HashSet<HeaderValue>,
}

#[derive(Clone)]
struct RequestLimits {
    permits: Arc<Semaphore>,
    /// `None` leaves a request without a deadline; it still takes a permit.
    timeout: Option<Duration>,
}

impl RequestLimits {
    /// The same permits for a route whose work can outlast the deadline.
    fn without_deadline(&self) -> Self {
        Self {
            permits: Arc::clone(&self.permits),
            timeout: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RequestId(pub Uuid);

pub fn build_router(state: AppState, config: &HttpConfig) -> Router {
    let policy = HttpPolicy {
        allowed_origins: config.allowed_origins.iter().cloned().collect(),
    };
    let limits = RequestLimits {
        permits: Arc::new(Semaphore::new(config.max_concurrent_requests)),
        timeout: Some(config.request_timeout),
    };
    let mut cors = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::PATCH,
            Method::DELETE,
        ])
        .allow_headers([
            header::CONTENT_TYPE,
            HeaderName::from_static("idempotency-key"),
        ]);
    if !config.allowed_origins.is_empty() {
        cors = cors.allow_origin(AllowOrigin::list(config.allowed_origins.clone()));
    }

    // The console WebSocket is intentionally its own sub-router: it must
    // stay open far longer than `enforce_limits`' request timeout allows,
    // and a request body limit means nothing for an upgraded connection.
    // Everything else keeps the full REST stack (CORS, body limit,
    // timeout/concurrency), except setup, recovery, VM stop and inspection below; every sub-router
    // still gets origin enforcement and request-id tagging, applied after
    // the merge below.
    //
    // It also lives under a completely separate `/ws` prefix rather than
    // nested under `/api/vms/{id}/...`: dev-proxies (trunk's included) pick
    // HTTP vs. WebSocket handling per configured path prefix, not by
    // inspecting each request's Upgrade header, so an HTTP-proxied `/api`
    // prefix and a WS-proxied path can't overlap.
    // Every route that can change a VM, grouped so a pool member (#291) can
    // be refused in one place; reads on the same paths pass through.
    let vm_mutations = Router::new()
        .route(
            "/api/vms/{id}",
            get(handlers::vms::get_vm)
                .put(handlers::vms::update_vm)
                .delete(handlers::vms::delete_vm),
        )
        .route("/api/vms/{id}/start", post(handlers::vms::start_vm_request))
        .route(
            "/api/vms/{id}/pause",
            post(handlers::vm_execution::pause_vm),
        )
        .route(
            "/api/vms/{id}/resume",
            post(handlers::vm_execution::resume_vm),
        )
        .route(
            "/api/vms/{id}/storage",
            axum::routing::put(handlers::vms::assign_vm_storage),
        )
        .route(
            "/api/vms/{id}/shells",
            axum::routing::put(handlers::vms::update_vm_shells),
        )
        .route(
            "/api/vms/{id}/port-forwards",
            axum::routing::put(handlers::vms::update_vm_port_forwards),
        )
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::pool::guard::reject_pool_owned,
        ));

    let rest = Router::new()
        .route(
            "/api/stacks",
            get(handlers::stacks::list).post(handlers::stacks::register),
        )
        .route("/api/stacks/{name}/plan", post(handlers::stacks::plan))
        .route(
            "/api/stacks/{name}/source",
            get(handlers::stack_sources::get).put(handlers::stack_sources::configure),
        )
        .route(
            "/api/stacks/{name}/source/check",
            post(handlers::stack_sources::check),
        )
        .route(
            "/api/stacks/{name}/source/history",
            get(handlers::stack_sources::history),
        )
        .route(
            "/api/stacks/{name}/source/sync",
            post(handlers::stack_sources::sync),
        )
        .route(
            "/api/stacks/{name}/apply",
            post(handlers::stack_applies::apply),
        )
        .route(
            "/api/stacks/{name}/applies/{id}",
            get(handlers::stack_applies::get),
        )
        .route(
            "/api/stacks/{name}",
            get(handlers::stacks::get).delete(handlers::stacks::delete),
        )
        .route("/api/stacks/{name}/bindings", post(handlers::stacks::bind))
        .route("/api/stacks/{name}/unbind", post(handlers::stacks::unbind))
        .route(
            "/api/security-groups",
            get(handlers::security_groups::list).post(handlers::security_groups::create),
        )
        .route(
            "/api/security-groups/{id}",
            get(handlers::security_groups::get)
                .put(handlers::security_groups::update)
                .delete(handlers::security_groups::delete),
        )
        .route(
            "/api/security-groups/{id}/rules",
            axum::routing::put(handlers::security_groups::replace_rules),
        )
        .route(
            "/api/schedules",
            get(handlers::schedules::list).post(handlers::schedules::create),
        )
        .route(
            "/api/schedules/{id}",
            get(handlers::schedules::get)
                .put(handlers::schedules::update)
                .delete(handlers::schedules::delete),
        )
        .route(
            "/api/schedules/{id}/enabled",
            axum::routing::put(handlers::schedules::set_enabled),
        )
        .route(
            "/api/schedules/{id}/runs",
            get(handlers::schedules::history),
        )
        .route(
            "/api/micro-services",
            get(handlers::micro_services::list).post(handlers::micro_services::create),
        )
        .route(
            "/api/micro-services/{id}",
            get(handlers::micro_services::get)
                .put(handlers::micro_services::update)
                .delete(handlers::micro_services::delete),
        )
        .route(
            "/api/micro-services/{id}/deployment",
            get(crate::service_runtime::get).post(crate::service_runtime::deploy),
        )
        .route(
            "/api/micro-services/{id}/auto-deploy",
            get(crate::service_runtime::auto_deploy::get)
                .put(crate::service_runtime::auto_deploy::configure),
        )
        .route(
            "/api/micro-services/{id}/auto-deploy/pause",
            post(crate::service_runtime::auto_deploy::pause),
        )
        .route(
            "/api/micro-services/{id}/auto-deploy/resume",
            post(crate::service_runtime::auto_deploy::resume),
        )
        .route(
            "/api/micro-services/{id}/updates",
            post(crate::service_runtime::deploy::update),
        )
        .route(
            "/api/micro-services/{id}/releases",
            get(crate::service_runtime::deploy::releases),
        )
        .route(
            "/api/micro-services/{id}/rollback",
            post(crate::service_runtime::deploy::rollback),
        )
        .route(
            "/api/micro-services/{id}/deployment/retry",
            post(crate::service_runtime::deploy::retry),
        )
        .route(
            "/api/micro-services/{id}/deployments/{operation_id}",
            get(crate::service_runtime::deploy::operation),
        )
        .route(
            "/api/micro-services/{id}/deployments/{operation_id}/cancel",
            post(crate::service_runtime::queue::cancel),
        )
        .route(
            "/api/micro-services/{id}/deployment/check",
            post(crate::service_runtime::check),
        )
        .route(
            "/api/micro-services/{id}/stop",
            post(crate::service_runtime::stop),
        )
        .merge(vm_mutations)
        .route(
            "/api/vms",
            get(handlers::vms::list_vms).post(handlers::vms::create_vm_route),
        )
        .route("/api/vms/{id}/log", get(handlers::vms::get_vm_log))
        .route(
            "/api/vms/{id}/ssh-key",
            get(handlers::vms::download_ssh_key),
        )
        .route(
            "/api/vms/{id}/ssh-host-key",
            get(handlers::vms::get_ssh_host_key),
        )
        .route(
            "/api/vms/{id}/ssh-host-key/check",
            get(handlers::vms::check_ssh_host_key),
        )
        .route("/api/network", get(handlers::network::get_network_info))
        .route("/api/host", get(handlers::network::get_host_status))
        .route(
            "/api/micromanager/activity",
            get(handlers::micromanager::activity),
        )
        .route("/api/info", get(handlers::info::get_info))
        .route(
            "/api/pipe",
            get(handlers::pipe::inspect).put(handlers::pipe::apply),
        )
        .route("/api/pipe/disable", post(handlers::pipe::disable))
        .route("/api/pipe/auth", get(handlers::pipe_auth::list))
        .route(
            "/api/pipe/storage",
            get(handlers::pipe_storage::list).post(handlers::pipe_storage::create),
        )
        .route(
            "/api/pipe/storage/{id}",
            get(handlers::pipe_storage::get)
                .put(handlers::pipe_storage::update)
                .delete(handlers::pipe_storage::delete),
        )
        .route(
            "/api/pipe/storage/{id}/verify",
            post(handlers::pipe_storage::verify),
        )
        .route(
            "/api/pipe/storage/{id}/objects",
            get(handlers::pipe_storage::objects),
        )
        .route(
            "/api/pipe/auth/{provider}",
            axum::routing::put(handlers::pipe_auth::save).delete(handlers::pipe_auth::delete),
        )
        .route(
            "/api/pipe/databases",
            get(handlers::pipe_databases::list).post(handlers::pipe_databases::create),
        )
        .route(
            "/api/pipe/databases/test",
            post(handlers::pipe_databases::test),
        )
        .route(
            "/api/pipe/databases/{id}",
            delete(handlers::pipe_databases::delete).put(handlers::pipe_databases::update),
        )
        .route(
            "/api/pipe/databases/{id}/tables",
            get(handlers::pipe_databases::tables),
        )
        .route(
            "/api/pipe/databases/{id}/preview",
            post(handlers::pipe_databases::preview),
        )
        .route(
            "/api/pipe/databases/{id}/access",
            axum::routing::put(handlers::pipe_databases::access),
        )
        .route(
            "/api/pipe/databases/{id}/rows",
            post(handlers::pipe_databases::rows),
        )
        .route(
            "/api/pipe/databases/{id}/mutations",
            post(handlers::pipe_databases::mutate),
        )
        .route(
            "/api/pipe/database-rabbitmq",
            get(handlers::pipe_database_events::rabbitmq_get),
        )
        .route(
            "/api/pipe/database-rabbitmq/managed",
            get(handlers::pipe_database_events::managed_get)
                .post(handlers::pipe_database_events::managed_create),
        )
        .route(
            "/api/pipe/databases/{id}/triggers",
            get(handlers::pipe_database_events::list),
        )
        .route(
            "/api/pipe/database-triggers/{id}",
            axum::routing::put(handlers::pipe_database_events::pause),
        )
        .route(
            "/api/pipe/database-triggers/{id}/detach",
            post(handlers::pipe_database_events::detach),
        )
        .route(
            "/api/pipe/database-triggers/{id}/failures",
            get(handlers::pipe_database_events::failures),
        )
        .route(
            "/api/pipe/database-triggers/{id}/replay/{event}",
            post(handlers::pipe_database_events::replay),
        )
        .route(
            "/api/pipe/database-triggers/{id}/acknowledge/{event}",
            post(handlers::pipe_database_events::acknowledge),
        )
        .route(
            "/api/pipe/databases/{id}/bindings",
            get(handlers::pipe_database_bindings::list)
                .post(handlers::pipe_database_bindings::create),
        )
        .route(
            "/api/pipe/database-bindings/{id}",
            delete(handlers::pipe_database_bindings::delete),
        )
        .route(
            "/api/pipe/database-maintenance/tools",
            get(handlers::pipe_database_maintenance::capabilities),
        )
        .route(
            "/api/pipe/databases/{id}/jobs",
            get(handlers::pipe_database_maintenance::list),
        )
        .route(
            "/api/pipe/databases/{id}/backups",
            post(handlers::pipe_database_maintenance::backup),
        )
        .route(
            "/api/pipe/databases/{id}/migrations",
            post(handlers::pipe_database_maintenance::migrate),
        )
        .route(
            "/api/pipe/databases/{id}/restore",
            post(handlers::pipe_database_maintenance::restore),
        )
        .route(
            "/api/pipe/database-jobs/{id}/backup",
            get(handlers::pipe_database_maintenance::download)
                .delete(handlers::pipe_database_maintenance::delete_backup),
        )
        .route("/api/pipe/registries", get(handlers::registries::list))
        .route(
            "/api/pipe/registries/{registry}",
            axum::routing::put(handlers::registries::save).delete(handlers::registries::delete),
        )
        .route(
            "/api/pipe/registry-images",
            get(handlers::registries::images),
        )
        .route(
            "/api/pipe/registry-transfers",
            post(handlers::registries::transfer),
        )
        .route(
            "/api/pipe/registry-transfers/{id}",
            get(handlers::registries::job),
        )
        // GET and POST share one path, matching this router's existing shape
        // for "read this resource / start work on it" pairs such as
        // `/api/images/{alias}/install`.
        .route(
            "/api/update",
            get(handlers::update::get_update_check).post(handlers::update::start_update),
        )
        .route(
            "/api/update/progress",
            get(handlers::update::get_update_progress),
        )
        .route(
            "/api/microregistry",
            get(handlers::microregistry::list_microregistry),
        )
        .route(
            "/api/microregistry/register",
            post(handlers::microregistry::start_microregistry_register),
        )
        .route(
            "/api/microregistry/register/{alias}",
            get(handlers::microregistry::get_microregistry_register),
        )
        .route(
            "/api/microregistry/local/{alias}",
            delete(handlers::microregistry::delete_local_registration),
        )
        .route(
            "/api/microregistry/docker-hub",
            get(handlers::microregistry::get_docker_hub_credential)
                .put(handlers::microregistry::put_docker_hub_credential)
                .delete(handlers::microregistry::delete_docker_hub_credential),
        )
        .route("/api/oci/import", post(handlers::oci::start_oci_import))
        .route(
            "/api/oci/import/{alias}",
            get(handlers::oci::get_oci_import),
        )
        .route("/api/images", get(handlers::images::list_images))
        .route(
            "/api/workspace-setups",
            get(crate::workspace_setup::list).post(crate::workspace_setup::create),
        )
        .route(
            "/api/workspace-setups/{id}",
            get(crate::workspace_setup::get).patch(crate::workspace_setup::rename),
        )
        .route(
            "/api/images/{alias}",
            get(handlers::images::list_image_detail).delete(handlers::images::delete_image),
        )
        .route(
            "/api/images/{alias}/kernel",
            axum::routing::put(handlers::images::update_image_kernel),
        )
        .route("/api/kernels", get(handlers::kernels::list_kernels))
        .route(
            "/api/kernels/{version}",
            delete(handlers::kernels::delete_kernel),
        )
        .route(
            "/api/kernels/{version}/install",
            get(handlers::kernels::get_kernel_install)
                .post(handlers::kernels::start_kernel_install)
                .delete(handlers::kernels::cancel_kernel_install),
        )
        .route(
            "/api/images/{alias}/install",
            get(handlers::images::get_image_install).post(handlers::images::start_image_install),
        )
        .route(
            "/api/images/{alias}/package",
            get(handlers::images::get_image_package)
                .post(handlers::images::start_image_package)
                .delete(handlers::images::delete_staged_package),
        )
        .route(
            "/api/images/{alias}/bootstrap",
            post(handlers::bootstrap::start_bootstrap),
        )
        // Before the id-addressed route below only so the two read in the
        // order a reader meets them; axum matches the literal `bootstrap`
        // segment ahead of `{alias}` regardless of registration order, so
        // `GET /api/images/bootstrap` can never be taken for an alias named
        // "bootstrap".
        .route(
            "/api/images/bootstrap",
            get(handlers::bootstrap::get_active_bootstrap),
        )
        .route(
            "/api/images/bootstrap/{bootstrapId}",
            get(handlers::bootstrap::get_bootstrap).delete(handlers::bootstrap::cancel_bootstrap),
        )
        .route("/api/storage", get(handlers::storage::list_storage))
        .route(
            "/api/microblockstorage",
            get(handlers::block_storage::list).post(handlers::block_storage::create),
        )
        .route(
            "/api/microblockstorage/{id}",
            get(handlers::block_storage::get).delete(handlers::block_storage::delete),
        )
        .route(
            "/api/microblockstorage/{id}/attach",
            post(handlers::block_storage::attach),
        )
        .route(
            "/api/microblockstorage/{id}/detach",
            post(handlers::block_storage::detach),
        )
        .route(
            "/api/storage/devices",
            get(handlers::storage::list_storage_devices),
        )
        .route(
            "/api/micro-storages",
            get(handlers::micro_storages::list_micro_storages)
                .post(handlers::micro_storages::create_micro_storage),
        )
        .route(
            "/api/micro-storages/{id}",
            get(handlers::micro_storages::get_micro_storage)
                .delete(handlers::micro_storages::delete_micro_storage),
        )
        .route(
            "/api/queue/engine",
            get(handlers::queues::engine).post(handlers::queues::create_engine),
        )
        .route(
            "/api/queue/engine/start",
            post(handlers::queues::start_engine),
        )
        .route(
            "/api/queue/engine/stop",
            post(handlers::queues::stop_engine),
        )
        .route(
            "/api/queues",
            get(handlers::queues::list).post(handlers::queues::create),
        )
        .route("/api/queues/{id}", delete(handlers::queues::delete))
        .route("/api/queues/{id}/retry", post(handlers::queues::retry))
        .route("/api/queues/{id}/metrics", get(handlers::queues::metrics))
        .route(
            "/api/queues/{id}/connection/{access}",
            post(handlers::queues::reveal),
        )
        .route(
            "/api/pools",
            get(handlers::pools::list_pools).post(handlers::pools::create_pool),
        )
        .route(
            "/api/pools/{id}",
            get(handlers::pools::get_pool)
                .patch(handlers::pools::update_pool)
                .delete(handlers::pools::delete_pool),
        )
        .route(
            "/api/pools/{id}/acquire",
            post(handlers::pools::acquire_pool_lease),
        )
        .route(
            "/api/pools/{id}/leases",
            get(handlers::pools::list_pool_leases),
        )
        .route(
            "/api/pools/{id}/leases/{lease_id}",
            get(handlers::pools::get_pool_lease).delete(handlers::pools::release_pool_lease),
        )
        .route(
            "/api/micro-networks",
            get(handlers::micro_networks::list_micro_networks)
                .post(handlers::micro_networks::create_micro_network),
        )
        .route(
            "/api/micro-networks/{id}",
            get(handlers::micro_networks::get_micro_network)
                .patch(handlers::micro_networks::update_micro_network)
                .delete(handlers::micro_networks::delete_micro_network),
        )
        .route(
            "/api/shells",
            get(handlers::shells::list_shells).post(handlers::shells::create_shell),
        )
        .route(
            "/api/shells/{id}",
            get(handlers::shells::get_shell).delete(handlers::shells::delete_shell),
        )
        .route(
            "/api/shells/{id}/revisions",
            post(handlers::shells::create_shell_revision),
        )
        .route(
            "/api/shells/{id}/revisions/{revision_id}",
            get(handlers::shells::get_shell_revision),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            limits.clone(),
            enforce_limits,
        ));

    // Recovery, tunnel setup and service controls retain the REST protections except
    // the short deadline. Their helper clients have their own bounded waits;
    // dropping setup during engine installation would return an early 504.
    let recovery = Router::new()
        .route("/api/pipe/service", post(handlers::pipe::control))
        .route(
            "/api/pipe/firecrab-tunnels",
            post(handlers::pipe::save_firecrab_tunnel),
        )
        .route(
            "/api/pipe/firecrab-tunnels/{subdomain}",
            delete(handlers::pipe::delete_firecrab_tunnel),
        )
        .route(
            "/api/pipe/firecrab-tunnels/{subdomain}/check",
            post(handlers::pipe::check_firecrab_address),
        )
        .route(
            "/api/pipe/cloudflare/zones",
            post(handlers::cloudflare::zones),
        )
        .route(
            "/api/pipe/cloudflare/connect",
            post(handlers::cloudflare::connect),
        )
        .route(
            "/api/pipe/cloudflare/disconnect",
            post(handlers::cloudflare::disconnect),
        )
        .route(
            "/api/pipe/quick-tunnel",
            post(handlers::pipe::connect_quick_tunnel),
        )
        .route(
            "/api/pipe/quick-tunnels",
            post(handlers::pipe::save_quick_tunnel),
        )
        .route(
            "/api/pipe/quick-tunnels/{id}",
            delete(handlers::pipe::delete_quick_tunnel),
        )
        .route(
            "/api/pipe/quick-tunnels/{id}/service",
            post(handlers::pipe::control_quick_tunnel),
        )
        .route(
            "/api/network/reconcile",
            post(handlers::network::reconcile_network),
        )
        // Gives the guests `timeoutSecs`. Ending a VM by force and cleaning up
        // after it can take a few seconds more.
        .route("/api/host/stop-vms", post(handlers::host_stop::stop_vms))
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            limits.without_deadline(),
            enforce_limits,
        ));

    // A guest gets time to shut itself down, so a stop outlasts the short
    // deadline, and so does a controller's order to stop one. Both keep every
    // other protection of their neighbours.
    let vm_stop = Router::new()
        .route("/api/vms/{id}/stop", post(handlers::vms::stop_vm))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::pool::guard::reject_pool_owned,
        ))
        .merge(crate::cluster::handlers::placement_router())
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: Arc::clone(&limits.permits),
                timeout: Some(Duration::from_secs(60)),
            },
            enforce_limits,
        ));

    // Transfer previews may need multiple provider reads. Keep the normal
    // REST protections and bound all Secrets operations to one minute.
    let secrets = Router::new()
        .route(
            "/api/secrets",
            get(handlers::secrets::list).post(handlers::secrets::create),
        )
        .route(
            "/api/secrets/{id}",
            axum::routing::put(handlers::secrets::update).delete(handlers::secrets::delete),
        )
        .route(
            "/api/secrets/account/preview",
            post(handlers::secrets::account_preview),
        )
        .route("/api/secrets/{id}/reveal", post(handlers::secrets::reveal))
        .route(
            "/api/secrets/connections",
            get(handlers::secrets::connections).post(handlers::secrets::create_connection),
        )
        .route(
            "/api/secrets/connections/{id}",
            axum::routing::put(handlers::secrets::update_connection)
                .delete(handlers::secrets::delete_connection),
        )
        .route(
            "/api/secrets/connections/{id}/preview",
            post(handlers::secrets::preview),
        )
        .route(
            "/api/secrets/plans/{id}/apply",
            post(handlers::secrets::apply),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: Arc::clone(&limits.permits),
                timeout: Some(Duration::from_secs(60)),
            },
            enforce_limits,
        ))
        .layer(middleware::from_fn(handlers::secrets::no_store));

    // Model verification and explicit guest recovery need longer bounded HTTP waits.
    let sandbox = Router::new()
        .route(
            "/api/ai-sandbox/tunnels",
            get(handlers::sandbox_tunnels::inventory),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}/retarget",
            post(handlers::sandbox_tunnels::retarget),
        )
        .merge(handlers::sandbox_environments::routes())
        .merge(handlers::sandbox_guest::routes())
        .route(
            "/api/ai-sandbox/tunnel-addresses",
            get(handlers::sandbox_tunnels::addresses),
        )
        .route(
            "/api/ai-sandbox/projects/{project}/tunnels",
            get(handlers::sandbox_tunnels::list),
        )
        .route(
            "/api/ai-sandbox/projects/{project}/tunnels/{id}",
            axum::routing::put(handlers::sandbox_tunnels::save),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}",
            get(handlers::sandbox_tunnels::get).delete(handlers::sandbox_tunnels::delete),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}/publish",
            post(handlers::sandbox_tunnels::publish),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}/reconcile",
            post(handlers::sandbox_tunnels::reconcile),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}/stop",
            post(handlers::sandbox_tunnels::stop),
        )
        .route(
            "/api/ai-sandbox/tunnels/{id}/verify",
            post(handlers::sandbox_tunnels::verify),
        )
        .route(
            "/api/ai-sandbox/access/{principal}",
            get(handlers::ai_sandbox::get_access)
                .put(handlers::ai_sandbox::set_access)
                .delete(handlers::ai_sandbox::revoke_access),
        )
        .route(
            "/api/ai-sandbox/projects",
            get(handlers::ai_sandbox::projects),
        )
        .route(
            "/api/ai-sandbox/projects/{id}",
            get(handlers::ai_sandbox::get_project)
                .put(handlers::ai_sandbox::save_project)
                .delete(handlers::ai_sandbox::delete_project),
        )
        .route(
            "/api/ai-sandbox/connections/{id}/models",
            get(handlers::ai_sandbox::models),
        )
        .route(
            "/api/ai-sandbox/connections/{id}/verify",
            post(handlers::ai_sandbox::verify_model),
        )
        .route(
            "/api/ai-sandbox/projects/{project}/tasks",
            get(handlers::ai_sandbox::tasks),
        )
        .route(
            "/api/ai-sandbox/projects/{project}/tasks/{id}",
            axum::routing::put(handlers::ai_sandbox::create_task),
        )
        .route(
            "/api/ai-sandbox/tasks/{id}",
            get(handlers::ai_sandbox::get_task),
        )
        .route(
            "/api/ai-sandbox/tasks/{id}/cancel",
            post(handlers::ai_sandbox::cancel_task),
        )
        .route(
            "/api/ai-sandbox/tasks/{id}/reconcile",
            post(handlers::ai_sandbox::reconcile_task),
        )
        .route(
            "/api/ai-sandbox/tasks/{id}/apply",
            post(handlers::ai_sandbox::apply_task),
        )
        .route(
            "/api/ai-sandbox/tasks/{id}/artifacts/{artifact}",
            get(handlers::ai_sandbox::get_artifact),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: limits.permits.clone(),
                timeout: Some(Duration::from_secs(180)),
            },
            enforce_limits,
        ))
        .layer(middleware::from_fn(handlers::secrets::no_store));

    // Registry authentication and manifest GETs retain their bounded inspection deadline.
    let inspection = Router::new()
        .route(
            "/api/pipe/database-rabbitmq",
            axum::routing::put(handlers::pipe_database_events::rabbitmq_save),
        )
        .route(
            "/api/pipe/databases/{id}/triggers",
            post(handlers::pipe_database_events::create),
        )
        .route(
            "/api/pipe/database-triggers/{id}",
            delete(handlers::pipe_database_events::delete),
        )
        .route(
            "/api/pipe/ai/connections/{id}/login",
            post(handlers::pipe_ai::login_start)
                .layer(middleware::from_fn(handlers::secrets::no_store)),
        )
        .route(
            "/api/pipe/ai/logins/{id}",
            get(handlers::pipe_ai::login_status)
                .delete(handlers::pipe_ai::login_cancel)
                .layer(middleware::from_fn(handlers::secrets::no_store)),
        )
        .route("/auth/callback", get(handlers::pipe_ai::login_callback))
        .route(
            "/api/pipe/ai/connections",
            get(handlers::pipe_ai::list).layer(middleware::from_fn(handlers::secrets::no_store)),
        )
        .route(
            "/api/pipe/ai/connections/{id}",
            axum::routing::put(handlers::pipe_ai::save)
                .delete(handlers::pipe_ai::disconnect)
                .layer(middleware::from_fn(handlers::secrets::no_store)),
        )
        .route(
            "/api/pipe/ai/connections/{id}/verify",
            post(handlers::pipe_ai::verify),
        )
        .route(
            "/api/pipe/ai/projects/{id}/model",
            get(handlers::pipe_ai::get_default).put(handlers::pipe_ai::set_default),
        )
        .route("/api/pipe/ai/responses", post(handlers::pipe_ai::respond))
        .route("/api/oci/inspect", get(handlers::oci::inspect_oci_image))
        .route(
            "/api/pipe/registries/{registry}/repositories",
            get(handlers::registries::repositories),
        )
        .route("/api/pipe/registry-tags", get(handlers::registries::tags))
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: limits.permits.clone(),
                timeout: Some(Duration::from_secs(60)),
            },
            enforce_limits,
        ));

    let observability = Router::new()
        .route(
            "/api/micro-services/{id}/observability",
            get(crate::service_observation::get),
        )
        .route(
            "/api/micro-services/{id}/observability/otlp",
            axum::routing::put(crate::service_observation::configure),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            limits.clone(),
            enforce_limits,
        ))
        .layer(middleware::from_fn(handlers::secrets::no_store));
    let ci_tokens = Router::new()
        .route(
            "/api/micro-services/{id}/deploy-tokens",
            get(crate::ci_deploy::list_tokens).post(crate::ci_deploy::create_token),
        )
        .route(
            "/api/micro-services/{id}/deploy-tokens/{token}",
            delete(crate::ci_deploy::revoke_token),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            limits.clone(),
            enforce_limits,
        ))
        .layer(middleware::from_fn(handlers::secrets::no_store));
    let console = Router::new().route("/ws/vms/{id}/console", get(handlers::console::console_ws));
    // Object bodies stream with their own 512 MiB limit and upstream deadline.
    let storage_transfers = Router::new()
        .route(
            "/api/pipe/storage/{id}/object",
            get(handlers::pipe_storage::download)
                .put(handlers::pipe_storage::upload)
                .delete(handlers::pipe_storage::delete_object),
        )
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(
            crate::pipe_storage::MAX_OBJECT_BYTES as usize,
        ))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: limits.permits.clone(),
                timeout: Some(crate::pipe_storage::TRANSFER_TIMEOUT),
            },
            enforce_limits,
        ));

    let cluster = crate::cluster::handlers::router()
        .layer(cors.clone())
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BODY))
        .layer(middleware::from_fn_with_state(
            limits.clone(),
            enforce_limits,
        ));
    let app = rest
        .merge(ci_tokens)
        .merge(observability)
        .merge(cluster)
        .merge(sandbox)
        .merge(recovery)
        .merge(vm_stop)
        .merge(inspection)
        .merge(secrets)
        .merge(console)
        .merge(storage_transfers)
        // Unknown paths under the API/WebSocket prefixes answer with the JSON
        // error envelope even when the dashboard is served below, so a typo in
        // a client's URL never comes back as an HTML page.
        .route("/api/{*rest}", any(not_found))
        .route("/ws/{*rest}", any(not_found))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            crate::cluster::protect_vm,
        ))
        .with_state(state.clone());

    let app = match &config.static_root {
        // Anything else is the dashboard: a real file if it exists, otherwise
        // index.html, because the router's routes only exist in the browser
        // (a reload on /vms/<id> must not 404).
        Some(root) => app.fallback_service(
            ServeDir::new(root)
                .precompressed_br()
                .precompressed_gzip()
                .fallback(
                    ServeFile::new(root.join("index.html"))
                        .precompressed_br()
                        .precompressed_gzip(),
                ),
        ),
        None => app.fallback(not_found),
    };

    app.layer(middleware::from_fn_with_state(
        state.clone(),
        crate::ai_sandbox::access::restrict_delegates,
    ))
    .layer(middleware::from_fn_with_state(policy, enforce_origin))
    .layer(middleware::from_fn(frame_same_origin))
    .layer(middleware::from_fn(assign_request_id))
}

/// Other sites must not frame the dashboard or its API responses.
async fn frame_same_origin(request: Request, next: Next) -> Response {
    let mut response = next.run(request).await;
    response.headers_mut().insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("SAMEORIGIN"),
    );
    response
}

/// Dedicated bearer-only data-plane entry. Operator and dashboard routes never join this router.
pub(crate) fn ci_deploy_router(state: AppState) -> Router {
    Router::new()
        .route(
            "/api/ci/services/{id}/deployments",
            get(crate::ci_deploy::service_status).post(crate::ci_deploy::submit),
        )
        .route(
            "/api/ci/services/{id}/deployments/{operation}",
            get(crate::ci_deploy::operation_status),
        )
        .fallback(not_found)
        .with_state(state)
        .layer(DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(
            RequestLimits {
                permits: Arc::new(Semaphore::new(16)),
                timeout: Some(Duration::from_secs(10)),
            },
            enforce_limits,
        ))
        .layer(middleware::from_fn(handlers::secrets::no_store))
        .layer(middleware::from_fn(assign_request_id))
}

async fn assign_request_id(mut request: Request, next: Next) -> Response {
    let request_id = RequestId(Uuid::new_v4());
    request.extensions_mut().insert(request_id);
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let started = std::time::Instant::now();

    let mut response = next.run(request).await;

    if let Ok(value) = HeaderValue::from_str(&request_id.0.to_string()) {
        response.headers_mut().insert(X_REQUEST_ID, value);
    }
    tracing::info!(
        request_id = %request_id.0,
        %method,
        path,
        status = response.status().as_u16(),
        elapsed_ms = started.elapsed().as_millis() as u64,
        "request"
    );
    response
}

/// Whether `origin` names the very address this request was sent to.
///
/// Browsers attach `Origin` to same-origin state-changing requests as well, so
/// once the dashboard is served by this API (`static_root`) every POST/DELETE it
/// makes carries one. Requiring that address to be listed would be a trap: it is
/// whatever the operator typed — `localhost`, a LAN IP, a proxy's hostname — and
/// getting it wrong turns every action in the UI into a `403` while GETs keep
/// working. A request whose `Origin` equals its own authority cannot have been
/// sent by another site, which is exactly what this check is defending against.
fn is_same_origin(origin: &HeaderValue, request: &Request) -> bool {
    let Ok(origin) = origin.to_str() else {
        return false;
    };
    // HTTP/2 carries the authority in the URI; HTTP/1.1 in the Host header.
    let authority = request
        .uri()
        .authority()
        .map(|value| value.as_str())
        .or_else(|| {
            request
                .headers()
                .get(header::HOST)
                .and_then(|host| host.to_str().ok())
        });
    let Some((scheme, host)) = origin.split_once("://") else {
        // `null` (sandboxed frame, data: URL) and anything else without a
        // scheme is not this API's own page.
        return false;
    };
    // The scheme must be a web one: `chrome-extension://localhost:3000` parses
    // to the same authority as the dashboard, and an extension's page is not
    // it. http and https are both accepted for one authority on purpose — a
    // TLS-terminating proxy forwards `https://name` to this plaintext port, and
    // an attacker who could serve https on the very address the operator
    // reached would already own the connection.
    matches!(scheme, "http" | "https") && authority.is_some_and(|authority| host == authority)
}

async fn enforce_origin(
    State(policy): State<HttpPolicy>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let id = request_id(&request);
    if let Some(origin) = request.headers().get(header::ORIGIN)
        && !policy.allowed_origins.contains(origin)
        && !is_same_origin(origin, &request)
    {
        return Err(AppError::forbidden_origin(id));
    }
    Ok(next.run(request).await)
}

async fn enforce_limits(
    State(limits): State<RequestLimits>,
    request: Request,
    next: Next,
) -> Result<Response, AppError> {
    let id = request_id(&request);
    let _permit = limits
        .permits
        .clone()
        .try_acquire_owned()
        .map_err(|_| AppError::too_many_requests(id))?;

    let Some(timeout) = limits.timeout else {
        return Ok(next.run(request).await);
    };
    tokio::time::timeout(timeout, next.run(request))
        .await
        .map_err(|_| AppError::gateway_timeout(id))
}

async fn not_found(Extension(id): Extension<RequestId>) -> Response {
    AppError::not_found(id.0).into_response()
}

pub fn request_id(request: &Request) -> Uuid {
    request
        .extensions()
        .get::<RequestId>()
        .map_or_else(Uuid::new_v4, |id| id.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_are_loopback_only() {
        let config = HttpConfig::from_values("127.0.0.1:3000", "http://localhost:8080").unwrap();
        assert!(config.bind_addr.ip().is_loopback());
    }

    #[test]
    fn bind_addr_defaults_when_unset() {
        assert_eq!(bind_addr_or_default(None), "127.0.0.1:5523");
    }

    #[test]
    fn bind_addr_honors_override() {
        assert_eq!(
            bind_addr_or_default(Some("0.0.0.0:9999".to_owned())),
            "0.0.0.0:9999"
        );
    }

    #[test]
    fn a_static_root_without_an_index_is_treated_as_absent() {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().to_owned();
        assert_eq!(resolve_static_root(None), None);
        assert_eq!(
            resolve_static_root(Some(root.display().to_string())),
            None,
            "an unbuilt dist/ must not take over the router's fallback"
        );

        std::fs::write(root.join("index.html"), "<!doctype html>").unwrap();
        assert_eq!(
            resolve_static_root(Some(root.display().to_string())),
            Some(root)
        );
    }

    async fn test_state(root: &std::path::Path) -> AppState {
        let templates = crate::templates::TemplateRegistry::from_specs(root, std::iter::empty())
            .expect("empty template spec list should always verify");
        AppState::with_db_file(templates, root.join("state.db"))
            .await
            .expect("fresh temp db should open cleanly")
    }

    async fn get(app: &Router, path: &str) -> (axum::http::StatusCode, String) {
        use tower::ServiceExt;
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn dashboard_responses_refuse_cross_origin_framing() {
        use tower::ServiceExt;
        let directory = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let app = build_router(test_state(directory.path()).await, &config);
        for path in ["/api/vms", "/api/does-not-exist"] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri(path)
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.headers().get(header::X_FRAME_OPTIONS),
                Some(&HeaderValue::from_static("SAMEORIGIN")),
                "{path}"
            );
        }
    }

    #[tokio::test]
    async fn slow_registry_inspection_keeps_the_shared_concurrency_limit() {
        use axum::http::StatusCode;
        let received = Arc::new(tokio::sync::Notify::new());
        let notify = received.clone();
        let registry = Router::new().route(
            "/v2/team/app/manifests/v1",
            axum::routing::get(move || {
                let notify = notify.clone();
                async move {
                    notify.notify_one();
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    StatusCode::INTERNAL_SERVER_ERROR
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let registry_task = tokio::spawn(async move {
            axum::serve(listener, registry).await.unwrap();
        });
        let directory = tempfile::tempdir().unwrap();
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(10);
        config.max_concurrent_requests = 1;
        let app = build_router(test_state(directory.path()).await, &config);
        let inspecting = app.clone();
        let inspection = tokio::spawn(async move {
            get(
                &inspecting,
                &format!("/api/oci/inspect?reference={address}/team/app:v1"),
            )
            .await
        });
        received.notified().await;
        assert_eq!(get(&app, "/api/vms").await.0, StatusCode::TOO_MANY_REQUESTS);
        let (status, body) = inspection.await.unwrap();
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert!(body.contains("500"), "{body}");
        assert_eq!(get(&app, "/api/vms").await.0, StatusCode::OK);
        registry_task.abort();
    }

    #[tokio::test]
    async fn the_stop_route_outlives_the_normal_request_deadline() {
        use crate::firecracker::test_support::{SERVE_LOOP, fake_firecracker, short_tempdir};
        use crate::handlers::vms::{self, test_support};
        use tower::ServiceExt;

        let directory = short_tempdir();
        let binary = fake_firecracker(directory.path(), SERVE_LOOP);
        let state = test_support::test_state_with_binary(directory.path(), binary).await;
        let state = test_support::asking_guests(state, Duration::from_millis(500));
        let vm = test_support::record("slow-stop", Uuid::new_v4());
        test_support::seed_vm(&state, &vm);
        let _started = vms::start_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            axum::extract::Path(vm.id.to_string()),
        )
        .await
        .unwrap();
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(100);

        let response = build_router(state, &config)
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/vms/{}/stop", vm.id))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), axum::http::StatusCode::OK);
    }

    /// A controller's stop waits for the guest, like the stop route.
    #[tokio::test]
    async fn a_worker_placement_outlives_the_normal_request_deadline() {
        use axum::http::StatusCode;
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(100);
        let app = build_router(test_state(directory.path()).await, &config);
        let path = format!("/api/cluster/worker/placements/{}", Uuid::new_v4());
        // The handler starts after the whole body arrived.
        let slow_body = futures_util::stream::once(async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            Ok::<_, std::io::Error>("{}")
        });

        let response = app
            .clone()
            .oneshot(
                Request::put(&path)
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(axum::body::Body::from_stream(slow_body))
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
        // The read of the same path is still served, and refuses strangers.
        assert_eq!(get(&app, &path).await.0, StatusCode::FORBIDDEN);
    }

    #[tokio::test]
    async fn the_stop_route_still_refuses_pool_members() {
        use crate::handlers::vms::test_support;
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let state = test_support::test_state(directory.path()).await;
        let mut vm = test_support::record("pooled", Uuid::new_v4());
        vm.purpose = crate::model::VmPurpose::Pool;
        vm.state = firecrab_api_types::VmState::Running;
        test_support::seed_vm(&state, &vm);
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();

        let response = build_router(state, &config)
            .oneshot(
                Request::builder()
                    .method(Method::POST)
                    .uri(format!("/api/vms/{}/stop", vm.id))
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(response.status(), axum::http::StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        assert!(String::from_utf8_lossy(&body).contains("pool_owned"));
    }

    #[tokio::test]
    async fn regular_rest_requests_still_time_out() {
        let app = Router::new()
            .route(
                "/slow",
                axum::routing::get(|| async {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    "done"
                }),
            )
            .layer(middleware::from_fn_with_state(
                RequestLimits {
                    permits: Arc::new(Semaphore::new(1)),
                    timeout: Some(Duration::from_millis(10)),
                },
                enforce_limits,
            ));
        assert_eq!(
            get(&app, "/slow").await.0,
            axum::http::StatusCode::GATEWAY_TIMEOUT
        );
    }

    #[tokio::test]
    async fn a_mutation_from_the_dashboards_own_origin_is_not_forbidden() {
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        // The installed shape: dashboard served from this API, so nothing is
        // listed as a cross-origin caller.
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let app = build_router(test_state(directory.path()).await, &config);

        let post = |origin: &'static str| {
            let app = app.clone();
            async move {
                let response = app
                    .oneshot(
                        Request::builder()
                            .method(Method::POST)
                            .uri("/api/vms")
                            .header(header::HOST, "localhost:3000")
                            .header(header::ORIGIN, origin)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(axum::body::Body::from("{}"))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                response.status()
            }
        };

        // Same origin: reaches the handler (and fails validation there, which is
        // the point — it is not turned away at the door).
        assert_eq!(
            post("http://localhost:3000").await,
            axum::http::StatusCode::BAD_REQUEST
        );
        // A TLS-terminating proxy in front of this port sends the same
        // authority with an https scheme; that is still this dashboard.
        assert_eq!(
            post("https://localhost:3000").await,
            axum::http::StatusCode::BAD_REQUEST
        );

        for refused in [
            // Another site posting to this host.
            "http://evil.example",
            // Right authority, but an extension's page is not the dashboard.
            "chrome-extension://localhost:3000",
            // A sandboxed frame or a data: URL.
            "null",
            // Another port on the same host is a different origin.
            "http://localhost:8081",
        ] {
            assert_eq!(
                post(refused).await,
                axum::http::StatusCode::FORBIDDEN,
                "{refused} must not pass as the dashboard's own origin"
            );
        }
    }

    /// #291: a pool member is only reachable through its lease. Reads,
    /// console, and SSH keep working; nothing may start, stop, edit, or
    /// delete it behind the pool's back.
    #[tokio::test]
    async fn mutating_routes_refuse_a_pool_owned_vm_but_reads_still_work() {
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let state = test_state(directory.path()).await;
        let mut vm = crate::handlers::vms::test_support::record("pool-ci-1", uuid::Uuid::new_v4());
        vm.purpose = crate::model::VmPurpose::Pool;
        state.store.insert(&vm).unwrap();
        state.vms.lock().unwrap().insert(vm.id, vm.clone());
        let app = build_router(state, &config);

        for (method, path) in [
            (Method::PUT, format!("/api/vms/{}", vm.id)),
            (Method::DELETE, format!("/api/vms/{}", vm.id)),
            (Method::POST, format!("/api/vms/{}/start", vm.id)),
            (Method::POST, format!("/api/vms/{}/stop", vm.id)),
            (Method::POST, format!("/api/vms/{}/pause", vm.id)),
            (Method::POST, format!("/api/vms/{}/resume", vm.id)),
            (Method::PUT, format!("/api/vms/{}/storage", vm.id)),
            (Method::PUT, format!("/api/vms/{}/shells", vm.id)),
            (Method::PUT, format!("/api/vms/{}/port-forwards", vm.id)),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(method.clone())
                        .uri(&path)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from("{}"))
                        .unwrap(),
                )
                .await
                .unwrap();
            let status = response.status();
            let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
                .await
                .unwrap();
            assert_eq!(status, axum::http::StatusCode::CONFLICT, "{method} {path}");
            assert!(
                String::from_utf8_lossy(&body).contains("pool_owned"),
                "{method} {path}: {}",
                String::from_utf8_lossy(&body)
            );
        }

        let (status, body) = get(&app, &format!("/api/vms/{}", vm.id)).await;
        assert_eq!(status, axum::http::StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn quick_tunnel_rejects_invalid_or_credential_bearing_requests_before_helper_calls() {
        use serde_json::json;
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let mut state = test_state(directory.path()).await;
        state.network = crate::network::NetworkClient::with_socket_path(
            directory.path().join("unused-helper.sock"),
        );
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let app = build_router(state, &config);
        let valid = json!({"config":{"routes":[],"quickTunnel":{"upstreams":["172.30.1.2:80"]}}});
        let mut both = valid.clone();
        both["config"]["tunnel"] = json!({"id":"11111111-1111-4111-8111-111111111111","credentialsFile":"credentials.json"});
        let mut oversized = valid.clone();
        oversized["config"]["routes"] =
            json!([{"host":"x".repeat(48 * 1024),"upstreams":["172.30.1.2:80"]}]);
        let mut credentials = valid.clone();
        credentials["apiToken"] = json!("not-required");
        for (body, status) in [
            (
                json!({"config":{"routes":[]}}),
                axum::http::StatusCode::BAD_REQUEST,
            ),
            (
                json!({"config":{"routes":[],"quickTunnel":{"upstreams":[]}}}),
                axum::http::StatusCode::BAD_REQUEST,
            ),
            (both, axum::http::StatusCode::BAD_REQUEST),
            (oversized, axum::http::StatusCode::BAD_REQUEST),
            (credentials, axum::http::StatusCode::UNPROCESSABLE_ENTITY),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/pipe/quick-tunnel")
                        .header(header::HOST, "localhost:3000")
                        .header(header::ORIGIN, "http://localhost:3000")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from(serde_json::to_vec(&body).unwrap()))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), status);
        }
    }

    #[tokio::test]
    async fn quick_tunnel_keeps_origin_protection_and_waits_past_the_short_rest_deadline() {
        use firecrab_helper_protocol::framing::{read_frame, write_frame};
        use firecrab_helper_protocol::network::{
            NetworkRequest, NetworkRequestEnvelope, NetworkResponseEnvelope,
        };
        use firecrab_helper_protocol::pipe::{
            Operation, QuickConnectRequest, QuickTunnelStatus, Snapshot,
        };
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("quick-helper.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let request: QuickConnectRequest = serde_json::from_value(serde_json::json!({
            "config": { "routes": [], "quickTunnel": { "upstreams": ["172.30.1.2:80"] } }
        }))
        .unwrap();
        let expected_request = request.clone();
        let snapshot = Snapshot {
            ingress_graceful_drain: false,
            ingress_workers: None,
            firecrab_tunnels: Vec::new(),
            config: Some(request.config.clone()),
            units: Vec::new(),
            nginx_available: true,
            cloudflared_available: true,
            quick_tunnel: Some(QuickTunnelStatus {
                public_url: Some("https://example.trycloudflare.com".into()),
            }),
            quick_tunnels: Vec::new(),
        };
        let helper_snapshot = snapshot.clone();
        let helper = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let envelope: NetworkRequestEnvelope = read_frame(&mut stream).await.unwrap();
            assert_eq!(
                envelope.request,
                NetworkRequest::Pipe {
                    request: Operation::ConnectQuickTunnel {
                        request: expected_request
                    }
                }
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
            write_frame(
                &mut stream,
                &NetworkResponseEnvelope {
                    version: firecrab_helper_protocol::PROTOCOL_VERSION,
                    request_id: envelope.request_id,
                    result: Ok(()),
                    pipe: Some(helper_snapshot),
                },
            )
            .await
            .unwrap();
        });
        let mut state = test_state(directory.path()).await;
        state.network = crate::network::NetworkClient::with_socket_path(socket);
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(10);
        let app = build_router(state, &config);
        for (origin, expected_status) in [
            (
                "http://untrusted.invalid",
                axum::http::StatusCode::FORBIDDEN,
            ),
            ("http://localhost:3000", axum::http::StatusCode::OK),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/pipe/quick-tunnel")
                        .header(header::HOST, "localhost:3000")
                        .header(header::ORIGIN, origin)
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from(
                            serde_json::to_vec(&request).unwrap(),
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), expected_status);
            if expected_status == axum::http::StatusCode::OK {
                let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
                    .await
                    .unwrap();
                assert_eq!(
                    serde_json::from_slice::<Snapshot>(&bytes).unwrap(),
                    snapshot
                );
            }
        }
        helper.await.unwrap();
    }

    #[tokio::test]
    async fn pipe_service_rejects_unknown_services_actions_and_fields() {
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let mut state = test_state(directory.path()).await;
        state.network = crate::network::NetworkClient::with_socket_path(
            directory.path().join("unused-helper.sock"),
        );
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let app = build_router(state, &config);
        for body in [
            r#"{"service":"firecrab-api.service","action":"stop"}"#,
            r#"{"service":"ingress","action":"reload"}"#,
            r#"{"service":"tunnel","action":"stop","unit":"sshd.service"}"#,
            r#"{"service":"ingress"}"#,
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method(Method::POST)
                        .uri("/api/pipe/service")
                        .header(header::HOST, "localhost:3000")
                        .header(header::ORIGIN, "http://localhost:3000")
                        .header(header::CONTENT_TYPE, "application/json")
                        .body(axum::body::Body::from(body))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                axum::http::StatusCode::UNPROCESSABLE_ENTITY,
                "{body}"
            );
        }
    }

    #[tokio::test]
    async fn pipe_service_preserves_origin_checks_and_outlasts_the_rest_deadline() {
        use firecrab_helper_protocol::framing::{read_frame, write_frame};
        use firecrab_helper_protocol::network::{
            NetworkRequest, NetworkRequestEnvelope, NetworkResponseEnvelope,
        };
        use firecrab_helper_protocol::pipe::{
            Operation, Service, ServiceAction, ServiceRequest, Snapshot,
        };
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("pipe-helper.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let requests = [Service::Ingress, Service::Tunnel]
            .into_iter()
            .flat_map(|service| {
                [
                    ServiceAction::Start,
                    ServiceAction::Stop,
                    ServiceAction::Restart,
                ]
                .into_iter()
                .map(move |action| ServiceRequest { service, action })
            })
            .collect::<Vec<_>>();
        let expected_requests = requests.clone();
        let snapshot = Snapshot {
            ingress_graceful_drain: false,
            ingress_workers: None,
            firecrab_tunnels: Vec::new(),
            config: None,
            units: Vec::new(),
            nginx_available: true,
            cloudflared_available: false,
            quick_tunnel: None,
            quick_tunnels: Vec::new(),
        };
        let helper_snapshot = snapshot.clone();
        let helper = tokio::spawn(async move {
            for request in expected_requests {
                let (mut stream, _) = listener.accept().await.unwrap();
                let envelope: NetworkRequestEnvelope = read_frame(&mut stream).await.unwrap();
                assert_eq!(
                    envelope.request,
                    NetworkRequest::Pipe {
                        request: Operation::Control { request }
                    }
                );
                tokio::time::sleep(Duration::from_millis(50)).await;
                write_frame(
                    &mut stream,
                    &NetworkResponseEnvelope {
                        version: firecrab_helper_protocol::PROTOCOL_VERSION,
                        request_id: envelope.request_id,
                        result: Ok(()),
                        pipe: Some(helper_snapshot.clone()),
                    },
                )
                .await
                .unwrap();
            }
        });
        let mut state = test_state(directory.path()).await;
        state.network = crate::network::NetworkClient::with_socket_path(socket);
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(10);
        let app = build_router(state, &config);
        for (origin, expected_status) in [
            (
                "http://untrusted.invalid",
                axum::http::StatusCode::FORBIDDEN,
            ),
            ("http://localhost:3000", axum::http::StatusCode::OK),
        ] {
            for request in &requests {
                let response = app
                    .clone()
                    .oneshot(
                        Request::builder()
                            .method(Method::POST)
                            .uri("/api/pipe/service")
                            .header(header::HOST, "localhost:3000")
                            .header(header::ORIGIN, origin)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(axum::body::Body::from(serde_json::to_vec(request).unwrap()))
                            .unwrap(),
                    )
                    .await
                    .unwrap();
                assert_eq!(response.status(), expected_status);
                if expected_status == axum::http::StatusCode::OK {
                    let body = axum::body::to_bytes(response.into_body(), 64 * 1024)
                        .await
                        .unwrap();
                    assert_eq!(serde_json::from_slice::<Snapshot>(&body).unwrap(), snapshot);
                }
            }
        }
        tokio::time::timeout(Duration::from_secs(1), helper)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn without_a_static_root_every_unknown_path_is_a_json_404() {
        let directory = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        let app = build_router(test_state(directory.path()).await, &config);

        for path in ["/", "/api/nope", "/dashboard"] {
            let (status, body) = get(&app, path).await;
            assert_eq!(status, axum::http::StatusCode::NOT_FOUND, "{path}");
            assert!(
                body.contains("\"error\""),
                "{path} should answer JSON: {body}"
            );
        }
    }

    #[tokio::test]
    async fn with_a_static_root_the_dashboard_is_served_but_api_paths_still_answer_json() {
        use tower::ServiceExt;
        let directory = tempfile::tempdir().unwrap();
        let assets = directory.path().join("dist");
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(
            assets.join("index.html"),
            "<!doctype html><title>fc</title>",
        )
        .unwrap();
        std::fs::write(assets.join("app.js"), "console.log(1)").unwrap();
        let wasm = b"\0asm\x01\0\0\0";
        std::fs::write(assets.join("dashboard.wasm"), wasm).unwrap();
        std::fs::write(assets.join("dashboard.wasm.br"), b"brotli representation").unwrap();
        std::fs::write(assets.join("dashboard.wasm.gz"), b"gzip representation").unwrap();

        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.static_root = Some(assets);
        let app = build_router(test_state(directory.path()).await, &config);

        let (status, body) = get(&app, "/").await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert!(body.contains("<title>fc</title>"), "{body}");

        let (status, body) = get(&app, "/app.js").await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert_eq!(body, "console.log(1)");

        // Streaming WebAssembly compilation requires this exact MIME type.
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/dashboard.wasm")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), axum::http::StatusCode::OK);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/wasm");
        let bytes = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        assert_eq!(bytes.as_ref(), wasm);

        for (accepted, encoding, expected) in [
            ("br, gzip", Some("br"), b"brotli representation".as_slice()),
            ("gzip", Some("gzip"), b"gzip representation".as_slice()),
            ("br;q=0, gzip;q=0", None, wasm.as_slice()),
            (
                "br;q=0.5, gzip;q=1",
                Some("gzip"),
                b"gzip representation".as_slice(),
            ),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .uri("/dashboard.wasm")
                        .header(header::ACCEPT_ENCODING, accepted)
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), axum::http::StatusCode::OK);
            assert_eq!(response.headers()[header::CONTENT_TYPE], "application/wasm");
            assert_eq!(
                response
                    .headers()
                    .get(header::CONTENT_ENCODING)
                    .map(|v| v.to_str().unwrap()),
                encoding
            );
            assert_eq!(response.headers()[header::VARY], "accept-encoding");
            assert_eq!(
                response.headers()[header::CONTENT_LENGTH].to_str().unwrap(),
                expected.len().to_string()
            );
            let bytes = axum::body::to_bytes(response.into_body(), 1024)
                .await
                .unwrap();
            assert_eq!(bytes.as_ref(), expected);
        }

        // A client-side route the browser reloads on: no such file, so the
        // SPA entry point answers instead of a 404.
        let (status, body) = get(&app, "/vms/42").await;
        assert_eq!(status, axum::http::StatusCode::OK);
        assert!(body.contains("<title>fc</title>"), "{body}");

        // ... but a mistyped API path must not come back as HTML.
        for path in ["/api/nope", "/ws/nope"] {
            let (status, body) = get(&app, path).await;
            assert_eq!(status, axum::http::StatusCode::NOT_FOUND, "{path}");
            assert!(
                body.contains("\"error\""),
                "{path} should answer JSON: {body}"
            );
        }
    }

    fn send(
        app: &Router,
        method: Method,
        path: &'static str,
    ) -> tokio::task::JoinHandle<axum::http::StatusCode> {
        use tower::ServiceExt;
        let app = app.clone();
        tokio::spawn(async move {
            app.oneshot(
                Request::builder()
                    .method(method)
                    .uri(path)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap()
            .status()
        })
    }

    #[tokio::test]
    async fn network_recovery_outlasts_the_rest_deadline_that_still_bounds_other_routes() {
        use axum::http::StatusCode;

        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("recording-helper.sock");
        let (_helper, calls) = crate::network::test_support::spawn_recording_helper(&socket, None);
        let mut state = test_state(directory.path()).await;
        state.network = crate::network::NetworkClient::with_socket_path(socket);
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.request_timeout = Duration::from_millis(100);
        let app = build_router(state.clone(), &config);

        // Each request first waits on a lock held past the deadline: recovery
        // queues behind VM start/stop on `network_mutations`, and the update
        // check serializes on its own cache.
        let network_lock = state.network_mutations.lock().await;
        let _update_lock = state.update_check.lock().await;
        let recovery = send(&app, Method::POST, "/api/network/reconcile");
        let update = send(&app, Method::GET, "/api/update");

        assert_eq!(
            update.await.unwrap(),
            StatusCode::GATEWAY_TIMEOUT,
            "an ordinary REST route is cut off at the deadline"
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
        drop(network_lock);

        assert_eq!(
            recovery.await.unwrap(),
            StatusCode::NO_CONTENT,
            "recovery must answer its documented result, not a 504"
        );
        assert!(calls.lock().unwrap().contains(&"ensure_firewall"));
    }

    #[tokio::test]
    async fn network_recovery_still_counts_against_the_concurrency_limit() {
        let directory = tempfile::tempdir().unwrap();
        let state = test_state(directory.path()).await;
        let mut config = HttpConfig::from_values("127.0.0.1:3000", "").unwrap();
        config.max_concurrent_requests = 1;
        let app = build_router(state.clone(), &config);

        // The first recovery takes the only permit and parks on the lock.
        let _network_lock = state.network_mutations.lock().await;
        let _first = send(&app, Method::POST, "/api/network/reconcile");
        tokio::time::sleep(Duration::from_millis(50)).await;

        assert_eq!(
            send(&app, Method::POST, "/api/network/reconcile")
                .await
                .unwrap(),
            axum::http::StatusCode::TOO_MANY_REQUESTS
        );
    }

    #[tokio::test]
    async fn network_recovery_keeps_the_rest_routes_cors_policy() {
        use tower::ServiceExt;

        let directory = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "http://localhost:8080").unwrap();
        let app = build_router(test_state(directory.path()).await, &config);

        let preflight = app
            .oneshot(
                Request::builder()
                    .method(Method::OPTIONS)
                    .uri("/api/network/reconcile")
                    .header(header::ORIGIN, "http://localhost:8080")
                    .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();

        assert_eq!(
            preflight.headers().get(header::ACCESS_CONTROL_ALLOW_ORIGIN),
            Some(&HeaderValue::from_static("http://localhost:8080"))
        );
    }
    #[tokio::test]
    async fn registry_deletion_is_idempotent_for_harbor_hosts_and_rejects_invalid_hosts() {
        use axum::http::StatusCode;
        use tower::ServiceExt;
        let dir = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "http://localhost:8080").unwrap();
        let app = build_router(test_state(dir.path()).await, &config);
        for (host, status) in [
            ("untrusted.invalid", StatusCode::OK),
            ("untrusted.invalid", StatusCode::OK),
            ("invalid@host", StatusCode::BAD_REQUEST),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("DELETE")
                        .uri(format!("/api/pipe/registries/{host}"))
                        .header("origin", "http://localhost:8080")
                        .body(axum::body::Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), status, "{host}");
        }
    }

    #[tokio::test]
    async fn registry_routes_keep_origin_protection_and_never_return_login_secrets() {
        use axum::http::StatusCode;
        use tower::ServiceExt;
        let dir = tempfile::tempdir().unwrap();
        let config = HttpConfig::from_values("127.0.0.1:3000", "http://localhost:8080").unwrap();
        let app = build_router(test_state(dir.path()).await, &config);
        for (origin, status) in [
            ("https://untrusted.invalid", StatusCode::FORBIDDEN),
            ("http://localhost:8080", StatusCode::OK),
        ] {
            let response = app
                .clone()
                .oneshot(
                    Request::builder()
                        .method("PUT")
                        .uri("/api/pipe/registries/ghcr.io")
                        .header("origin", origin)
                        .header("content-type", "application/json")
                        .body(axum::body::Body::from(
                            r#"{"username":"octocat","secret":"test-token"}"#,
                        ))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(response.status(), status);
            let body = axum::body::to_bytes(response.into_body(), 65536)
                .await
                .unwrap();
            assert!(!String::from_utf8_lossy(&body).contains("test-token"));
        }
        let (status, body) = get(&app, "/api/pipe/registries").await;
        assert_eq!(status, StatusCode::OK);
        assert!(body.contains("octocat"));
        assert!(!body.contains("test-token"));
        let (status, body) = get(&app, "/api/pipe/registry-images").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "[]");
        let (status, _) = get(
            &app,
            "/api/pipe/registry-tags?reference=untrusted.invalid/team/app:v1",
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        for uri in [
            "/api/pipe/registries/untrusted.invalid/repositories?namespace=team",
            "/api/pipe/registries/docker.io/repositories?namespace=library",
            "/api/pipe/registries/registry-1.docker.io/repositories?namespace=library",
            "/api/pipe/registries/ghcr.io/repositories?namespace=..%2Fteam",
            "/api/pipe/registries/docker.io/repositories?namespace=team&page=0",
            "/api/pipe/registries/docker.io/repositories?namespace=team&page=10001",
        ] {
            let (status, _) = get(&app, uri).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{uri}");
        }
        let (status, body) = get(&app, "/api/pipe/registries/public.ecr.aws/repositories").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({
                "repositories": [], "nextPage": null, "listingSupported": false,
            })
        );
    }
}

#[cfg(test)]
#[path = "server_quick_tunnels_tests.rs"]
mod quick_tunnels_tests;

#[cfg(test)]
#[path = "server_pipe_auth_tests.rs"]
mod pipe_auth_tests;

#[cfg(test)]
#[path = "server_pipe_ai_tests.rs"]
mod pipe_ai_tests;

#[cfg(test)]
#[path = "server_ai_sandbox_tests.rs"]
mod ai_sandbox_tests;

#[cfg(test)]
#[path = "server_ai_sandbox_live_tests.rs"]
mod live_provider_tests;

#[cfg(test)]
#[path = "server_live_guest_tests.rs"]
mod live_guest_tests;
