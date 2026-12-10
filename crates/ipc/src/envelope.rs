//! Wire format shared by the runtime and the frontend bridge.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A command invocation sent from frontend to Rust.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcRequest {
    pub id: u64,
    pub command: String,
    #[serde(default)]
    pub payload: Value,
}

/// The result of a command invocation.
///
/// The `kind` tag must serialize as `Ok`/`Err`: that is what the
/// frontend bridge script checks (`msg.kind === 'Ok'`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum IpcResponse {
    Ok { id: u64, value: Value },
    Err { id: u64, error: String },
}

/// An unsolicited event emitted from Rust to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventEnvelope {
    pub name: String,
    #[serde(default)]
    pub payload: Value,
    /// Optional window label; `None` broadcasts to all windows.
    #[serde(default)]
    pub target: Option<String>,
}

/// Errors produced while executing commands or delivering events.
#[derive(Debug, Clone, thiserror::Error)]
pub enum IpcError {
    #[error("unknown command `{0}`")]
    UnknownCommand(String),
    #[error("command `{0}` failed: {1}")]
    Command(String, String),
    #[error("permission denied: {0}")]
    Permission(String),
    #[error("payload for `{0}` is malformed: {1}")]
    Payload(String, String),
    #[error("event bus is closed")]
    Closed,
}

impl IpcError {
    pub fn command(command: impl Into<String>, message: impl Into<String>) -> Self {
        IpcError::Command(command.into(), message.into())
    }
}

impl From<IpcError> for Value {
    fn from(e: IpcError) -> Self {
        serde_json::json!({ "error": e.to_string() })
    }
}
