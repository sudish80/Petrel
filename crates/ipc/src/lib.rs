//! IPC plumbing between the Rust runtime and frontend JavaScript.
//!
//! Messages are typed JSON envelopes. Command dispatch is async-safe and
//! permission-gated through a pluggable [`PermissionChecker`]. Events can
//! be batched to reduce frontend wakeups.

pub mod bus;
pub mod envelope;

pub use bus::{CommandHandler, EventBatcher, IpcBus, PermissionChecker};
pub use envelope::{EventEnvelope, IpcError, IpcRequest, IpcResponse};
