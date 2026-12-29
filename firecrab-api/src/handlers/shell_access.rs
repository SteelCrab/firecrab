//! `GET /api/shell-access`: every VM with the feature that owns it, if any.

use axum::Json;
use axum::extract::{Extension, State};
use firecrab_api_types::{ShellAccessResponse, ShellAccessVm};

use crate::error::AppError;
use crate::model::VmRecord;
use crate::persistence::PersistenceError;
use crate::server::RequestId;
use crate::state::AppState;

pub async fn list(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
) -> Result<Json<ShellAccessResponse>, AppError> {
    let mut vms: Vec<VmRecord> = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .cloned()
        .collect();
    vms.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
    let store = state.store.clone();
    let vms = tokio::task::spawn_blocking(move || {
        vms.into_iter()
            .map(|vm| {
                Ok(ShellAccessVm {
                    owner: store.vm_owner(&vm)?,
                    id: vm.id,
                    name: vm.name,
                    state: vm.state,
                })
            })
            .collect::<Result<Vec<_>, PersistenceError>>()
    })
    .await
    .map_err(|_| AppError::internal(request_id.0))?
    .map_err(|error| {
        tracing::error!(%error, "failed to read the VM owners");
        AppError::internal(request_id.0)
    })?;
    Ok(Json(ShellAccessResponse { vms }))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use serde_json::Value;
    use uuid::Uuid;

    use super::*;
    use crate::handlers::vms::test_support::record;
    use crate::model::VmPurpose;
    use crate::templates::TemplateRegistry;

    async fn state(root: &Path) -> AppState {
        AppState::with_db_file(
            TemplateRegistry::from_specs(root, std::iter::empty()).unwrap(),
            root.join("state.db"),
        )
        .await
        .unwrap()
    }

    fn seed(state: &AppState, vm: &VmRecord) {
        state.store.insert(vm).unwrap();
        state.vms.lock().unwrap().insert(vm.id, vm.clone());
    }

    async fn get(state: &AppState) -> (StatusCode, Value) {
        let response = list(State(state.clone()), Extension(RequestId(Uuid::new_v4())))
            .await
            .into_response();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
            .await
            .unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    #[tokio::test]
    async fn the_list_says_who_owns_each_vm() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path()).await;
        let mut engine = record("b-engine", Uuid::new_v4());
        engine.purpose = VmPurpose::Queue;
        seed(&state, &engine);
        seed(&state, &record("a-mine", Uuid::new_v4()));

        let (status, body) = get(&state).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["vms"][0]["name"], "a-mine");
        assert_eq!(body["vms"][0]["owner"], Value::Null);
        assert_eq!(body["vms"][1]["name"], "b-engine");
        assert_eq!(body["vms"][1]["owner"], "queue");
        assert_eq!(body["vms"][0]["state"], "created");
    }

    #[tokio::test]
    async fn an_unreadable_owner_is_an_error_not_a_guess() {
        let root = tempfile::tempdir().unwrap();
        let state = state(root.path()).await;
        seed(&state, &record("mine", Uuid::new_v4()));
        rusqlite::Connection::open(root.path().join("state.db"))
            .unwrap()
            .execute(
                "INSERT INTO micro_service_deployments VALUES (?1, '{broken')",
                [Uuid::new_v4().to_string()],
            )
            .unwrap();

        let (status, body) = get(&state).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(body["error"]["code"], "internal_error");
    }
}
