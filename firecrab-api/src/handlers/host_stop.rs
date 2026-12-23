//! Stops every VM before the host goes down. `firecrab-vms-stop.service` asks
//! for it while this API, the helper and the network still run.

use std::collections::BTreeMap;
use std::time::Duration;

use axum::Json;
use axum::extract::{Extension, Query, State};
use firecrab_api_types::{VmState, VmStopOutcome};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;

use super::vms::{claim_stop, finish_stop};
use crate::error::AppError;
use crate::server::RequestId;
use crate::state::AppState;

/// How often a VM that is still starting is looked at again.
const START_POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopVmsQuery {
    /// How long all guests together get to shut themselves down.
    timeout_secs: u64,
}

#[derive(Debug, Serialize)]
pub struct StopVmsResponse {
    /// How many guests shut themselves down.
    orderly: usize,
    /// VMs that ended another way, or still run.
    forced: Vec<Uuid>,
}

/// Stops every VM at the same time, whatever owns it, and refuses new starts.
pub async fn stop_vms(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Query(query): Query<StopVmsQuery>,
) -> Result<Json<StopVmsResponse>, AppError> {
    if !(1..=60).contains(&query.timeout_secs) {
        let message = "must be between 1 and 60".to_owned();
        let fields = BTreeMap::from([("timeoutSecs".to_owned(), message)]);
        return Err(AppError::validation(fields, request_id.0));
    }
    let deadline = Instant::now() + Duration::from_secs(query.timeout_secs);
    // Before the list is made, so that no start is missed by both.
    state.begin_host_stop();
    let live: Vec<Uuid> = state
        .vms
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .values()
        .filter(|vm| vm.state.has_live_runtime())
        .map(|vm| vm.id)
        .collect();
    tracing::info!(request_id = %request_id.0, vms = live.len(), "stopping every VM for a host shutdown");

    // Tasks of their own: a client that gives up must not cut a stop short.
    let stops: Vec<_> = live
        .into_iter()
        .map(|id| {
            let state = state.clone();
            let stop = async move { stop_one(&state, id, deadline, request_id.0).await };
            (id, tokio::spawn(stop))
        })
        .collect();
    let mut orderly = 0;
    let mut forced = Vec::new();
    for (id, stop) in stops {
        match stop.await {
            Ok(Some(VmStopOutcome::Orderly)) => orderly += 1,
            Ok(Some(VmStopOutcome::Forced | VmStopOutcome::Unknown)) => forced.push(id),
            Ok(None) => {}
            Err(error) => {
                tracing::error!(vm_id = %id, %error, "a stop for the host shutdown failed");
                forced.push(id);
            }
        }
    }
    tracing::info!(request_id = %request_id.0, orderly, ?forced, "stopped the VMs for a host shutdown");
    Ok(Json(StopVmsResponse { orderly, forced }))
}

