//! Plugin architecture for Petrel.
//!
//! Plugins are isolated, versioned units that opt into permissions.
//! A plugin never receives unrestricted access to the operating system:
//! commands it registers are still validated by the runtime's capability
//! model. WebAssembly plugin support is planned; the registry and
//! manifest format already describe it.

pub mod registry;

pub use registry::PluginRegistry;

use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Errors reported by the plugin system.
#[derive(Debug, Error)]
pub enum PluginError {
    #[error("plugin `{0}` is already registered")]
    AlreadyRegistered(String),
    #[error("plugin `{0}` is not registered")]
    NotFound(String),
    #[error("plugin `{0}` initialization failed: {1}")]
    Init(String, String),
    #[error("plugin `{0}` has unmet dependencies: {1:?}")]
    UnmetDependencies(String, Vec<String>),
    #[error("manifest error: {0}")]
    Manifest(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, PluginError>;

/// Handler signature for plugin commands.
pub type PluginHandler = Arc<dyn Fn(&Value) -> Result<Value> + Send + Sync>;

/// A plugin command: a named handled callable without OS access by default.
#[derive(Clone)]
pub struct PluginCommand {
    pub name: &'static str,
    pub handler: PluginHandler,
}

impl PluginCommand {
    pub fn new<F>(name: &'static str, handler: F) -> Self
    where
        F: Fn(&Value) -> Result<Value> + Send + Sync + 'static,
    {
        Self {
            name,
            handler: Arc::new(handler),
        }
    }
}

/// Environment handed to a plugin during initialization.
#[derive(Debug, Clone)]
pub struct PluginContext {
    /// Per-app writable data directory.
    pub data_dir: PathBuf,
    /// Per-app configuration directory.
    pub config_dir: PathBuf,
    /// Plugin-local configuration blob (from the app manifest), if any.
    pub config: Option<Value>,
}

/// A Petrel plugin.
pub trait Plugin: Send {
    fn name(&self) -> &str;
    fn version(&self) -> &str;

    /// Declared plugin dependencies (by name).
    fn dependencies(&self) -> &[&str] {
        &[]
    }

    /// Permissions this plugin requires (requested, granted by app config).
    fn required_permissions(&self) -> &[&str] {
        &[]
    }

    /// Called once when the application starts.
    fn initialize(&mut self, _ctx: &PluginContext) -> Result<()> {
        Ok(())
    }

    /// Called during application shutdown and idle cleanup.
    fn cleanup(&mut self) {}

    /// Commands this plugin exposes to the frontend.
    fn commands(&self) -> Vec<PluginCommand> {
        Vec::new()
    }
}

/// Machine-readable plugin manifest (used for discovery and marketplace data).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginManifest {
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub dependencies: Vec<String>,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub install_path: Option<String>,
}
