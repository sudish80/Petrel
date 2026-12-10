//! Runtime configuration assembled from `petrel.toml` or the builder.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use petrel_runtime_core::{AppManifest, HardwareProfile};
use petrel_security::Capabilities;

/// Full runtime configuration.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeConfig {
    pub manifest: AppManifest,
    /// Explicit profile; `None` means auto-detect.
    #[serde(default)]
    pub profile_override: Option<HardwareProfile>,
    #[serde(default)]
    pub capabilities: Capabilities,
    #[serde(default)]
    pub data_dir: Option<PathBuf>,
    /// JSON blob handed to plugins during initialization.
    #[serde(default)]
    pub plugin_config: Option<Value>,
}

// The TOML document shape. All fields are optional — `petrel.toml`
// may contain any subset and the rest fall back to [`RuntimeConfig`]
// defaults. Unknown root-level keys and tables are ignored so projects
// can carry extra sections (for example `[build]` or `[window]`).
// `[permissions]` is accepted as the native spelling; `[capabilities]`
// works as an alias with the same `sets` structure.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct TomlDocument {
    name: Option<String>,
    version: Option<String>,
    identifier: Option<String>,
    description: Option<String>,
    authors: Option<Vec<String>>,
    profile: Option<String>,
    data_dir: Option<PathBuf>,
    capabilities: Option<Capabilities>,
    permissions: Option<Capabilities>,
    /// Free-form `[plugins]` table passed to plugins at initialization.
    plugins: Option<toml::Value>,
}

impl RuntimeConfig {
    /// Parse a `petrel.toml`-style document (as JSON or TOML).
    pub fn from_file(path: &std::path::Path) -> Result<Self, crate::Error> {
        let raw = std::fs::read_to_string(path)?;
        Self::parse_document(&raw)
    }

    pub fn parse_document(raw: &str) -> Result<Self, crate::Error> {
        if raw.trim_start().starts_with('{') {
            return serde_json::from_str(raw).map_err(crate::Error::Json);
        }

        let doc: TomlDocument = toml::from_str(raw)
            .map_err(|e| crate::Error::Config(format!("invalid petrel.toml: {e}")))?;

        let mut config = RuntimeConfig::default();

        if let Some(name) = doc.name {
            config.manifest.name = name;
        }
        if let Some(version) = doc.version {
            config.manifest.version = version;
        }
        if let Some(identifier) = doc.identifier {
            config.manifest.identifier = identifier;
        }
        if doc.description.is_some() {
            config.manifest.description = doc.description;
        }
        if doc.authors.is_some() {
            config.manifest.authors = doc.authors.unwrap_or_default();
        }

        if let Some(profile) = doc.profile {
            config.profile_override = Some(parse_profile(&profile)?);
        }
        if let Some(dir) = doc.data_dir {
            config.data_dir = Some(dir);
        }

        match (doc.permissions, doc.capabilities) {
            (Some(_), Some(_)) => {
                return Err(crate::Error::Config(
                    "specify either [permissions] or [capabilities], not both".into(),
                ))
            }
            (Some(permissions), None) => config.capabilities = permissions,
            (None, Some(capabilities)) => config.capabilities = capabilities,
            (None, None) => {}
        }

        if let Some(plugins) = doc.plugins {
            let json = serde_json::to_value(plugins).map_err(crate::Error::Json)?;
            config.plugin_config = Some(json);
        }

        Ok(config)
    }
}