/// Stops one VM, giving its guest until `deadline`. `None` if it had already
/// ended. A VM that cannot be stopped from here counts as forced: systemd ends
/// its unit next.
async fn stop_one(
    state: &AppState,
    id: Uuid,
    deadline: Instant,
    request_id: Uuid,
) -> Option<VmStopOutcome> {
    loop {
        let Ok(guard) = tokio::time::timeout_at(deadline, state.lock_vm(id)).await else {
            tracing::warn!(vm_id = %id, "the VM stayed busy until the host stop ran out of time");
            return Some(VmStopOutcome::Forced);
        };
        let current = state
            .vms
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&id)
            .map(|vm| vm.state)?;
        match current {
            VmState::Created | VmState::Stopped | VmState::Error => return None,
            VmState::Starting => {
                drop(guard);
                if Instant::now() >= deadline {
                    tracing::warn!(vm_id = %id, "the VM was still starting when the host stop ran out of time");
                    return Some(VmStopOutcome::Forced);
                }
                tokio::time::sleep(START_POLL_INTERVAL).await;
            }
            // It belongs to the stop that claimed it.
            VmState::Stopping => {
                drop(guard);
                let process = state
                    .processes
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(&id)
                    .cloned()?;
                let ended = process
                    .ends_within(deadline.saturating_duration_since(Instant::now()))
                    .await;
                return Some(if ended && process.ended_by_itself() {
                    VmStopOutcome::Orderly
                } else {
                    VmStopOutcome::Forced
                });
            }
            VmState::Running | VmState::Pausing | VmState::Paused | VmState::Resuming => {
                let claimed = claim_stop(state, id, request_id).await;
                drop(guard);
                let stopped = match claimed {
                    Ok((claimed, previous)) => {
                        let budget = deadline.saturating_duration_since(Instant::now());
                        finish_stop(state, claimed, previous, budget, request_id).await
                    }
                    Err(error) => Err(error),
                };
                if let Err(error) = stopped {
                    tracing::error!(vm_id = %id, error = %error.description(), "could not stop the VM for a host shutdown");
                    return Some(VmStopOutcome::Forced);
                }
                return state
                    .vm_notices
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .get(&id)
                    .and_then(|notices| notices.last_stop);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, Instant};

    use axum::body::{Body, to_bytes};
    use axum::extract::{Extension, Path as UrlPath, State};
    use axum::http::{Request, StatusCode};
    use firecrab_api_types::VmState;
    use serde_json::{Value, json};
    use tower::ServiceExt;
    use uuid::Uuid;

    use crate::firecracker::test_support::{
        SERVE_LOOP, fake_firecracker, serve_until_token, short_tempdir,
    };
    use crate::handlers::vms::test_support::{
        asking_guests, exit_json, record, seed_vm, test_state, test_state_with_binary,
    };
    use crate::handlers::vms::{set_memory_state, start_vm, stop_vm};
    use crate::model::VmPurpose;
    use crate::server::{HttpConfig, RequestId, build_router};
    use crate::state::AppState;

    /// Running VMs, one for each purpose, whose fake guests run `body`.
    async fn running_vms(root: &Path, body: &str, purposes: &[VmPurpose]) -> (AppState, Vec<Uuid>) {
        let binary = fake_firecracker(root, body);
        let state = test_state_with_binary(root, binary).await;
        let state = asking_guests(state, Duration::from_secs(5));
        let mut ids = Vec::new();
        for (index, purpose) in purposes.iter().enumerate() {
            let vm = record(&format!("vm-{index}"), Uuid::new_v4());
            seed_vm(&state, &vm);
            let started = start_vm(
                State(state.clone()),
                Extension(RequestId(Uuid::new_v4())),
                UrlPath(vm.id.to_string()),
            )
            .await
            .unwrap();
            assert_eq!(started.state, VmState::Running);
            // Only now: a Queue VM boots from a disk that this fake has not.
            state.vms.lock().unwrap().get_mut(&vm.id).unwrap().purpose = *purpose;
            ids.push(vm.id);
        }
        (state, ids)
    }

    /// Goes through the router, whose ordinary routes end after 100 ms here.
    async fn post(state: &AppState, path: &str) -> (StatusCode, Value) {
        let config = HttpConfig {
            bind_addr: "127.0.0.1:3000".parse().unwrap(),
            allowed_origins: Vec::new(),
            max_concurrent_requests: 8,
            request_timeout: Duration::from_millis(100),
            static_root: None,
        };
        let request = Request::post(path).body(Body::empty()).unwrap();
        let response = build_router(state.clone(), &config)
            .oneshot(request)
            .await
            .unwrap();
        let status = response.status();
        let body = to_bytes(response.into_body(), 64 * 1024).await.unwrap();
        (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
    }

    async fn stop_all(state: &AppState, timeout_secs: u64) -> Value {
        let path = format!("/api/host/stop-vms?timeoutSecs={timeout_secs}");
        let (status, body) = post(state, &path).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body
    }

    fn state_of(state: &AppState, id: Uuid) -> VmState {
        state.vms.lock().unwrap()[&id].state
    }

    #[tokio::test]
    async fn every_running_vm_is_stopped_at_the_same_time() {
        let directory = short_tempdir();
        let (state, ids) = running_vms(
            directory.path(),
            &serve_until_token(Duration::from_secs(1)),
            &[VmPurpose::Instance, VmPurpose::Instance, VmPurpose::Queue],
        )
        .await;

        let asked = Instant::now();
        let body = stop_all(&state, 10).await;
        let elapsed = asked.elapsed();

        assert_eq!(body["orderly"], 3);
        assert_eq!(body["forced"], json!([]));
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        for id in ids {
            assert_eq!(state_of(&state, id), VmState::Stopped);
        }
    }

    #[tokio::test]
    async fn a_slow_guest_is_forced_within_the_budget() {
        let directory = short_tempdir();
        let (state, ids) = running_vms(directory.path(), SERVE_LOOP, &[VmPurpose::Instance]).await;
        let id = ids[0];

        let asked = Instant::now();
        let body = stop_all(&state, 1).await;
        let elapsed = asked.elapsed();

        assert_eq!(body["orderly"], 0);
        assert_eq!(body["forced"], json!([id]));
        assert!(
            elapsed >= Duration::from_secs(1) && elapsed < Duration::from_secs(3),
            "{elapsed:?}"
        );
        assert_eq!(state_of(&state, id), VmState::Stopped);
    }

    #[tokio::test]
    async fn a_vm_that_is_already_stopping_is_waited_for() {
        let directory = short_tempdir();
        let (state, ids) = running_vms(
            directory.path(),
            &serve_until_token(Duration::from_secs(1)),
            &[VmPurpose::Instance],
        )
        .await;
        let id = ids[0];
        let users_stop = tokio::spawn(stop_vm(
            State(state.clone()),
            Extension(RequestId(Uuid::new_v4())),
            UrlPath(id.to_string()),
        ));
        while state_of(&state, id) != VmState::Stopping {
            assert!(!users_stop.is_finished(), "the first stop never waited");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let body = stop_all(&state, 10).await;

        assert_eq!(state_of(&state, id), VmState::Stopped);
        assert_eq!(body["orderly"], 1);
        let exit_json = exit_json(&state, id);
        assert!(
            exit_json.contains("\"stop_requested\":false"),
            "{exit_json}"
        );
        assert!(users_stop.await.unwrap().is_ok());
    }

    /// A start that came before the shutdown is not refused, so its guest has
    /// to be asked as soon as it runs.
    #[tokio::test]
    async fn a_starting_vm_is_stopped_once_it_runs() {
        let directory = short_tempdir();
        let (state, ids) = running_vms(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            &[VmPurpose::Instance],
        )
        .await;
        let id = ids[0];
        set_memory_state(&state, id, VmState::Starting);
        let boot = {
            let state = state.clone();
            tokio::spawn(async move {
                tokio::time::sleep(Duration::from_millis(300)).await;
                set_memory_state(&state, id, VmState::Running);
            })
        };

        let body = stop_all(&state, 10).await;

        boot.await.unwrap();
        assert_eq!(body["orderly"], 1);
        assert_eq!(state_of(&state, id), VmState::Stopped);
    }

    #[tokio::test]
    async fn a_vm_that_cannot_be_claimed_does_not_hold_up_the_others() {
        let directory = short_tempdir();
        let (state, ids) = running_vms(
            directory.path(),
            &serve_until_token(Duration::ZERO),
            &[VmPurpose::Instance; 3],
        )
        .await;
        let _busy = state.lock_vm(ids[0]).await;
        set_memory_state(&state, ids[1], VmState::Starting);

        let asked = Instant::now();
        let body = stop_all(&state, 2).await;
        let elapsed = asked.elapsed();

        assert_eq!(body["orderly"], 1);
        let mut forced: Vec<Uuid> = serde_json::from_value(body["forced"].clone()).unwrap();
        forced.sort();
        let mut expected = ids[..2].to_vec();
        expected.sort();
        assert_eq!(forced, expected);
        assert!(elapsed < Duration::from_secs(4), "{elapsed:?}");
        assert_eq!(state_of(&state, ids[1]), VmState::Starting);
        assert_eq!(state_of(&state, ids[2]), VmState::Stopped);
    }

    #[tokio::test]
    async fn no_vm_starts_while_the_host_is_stopping() {
        let directory = short_tempdir();
        let state = test_state(directory.path()).await;
        let vm = record("late", Uuid::new_v4());
        seed_vm(&state, &vm);
        assert_eq!(stop_all(&state, 10).await["orderly"], 0);

        let (status, body) = post(&state, &format!("/api/vms/{}/start", vm.id)).await;

        let code = &body["error"]["code"];
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(code, "host_stopping");
        assert_eq!(state_of(&state, vm.id), VmState::Created);
    }

    #[tokio::test]
    async fn starts_are_allowed_again_when_the_shutdown_did_not_happen() {
        let directory = short_tempdir();
        let state = test_state(directory.path()).await;
        let vm = record("later", Uuid::new_v4());
        seed_vm(&state, &vm);
        stop_all(&state, 10).await;
        assert!(state.host_is_stopping());

        let long_ago = Instant::now()
            .checked_sub(Duration::from_secs(121))
            .unwrap();
        *state.host_stop_began.lock().unwrap() = Some(long_ago);

        assert!(!state.host_is_stopping());
        let (status, body) = post(&state, &format!("/api/vms/{}/start", vm.id)).await;
        assert_eq!(status, StatusCode::OK, "{body}");
    }

    #[tokio::test]
    async fn a_timeout_outside_1_to_60_is_rejected() {
        let directory = short_tempdir();
        let state = test_state(directory.path()).await;
        for timeout_secs in [0, 61] {
            let path = format!("/api/host/stop-vms?timeoutSecs={timeout_secs}");
            let (status, body) = post(&state, &path).await;
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(body["error"]["code"], "validation_failed");
        }
        assert!(!state.host_is_stopping());
    }
}
