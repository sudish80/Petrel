use thiserror::Error;

/// Top-level error type for the Petrel runtime.
#[derive(Debug, Error)]
pub enum Error {
    #[error("configuration error: {0}")]
    Config(String),
    #[error("window error: {0}")]
    Window(String),
    #[error("WebView error: {0}")]
    WebView(String),
    #[error("IPC error: {0}")]
    Ipc(String),
    #[error("permission denied: {0}")]
    Permission(String),
    #[error("resource limit reached: {0}")]
    Resource(String),
    #[error("plugin error: {0}")]
    Plugin(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unsupported on this platform: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

impl From<petrel_security::SecurityError> for Error {
    fn from(e: petrel_security::SecurityError) -> Self {
        Error::Permission(e.to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
