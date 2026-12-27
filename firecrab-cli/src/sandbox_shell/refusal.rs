//! What an error answer of the API says to a person.

use firecrab_api_types::{ApiError as Refusal, ErrorResponse};

use super::{Failure, service::is_away};
use crate::api_client::ApiError;

/// The API's own words, when it answered with an error it describes.
fn refusal(error: &ApiError) -> Option<Refusal> {
    let ApiError::Http { body, .. } = error else {
        return None;
    };
    serde_json::from_str::<ErrorResponse>(body)
        .ok()
        .map(|answer| answer.error)
}

/// What the proxy of this Mac's service says. It gives no request id, so it is
/// not an answer of the API: [`is_lost`] counts on that.
fn proxy_message(error: &ApiError) -> Option<String> {
    let ApiError::Http { body, .. } = error else {
        return None;
    };
    let body: serde_json::Value = serde_json::from_str(body).ok()?;
    let error = &body["error"];
    (error["code"] == "micromanager_unavailable")
        .then(|| error["message"].as_str().map(str::to_owned))
        .flatten()
}

/// The machine-readable code of `error`.
pub(super) fn is(error: &ApiError, code: &str) -> bool {
    refusal(error).is_some_and(|refusal| refusal.code == code)
}

/// It is not known what became of the request: no answer came, or a proxy or a
/// time limit answered instead of the API's own work.
pub(super) fn is_lost(error: &ApiError) -> bool {
    is_away(error)
        && refusal(error).is_none_or(|refusal| {
            matches!(
                refusal.code.as_str(),
                "micromanager_unavailable" | "request_timeout"
            )
        })
}

/// The failure of a request about the sandbox `name`: a 404 means that it is
/// gone.
pub(super) fn about(name: &str, error: ApiError) -> Failure {
    match error {
        ApiError::Http { status: 404, .. } => {
            Failure(format!("`{name}` was deleted. Run the same command again."))
        }
        error => error.into(),
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        if let Some(refusal) = refusal(&error) {
            let mut message = refusal.message;
            for (field, reason) in &refusal.fields {
                message.push_str(&format!("\n  {field}: {reason}"));
            }
            return Self(message);
        }
        if let Some(message) = proxy_message(&error) {
            return Self(message);
        }
        Self(match error {
            ApiError::Http { status, .. } => format!(
                "The Firecrab service answered with HTTP {status}. Check it with `firecrab service status` and try again."
            ),
            ApiError::Unreachable(reason) => format!(
                "The Firecrab service gave no usable answer ({reason}). Check it with `firecrab service status` and try again."
            ),
        })
    }
}
