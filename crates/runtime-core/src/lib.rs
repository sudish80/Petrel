//! Core types shared across the Petrel runtime: application manifest,
//! hardware profiles, runtime configuration and lifecycle states.

pub mod error;
pub mod hardware;
pub mod lifecycle;

pub use error::{Error, Result};
pub use hardware::{DetectedHardware, HardwareProfile, ProfileSettings};
pub use lifecycle::{LifecycleEvent, LifecycleState};

use serde::{Deserialize, Serialize};

/// Static application metadata.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppManifest {
    pub name: String,
    pub version: String,
    /// Reverse-DNS style identifier, for example `com.example.hello`.
    pub identifier: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub authors: Vec<String>,
}

impl Default for AppManifest {
    fn default() -> Self {
        Self {
            name: "petrel-app".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.example".into(),
            description: None,
            authors: Vec::new(),
        }
    }
}
