#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("resource I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid resource configuration: {0}")]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("a resource change is already in progress")]
    Busy,
}
