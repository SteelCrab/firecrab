//! Queue engines must be managed through their own lifecycle routes.

use axum::Extension;
use axum::extract::{Path, Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use uuid::Uuid;

use crate::error::AppError;
use crate::model::VmPurpose;
use crate::server::RequestId;
use crate::state::AppState;

pub(crate) async fn reject_queue_owned(
    State(state): State<AppState>,
    Extension(request_id): Extension<RequestId>,
    Path(id): Path<String>,
    request: Request,
    next: Next,
) -> Response {
    if matches!(*request.method(), Method::GET | Method::HEAD) {
        return next.run(request).await;
    }
    let queue_owned = Uuid::parse_str(&id).is_ok_and(|id| {
        state
            .vms
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&id)
            .is_some_and(|vm| vm.purpose == VmPurpose::Queue)
    });
    if queue_owned {
        return AppError::conflict(
            "queue_owned",
            "this VM hosts RabbitMQ; use Queue engine controls to preserve its data",
            request_id.0,
        )
        .into_response();
    }
    next.run(request).await
}
