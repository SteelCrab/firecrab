//! Dashboard controls use the privileged helper and retain systemd ownership.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::{Extension, Json};
use firecrab_helper_protocol::pipe::{
    ApplyRequest, Operation, QuickConnectRequest, QuickTunnelRequest, QuickTunnelSaveRequest,
    ServiceAction, ServiceRequest, Snapshot,
};

use crate::error::AppError;
use crate::network::{NetworkClient, NetworkError};
use crate::server::RequestId;
use crate::state::AppState;

/// Keep helper mutations ordered, including unknown HTTP outcomes.
pub(super) static MUTATIONS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Send a fixed Pipe operation to the helper and hide internal errors from clients.
pub(super) async fn call(
    client: &NetworkClient,
    operation: Operation,
    request_id: RequestId,
) -> Result<Json<Snapshot>, AppError> {
    client.pipe(operation).await.map(Json).map_err(|error| {
        let response = unsupported_cli(&error, request_id.0).unwrap_or_else(|| {
            AppError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "pipe_unavailable",
                "Pipe operation failed; check the helper and installed engines",
                request_id.0,
            )
        });
        tracing::warn!(request_id=%request_id.0, failure_code=response.code(), "pipe helper command failed");
        response
    })
}

/// Recognize only the fixed Clap diagnostic for an installed CLI without Pipe support.
fn unsupported_cli(error: &NetworkError, request_id: uuid::Uuid) -> Option<AppError> {
    use firecrab_helper_protocol::network::HelperFailure;
    let NetworkError::Helper(HelperFailure::Internal { detail }) = error else {
        return None;
    };
    let detail = detail.trim();
    let detail = detail.strip_prefix("[ERROR] ").unwrap_or(detail);
    if detail.lines().next()? != "error: unrecognized subcommand 'pipe'" {
        return None;
    }
    Some(AppError::new(
        StatusCode::NOT_IMPLEMENTED,
        "pipe_cli_unsupported",
        "The installed Firecrab CLI does not support Pipe. Update the CLI and helper together.",
        request_id,
    ))
}

/// Return the persisted manifest and live independent-unit states.
pub async fn inspect(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Snapshot>, AppError> {
    call(&state.network, Operation::Inspect, request_id).await
}

/// Validate manifest and replacement credentials before requesting a privileged apply.
pub async fn apply(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ApplyRequest>,
) -> Result<Json<Snapshot>, AppError> {
    request.config.validate().map_err(|error| {
        AppError::validation(
            std::collections::BTreeMap::from([("config".into(), error.to_string())]),
            request_id.0,
        )
    })?;
    if let Some(credentials) = &request.credentials {
        request
            .config
            .validate_credentials(credentials)
            .map_err(|error| {
                AppError::validation(
                    std::collections::BTreeMap::from([("credentials".into(), error.to_string())]),
                    request_id.0,
                )
            })?;
    }
    if serde_json::to_vec(&request).map_or(true, |bytes| bytes.len() > 48 * 1024) {
        return Err(AppError::validation(
            std::collections::BTreeMap::from([(
                "config".into(),
                "Pipe request exceeds 48 KiB".into(),
            )]),
            request_id.0,
        ));
    }
    let _lock = MUTATIONS.lock().await;
    call(&state.network, Operation::Apply { request }, request_id).await
}

/// Validate anonymous app selection before installing and starting its connector.
pub async fn connect_quick_tunnel(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<QuickConnectRequest>,
) -> Result<Json<Snapshot>, AppError> {
    request.validate().map_err(|error| {
        AppError::validation(
            std::collections::BTreeMap::from([("quickTunnel".into(), error.to_string())]),
            request_id.0,
        )
    })?;
    let _lock = MUTATIONS.lock().await;
    call(
        &state.network,
        Operation::ConnectQuickTunnel { request },
        request_id,
    )
    .await
}

/// One fixed runtime action for a connector selected by its resource path.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QuickTunnelServiceRequest {
    /// Requested lifecycle operation; service identifiers cannot be supplied.
    action: ServiceAction,
}

async fn manage_quick_tunnel(
    state: AppState,
    request_id: RequestId,
    request: QuickTunnelRequest,
) -> Result<Json<Snapshot>, AppError> {
    request.validate().map_err(|error| {
        AppError::validation(
            std::collections::BTreeMap::from([("quickTunnel".into(), error.to_string())]),
            request_id.0,
        )
    })?;
    let _lock = MUTATIONS.lock().await;
    call(
        &state.network,
        Operation::ManageQuickTunnel { request },
        request_id,
    )
    .await
}

/// Save one connector against the helper's latest configuration.
pub async fn save_quick_tunnel(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<QuickTunnelSaveRequest>,
) -> Result<Json<Snapshot>, AppError> {
    manage_quick_tunnel(
        state,
        request_id,
        QuickTunnelRequest::Save {
            id: request.id,
            name: request.name,
            target: request.target,
        },
    )
    .await
}

/// Remove one connector without submitting or overwriting unrelated Pipe routes.
pub async fn delete_quick_tunnel(
    State(state): State<AppState>,
    Path(id): Path<uuid::Uuid>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Snapshot>, AppError> {
    manage_quick_tunnel(state, request_id, QuickTunnelRequest::Delete { id }).await
}

/// Queue a fixed lifecycle action for one connector.
pub async fn control_quick_tunnel(
    State(state): State<AppState>,
    Path(id): Path<uuid::Uuid>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<QuickTunnelServiceRequest>,
) -> Result<Json<Snapshot>, AppError> {
    manage_quick_tunnel(
        state,
        request_id,
        QuickTunnelRequest::Control {
            id,
            service_action: request.action,
        },
    )
    .await
}

/// Request one fixed systemd service action while retaining configuration.
pub async fn control(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Json(request): Json<ServiceRequest>,
) -> Result<Json<Snapshot>, AppError> {
    let _lock = MUTATIONS.lock().await;
    call(&state.network, Operation::Control { request }, request_id).await
}

/// Stop all data-plane units through the helper while retaining configuration.
pub async fn disable(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<Snapshot>, AppError> {
    let _lock = MUTATIONS.lock().await;
    call(&state.network, Operation::Disable, request_id).await
}

#[cfg(test)]
#[path = "pipe_tests.rs"]
mod tests;