fn parse_profile(value: &str) -> Result<HardwareProfile, crate::Error> {
    match value {
        "ultralite" => Ok(HardwareProfile::Ultralite),
        "balanced" => Ok(HardwareProfile::Balanced),
        "performance" => Ok(HardwareProfile::Performance),
        other => Err(crate::Error::Config(format!(
            "unknown profile `{other}` (expected ultralite, balanced, or performance)"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use petrel_runtime_core::HardwareProfile;

    #[test]
    fn parses_full_toml_document() {
        let raw = r#"
name = "My App"
version = "0.2.0"
identifier = "com.example.myapp"
description = "An example app"
authors = ["Alice", "Bob"]
profile = "performance"
dataDir = "./data"

[permissions.sets.filesystem]
permissions = ["fs:read_text_file", "fs:write_text_file"]
scopes = [{ type = "fs", allow = ["."], deny = [] }]

[plugins]
greeting = { enabled = true }
"#;
        let cfg = RuntimeConfig::parse_document(raw).unwrap();
        assert_eq!(cfg.manifest.name, "My App");
        assert_eq!(cfg.manifest.version, "0.2.0");
        assert_eq!(cfg.manifest.identifier, "com.example.myapp");
        assert_eq!(cfg.manifest.description.as_deref(), Some("An example app"));
        assert_eq!(cfg.manifest.authors, vec!["Alice", "Bob"]);
        assert_eq!(cfg.profile_override, Some(HardwareProfile::Performance));
        assert_eq!(
            cfg.data_dir.as_deref(),
            Some(std::path::Path::new("./data"))
        );

        assert!(cfg.capabilities.sets.contains_key("filesystem"));
        assert!(cfg.capabilities.authorize_flat("fs:read_text_file").is_ok());
        assert!(cfg.capabilities.authorize_flat("fs:delete").is_err());

        let plugins = cfg.plugin_config.expect("plugin config should be set");
        assert_eq!(plugins["greeting"]["enabled"], true);
    }

    #[test]
    fn capabilities_alias_maps_same_structure() {
        let raw = r#"
name = "alias-app"
[capabilities.sets.core]
permissions = ["app:manifest"]
"#;
        let cfg = RuntimeConfig::parse_document(raw).unwrap();
        assert_eq!(cfg.manifest.name, "alias-app");
        assert!(cfg.capabilities.authorize_flat("app:manifest").is_ok());
        assert!(cfg.capabilities.authorize_flat("app:version").is_err());
    }

    #[test]
    fn tolerates_unknown_and_extra_fields() {
        let raw = r#"
name = "app"
version = "1.0.0"
identifier = "com.example.app"
profile = "ultralite"

[build]
features = ["dev"]

[window]
width = 800
height = 600

unused_key = "ignored"
"#;
        let cfg = RuntimeConfig::parse_document(raw).unwrap();
        assert_eq!(cfg.manifest.name, "app");
        assert_eq!(cfg.manifest.version, "1.0.0");
        assert_eq!(cfg.profile_override, Some(HardwareProfile::Ultralite));
        assert_eq!(cfg.capabilities.sets.len(), 0);
    }

    #[test]
    fn defaults_do_not_require_any_field() {
        let cfg = RuntimeConfig::parse_document("").unwrap();
        assert_eq!(cfg.manifest.name, AppManifest::default().name);
        assert_eq!(cfg.manifest.version, AppManifest::default().version);
        assert_eq!(cfg.profile_override, None);
        assert_eq!(cfg.capabilities.sets.len(), 0);
        assert!(cfg.data_dir.is_none());
        assert!(cfg.plugin_config.is_none());
    }

    #[test]
    fn rejects_invalid_toml() {
        assert!(RuntimeConfig::parse_document("name = [unclosed").is_err());
        assert!(RuntimeConfig::parse_document("name = 42").is_err());
        assert!(RuntimeConfig::parse_document("profile = [1, 2]").is_err());
    }

    #[test]
    fn rejects_unknown_profile() {
        let err = RuntimeConfig::parse_document(r#"profile = "turbo""#).unwrap_err();
        assert!(err.to_string().contains("profile"), "{err}");
    }

    #[test]
    fn rejects_both_permissions_and_capabilities() {
        let raw = r#"
[permissions.sets.a]
permissions = ["x"]

[capabilities.sets.b]
permissions = ["y"]
"#;
        assert!(RuntimeConfig::parse_document(raw).is_err());
    }

    #[test]
    fn json_branch_still_works() {
        let raw = r#"{
            "manifest": { "name": "json-app", "version": "1.0.0", "identifier": "com.example.json" },
            "profileOverride": "performance"
        }"#;
        let cfg = RuntimeConfig::parse_document(raw).unwrap();
        assert_eq!(cfg.manifest.name, "json-app");
        assert_eq!(cfg.profile_override, Some(HardwareProfile::Performance));
        assert!(RuntimeConfig::parse_document("{ not json").is_err());
    }
}
