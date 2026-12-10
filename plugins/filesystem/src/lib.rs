//! Scoped filesystem plugin.
//!
//! All commands are confined to a configured base directory and never
//! escape it (defense in depth on top of the runtime capability model).

use std::path::{Path, PathBuf};

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use serde_json::{json, Value};

/// Default permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &[
    "fs:read_text_file",
    "fs:write_text_file",
    "fs:exists",
    "fs:mkdir",
    "fs:list_dir",
    "fs:remove_file",
];

pub struct FilesystemPlugin {
    base: PathBuf,
}

impl FilesystemPlugin {
    pub fn new(base: impl Into<PathBuf>) -> Self {
        Self { base: base.into() }
    }

    fn resolve(base: &Path, rel: &str) -> Result<PathBuf> {
        let canonical_base = base.canonicalize().map_err(PluginError::Io)?;
        let canonical = base.join(rel).canonicalize().map_err(PluginError::Io)?;
        if canonical.starts_with(&canonical_base) {
            Ok(canonical)
        } else {
            Err(PluginError::Manifest(format!(
                "path escapes base directory: {rel}"
            )))
        }
    }

    fn resolve_new(base: &Path, rel: &str) -> Result<PathBuf> {
        use std::path::Component;
        if Path::new(rel).components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        }) {
            return Err(PluginError::Manifest(format!(
                "path escapes base directory: {rel}"
            )));
        }
        let canonical_base = base.canonicalize().map_err(PluginError::Io)?;
        Ok(canonical_base.join(rel))
    }

    fn required_path(payload: &Value) -> Result<String> {
        payload
            .get("path")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| PluginError::Manifest("missing `path`".into()))
    }

    fn read_text_file(base: &Path, payload: &Value) -> Result<Value> {
        let path = Self::resolve(base, &Self::required_path(payload)?)?;
        let text = std::fs::read_to_string(&path).map_err(PluginError::Io)?;
        Ok(json!({ "content": text }))
    }

    fn write_text_file(base: &Path, payload: &Value) -> Result<Value> {
        let path = Self::resolve_new(base, &Self::required_path(payload)?)?;
        let content = payload
            .get("content")
            .and_then(|v| v.as_str())
            .ok_or_else(|| PluginError::Manifest("missing `content`".into()))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(PluginError::Io)?;
        }
        std::fs::write(&path, content).map_err(PluginError::Io)?;
        Ok(json!({ "ok": true }))
    }

    fn exists(base: &Path, payload: &Value) -> Result<Value> {
        let path = Self::resolve_new(base, &Self::required_path(payload)?)?;
        Ok(json!({ "exists": path.exists() }))
    }

    fn mkdir(base: &Path, payload: &Value) -> Result<Value> {
        let path = Self::resolve_new(base, &Self::required_path(payload)?)?;
        std::fs::create_dir_all(&path).map_err(PluginError::Io)?;
        Ok(json!({ "ok": true }))
    }

    fn list_dir(base: &Path, payload: &Value) -> Result<Value> {
        let rel = payload.get("path").and_then(|v| v.as_str()).unwrap_or(".");
        let path = Self::resolve(base, rel)?;
        let mut entries = Vec::new();
        for entry in std::fs::read_dir(&path).map_err(PluginError::Io)? {
            let entry = entry.map_err(PluginError::Io)?;
            entries.push(entry.file_name().to_string_lossy().to_string());
        }
        Ok(json!({ "entries": entries }))
    }

    fn remove_file(base: &Path, payload: &Value) -> Result<Value> {
        let path = Self::resolve(base, &Self::required_path(payload)?)?;
        std::fs::remove_file(&path).map_err(PluginError::Io)?;
        Ok(json!({ "ok": true }))
    }
}

impl Plugin for FilesystemPlugin {
    fn name(&self) -> &str {
        "filesystem"
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn required_permissions(&self) -> &[&str] {
        PERMISSIONS
    }

    fn initialize(&mut self, ctx: &PluginContext) -> Result<()> {
        if let Some(base) = ctx
            .config
            .as_ref()
            .and_then(|c| c.get("base"))
            .and_then(|v| v.as_str())
        {
            self.base = PathBuf::from(base);
        }
        if !self.base.exists() {
            std::fs::create_dir_all(&self.base).map_err(PluginError::Io)?;
        }
        Ok(())
    }

    fn commands(&self) -> Vec<PluginCommand> {
        let base = self.base.clone();
        vec![
            PluginCommand::new("fs:read_text_file", {
                let base = base.clone();
                move |payload| Self::read_text_file(&base, payload)
            }),
            PluginCommand::new("fs:write_text_file", {
                let base = base.clone();
                move |payload| Self::write_text_file(&base, payload)
            }),
            PluginCommand::new("fs:exists", {
                let base = base.clone();
                move |payload| Self::exists(&base, payload)
            }),
            PluginCommand::new("fs:mkdir", {
                let base = base.clone();
                move |payload| Self::mkdir(&base, payload)
            }),
            PluginCommand::new("fs:list_dir", {
                let base = base.clone();
                move |payload| Self::list_dir(&base, payload)
            }),
            PluginCommand::new("fs:remove_file", {
                let base = base.clone();
                move |payload| Self::remove_file(&base, payload)
            }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_only_inside_base() {
        let base = std::env::temp_dir().canonicalize().unwrap();
        assert!(FilesystemPlugin::resolve(&base, ".").is_ok());
        assert!(FilesystemPlugin::resolve(&base, "../../etc").is_err());
    }

    #[test]
    fn roundtrip_write_read() {
        let dir = std::env::temp_dir().join(format!("petrel-fs-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let base = dir.canonicalize().unwrap();
        let written = FilesystemPlugin::write_text_file(
            &base,
            &json!({ "path": "a.txt", "content": "hello" }),
        );
        assert!(written.is_ok());
        let read = FilesystemPlugin::read_text_file(&base, &json!({ "path": "a.txt" })).unwrap();
        assert_eq!(read["content"], "hello");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
