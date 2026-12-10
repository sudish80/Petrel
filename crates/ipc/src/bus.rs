//! Command dispatch and event bus.

use std::collections::HashMap;
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use serde_json::Value;

use crate::envelope::{EventEnvelope, IpcError, IpcRequest, IpcResponse};

/// Checks whether a command is permitted before dispatch.
pub trait PermissionChecker: Send + Sync {
    fn check(&self, command: &str, payload: &Value) -> Result<(), IpcError>;
}

struct AllowAll;

impl PermissionChecker for AllowAll {
    fn check(&self, _command: &str, _payload: &Value) -> Result<(), IpcError> {
        Ok(())
    }
}

/// Handles a command name.
pub trait CommandHandler: Send + Sync {
    fn handle(&self, payload: &Value) -> Result<Value, IpcError>;
}

impl<F> CommandHandler for F
where
    F: Fn(&Value) -> Result<Value, IpcError> + Send + Sync,
{
    fn handle(&self, payload: &Value) -> Result<Value, IpcError> {
        self(payload)
    }
}

/// A frontend event listener.
pub trait EventListener: Send + Sync {
    fn on_event(&self, event: &EventEnvelope);
}

impl<F> EventListener for F
where
    F: Fn(&EventEnvelope) + Send + Sync,
{
    fn on_event(&self, event: &EventEnvelope) {
        self(event)
    }
}

/// The shared IPC bus.
///
/// Cheap to clone; all state is shared.
#[derive(Clone)]
pub struct IpcBus {
    commands: Arc<RwLock<HashMap<String, Arc<dyn CommandHandler>>>>,
    listeners: Arc<RwLock<Vec<Arc<dyn EventListener>>>>,
    permission: Arc<dyn PermissionChecker>,
    batching: Arc<Mutex<Option<EventBatcher>>>,
}

impl Default for IpcBus {
    fn default() -> Self {
        Self {
            commands: Arc::new(RwLock::new(HashMap::new())),
            listeners: Arc::new(RwLock::new(Vec::new())),
            permission: Arc::new(AllowAll),
            batching: Arc::new(Mutex::new(None)),
        }
    }
}

impl IpcBus {
    pub fn new(permission: Arc<dyn PermissionChecker>) -> Self {
        Self {
            permission,
            ..Default::default()
        }
    }

    /// Register a command handler.
    pub fn register(&self, name: impl Into<String>, handler: Arc<dyn CommandHandler>) {
        self.commands.write().insert(name.into(), handler);
    }

    /// Register a closure as a command handler.
    pub fn on<F>(&self, name: impl Into<String>, handler: F)
    where
        F: Fn(&Value) -> Result<Value, IpcError> + Send + Sync + 'static,
    {
        self.register(name, Arc::new(handler));
    }

    /// Subscribe a listener to all events.
    pub fn subscribe(&self, listener: Arc<dyn EventListener>) {
        self.listeners.write().push(listener);
    }

    /// Enable event batching. While enabled, events are queued and only
    /// delivered on [`IpcBus::flush`] or when the queue is full.
    pub fn enable_batching(&self, capacity: usize) {
        *self.batching.lock() = Some(EventBatcher::new(capacity));
    }

    /// Disable event batching, flushing anything pending.
    pub fn disable_batching(&self) {
        let mut guard = self.batching.lock();
        if let Some(batcher) = guard.take() {
            for event in batcher.into_pending() {
                self.deliver(&event);
            }
        }
    }

    /// Force delivery of any batched events.
    pub fn flush(&self) {
        let mut guard = self.batching.lock();
        if let Some(batcher) = guard.as_mut() {
            for event in batcher.drain() {
                self.deliver(&event);
            }
        }
    }

    /// Handle an inbound request, producing a response.
    pub fn handle(&self, request: IpcRequest) -> IpcResponse {
        let IpcRequest {
            id,
            command,
            payload,
        } = request;
        match self.permission.check(&command, &payload) {
            Ok(()) => match self.commands.read().get(&command).cloned() {
                Some(handler) => match handler.handle(&payload) {
                    Ok(value) => IpcResponse::Ok { id, value },
                    Err(error) => IpcResponse::Err {
                        id,
                        error: error.to_string(),
                    },
                },
                None => IpcResponse::Err {
                    id,
                    error: IpcError::UnknownCommand(command).to_string(),
                },
            },
            Err(e) => IpcResponse::Err {
                id,
                error: e.to_string(),
            },
        }
    }

    /// Emit an event to all subscribers (possibly batched).
    pub fn emit(&self, event: EventEnvelope) {
        let mut guard = self.batching.lock();
        if let Some(batcher) = guard.as_mut() {
            if batcher.push(event) {
                let pending = batcher.drain();
                drop(guard);
                for e in pending {
                    self.deliver(&e);
                }
            }
            return;
        }
        drop(guard);
        self.deliver(&event);
    }

    fn deliver(&self, event: &EventEnvelope) {
        for listener in self.listeners.read().iter() {
            listener.on_event(event);
        }
    }
}

/// Batches events up to a capacity before forcing delivery.
pub struct EventBatcher {
    capacity: usize,
    pending: Vec<EventEnvelope>,
}

impl EventBatcher {
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            pending: Vec::new(),
        }
    }

    /// Returns `true` when the batch is full and should be drained.
    pub fn push(&mut self, event: EventEnvelope) -> bool {
        self.pending.push(event);
        self.pending.len() >= self.capacity
    }

    pub fn drain(&mut self) -> Vec<EventEnvelope> {
        std::mem::take(&mut self.pending)
    }

    pub fn into_pending(self) -> Vec<EventEnvelope> {
        self.pending
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::envelope::IpcRequest;
    use serde_json::json;

    #[test]
    fn dispatches_commands_and_reports_unknown() {
        let bus = IpcBus::new(Arc::new(AllowAll));
        bus.on("greet", |payload| {
            let name = payload["name"].as_str().unwrap_or_default();
            Ok(json!({ "reply": format!("hi {name}") }))
        });
        let resp = bus.handle(IpcRequest {
            id: 1,
            command: "greet".into(),
            payload: json!({ "name": "petrel" }),
        });
        match resp {
            IpcResponse::Ok { id, value } => {
                assert_eq!(id, 1);
                assert_eq!(value["reply"].as_str(), Some("hi petrel"));
            }
            other => panic!("unexpected response: {other:?}"),
        }
        let unknown = bus.handle(IpcRequest {
            id: 2,
            command: "nope".into(),
            payload: json!(null),
        });
        assert!(matches!(unknown, IpcResponse::Err { .. }));
    }

    #[test]
    fn batching_accumulates_and_flushes() {
        let bus = IpcBus::new(Arc::new(AllowAll));
        let seen = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen2 = seen.clone();
        bus.subscribe(Arc::new(move |_: &EventEnvelope| {
            seen2.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        bus.enable_batching(3);
        bus.emit(EventEnvelope {
            name: "a".into(),
            payload: json!(1),
            target: None,
        });
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 0);
        bus.emit(EventEnvelope {
            name: "a".into(),
            payload: json!(2),
            target: None,
        });
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 0);
        bus.emit(EventEnvelope {
            name: "a".into(),
            payload: json!(3),
            target: None,
        });
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 3);
    }
}
