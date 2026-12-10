//! `petrel-sdk` — the public Rust SDK for building Petrel applications.
//!
//! Re-exports the parts of the framework application authors need most.

pub use petrel_ipc::{EventEnvelope, IpcBus, IpcError};
pub use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginManifest};
pub use petrel_resource_manager::{ResourceLimits, ResourceStats};
pub use petrel_runtime::{bridge, config::RuntimeConfig, default_builder, Builder, Runtime};
pub use petrel_runtime_core::{
    lifecycle::{LifecycleEvent, LifecycleState},
    AppManifest, DetectedHardware, Error, HardwareProfile, ProfileSettings,
};
pub use petrel_security::{Capabilities, CapabilitySet, ScopeArgs};
pub use petrel_window_manager::WindowOptions;

/// Prelude for typical applications.
pub mod prelude {
    pub use crate::{
        default_builder, AppManifest, Builder, Capabilities, HardwareProfile, LifecycleState,
        Plugin, PluginCommand, ResourceLimits, Runtime, RuntimeConfig, WindowOptions,
    };
}
