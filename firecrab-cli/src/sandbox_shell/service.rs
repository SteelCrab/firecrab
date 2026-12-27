//! The API of this Mac's service. A look at it may fail for a short time, for
//! example while the tunnel to the management VM connects again.

use std::thread;
use std::time::{Duration, Instant};

use serde::de::DeserializeOwned;

use crate::api_client::{ApiClient, ApiError};

pub(super) struct Service {
    /// For requests that change something: they are never sent again.
    pub client: ApiClient,
    /// The pause between two tries.
    pub pause: Duration,
    /// How long a look may fail, from its first try.
    pub patience: Duration,
}

impl Service {
    pub fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.patiently(|| self.client.get(path))
    }

    pub fn get_bytes(&self, path: &str, limit: usize) -> Result<Vec<u8>, ApiError> {
        self.patiently(|| self.client.get_bytes_bounded(path, limit))
    }

    fn patiently<T>(&self, look: impl Fn() -> Result<T, ApiError>) -> Result<T, ApiError> {
        let began = Instant::now();
        loop {
            match look() {
                Err(error) if is_away(&error) && began.elapsed() < self.patience => {
                    thread::sleep(self.pause);
                }
                answer => return answer,
            }
        }
    }
}

/// No answer of the API itself: no connection, or a proxy that has none.
pub(super) fn is_away(error: &ApiError) -> bool {
    match error {
        ApiError::Unreachable(_) => true,
        ApiError::Http { status, .. } => matches!(status, 502..=504),
    }
}
