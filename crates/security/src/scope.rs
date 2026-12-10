//! Typed scope rules attached to permissions.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::SecurityError;

/// Filesystem scope: canonicalized allow/deny prefixes.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsScope {
    /// Paths (or path prefixes) that are permitted.
    #[serde(default)]
    pub allow: Vec<PathBuf>,
    /// Paths excluded even when inside an allowed prefix.
    #[serde(default)]
    pub deny: Vec<PathBuf>,
}

impl FsScope {
    pub fn allow(paths: Vec<impl AsRef<Path>>) -> Self {
        Self {
            allow: paths
                .into_iter()
                .map(|p| p.as_ref().to_path_buf())
                .collect(),
            deny: Vec::new(),
        }
    }

    pub fn authorize(&self, requested: &Path) -> Result<(), SecurityError> {
        let requested = normalize(requested);
        for denied in &self.deny {
            if requested.starts_with(normalize(denied)) {
                return Err(SecurityError::ScopeDenied("fs".into()));
            }
        }
        let mut allowed = false;
        for base in &self.allow {
            if requested.starts_with(normalize(base)) {
                allowed = true;
                break;
            }
        }
        if allowed {
            Ok(())
        } else {
            Err(SecurityError::ScopeDenied("fs".into()))
        }
    }
}

/// Resolve a path without requiring it to exist.
///
/// Uses `canonicalize` when possible (resolving symlinks), otherwise
/// normalizes `.`/`..` lexically so that permission checks also work for
/// paths that are about to be created.
fn normalize(path: &Path) -> PathBuf {
    if let Ok(canonical) = path.canonicalize() {
        return canonical;
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Process execution scope: allow-list of executable names.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecScope {
    /// Executable names and paths permitted for spawning.
    #[serde(default)]
    pub allow: Vec<String>,
}

impl ExecScope {
    pub fn authorize(&self, requested: &str) -> Result<(), SecurityError> {
        if self
            .allow
            .iter()
            .any(|a| a == requested || requested.starts_with(&format!("{a}/")))
        {
            Ok(())
        } else {
            Err(SecurityError::ScopeDenied("exec".into()))
        }
    }
}
