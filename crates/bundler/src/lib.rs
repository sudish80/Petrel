//! Application packaging hooks.
//!
//! Phase 6 will produce Windows installers, Linux packages, macOS bundles,
//! and portable builds with code signing integration. The current API
//! describes the target format so build scripts can be written against it.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PackageFormat {
    Msi,
    Nsis,
    Deb,
    Rpm,
    AppImage,
    MacosBundle,
    Portable,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageRequest {
    pub binary: String,
    pub identifier: String,
    pub version: String,
    pub icon: Option<String>,
    pub formats: Vec<PackageFormat>,
    pub sign: bool,
}

/// Placeholder for the packaging engine.
pub fn plan(_request: &PackageRequest) -> Vec<String> {
    Vec::new()
}
