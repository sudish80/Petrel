//! Capability-based security model for Petrel.
//!
//! Permissions are granted declaratively (for example from `petrel.toml`)
//! and enforced at runtime. Plugins and commands receive only the
//! permissions listed in the active capability set — never unrestricted
//! access to the operating system (principle of least privilege).

pub mod scope;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use scope::{ExecScope, FsScope};

/// Errors reported by the security layer.
#[derive(Debug, Error)]
pub enum SecurityError {
    #[error("permission `{0}` is not granted to this application")]
    PermissionDenied(String),
    #[error("permission `{0}` is granted but its scope excludes the requested resource")]
    ScopeDenied(String),
    #[error("cannot canonicalize path: {0}")]
    Path(#[from] std::io::Error),
    #[error("invalid capability configuration: {0}")]
    Config(String),
}

/// A named set of permissions bundled with scoped restrictions.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CapabilitySet {
    /// Permissions granted by this set (for example `"fs:read"`).
    #[serde(default)]
    pub permissions: BTreeSet<String>,
    /// Resource restrictions attached to the set.
    #[serde(default)]
    pub scopes: Vec<ScopeEntry>,
    /// Optional human-readable description.
    #[serde(default)]
    pub description: Option<String>,
}

/// One typed scope restriction.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum ScopeEntry {
    #[serde(rename = "fs")]
    Fs(FsScope),
    #[serde(rename = "exec")]
    Exec(ExecScope),
}

/// What a permission check may be scoped against.
///
/// Use [`ScopeArgs::path`] for filesystem permissions and
/// [`ScopeArgs::exe`] for process permissions.
#[derive(Debug, Clone, Default)]
pub struct ScopeArgs {
    path: Option<PathBuf>,
    exe: Option<String>,
}

impl ScopeArgs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn path(mut self, path: impl AsRef<Path>) -> Self {
        self.path = Some(path.as_ref().to_path_buf());
        self
    }

    pub fn exe(mut self, exe: impl Into<String>) -> Self {
        self.exe = Some(exe.into());
        self
    }

    fn path_ref(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    fn exe_ref(&self) -> Option<&str> {
        self.exe.as_deref()
    }
}

/// The set of capability sets active for an application.
///
/// Parsed from configuration (for example `petrel.toml` → `[permissions]`).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Capabilities {
    /// Named capability sets, for example `"core"` or `"filesystem"`.
    #[serde(default)]
    pub sets: BTreeMap<String, CapabilitySet>,
}

impl Capabilities {
    /// Authorize a permission with optional scoped arguments.
    pub fn authorize(&self, permission: &str, args: &ScopeArgs) -> Result<(), SecurityError> {
        let mut found = false;
        for set in self.sets.values() {
            if !set.permissions.contains(permission) {
                continue;
            }
            found = true;
            self.check_scopes(set, args)?;
        }
        if found {
            Ok(())
        } else {
            Err(SecurityError::PermissionDenied(permission.to_string()))
        }
    }

    /// Authorize a permission without resource arguments.
    pub fn authorize_flat(&self, permission: &str) -> Result<(), SecurityError> {
        self.authorize(permission, &ScopeArgs::new())
    }

    fn check_scopes(&self, set: &CapabilitySet, args: &ScopeArgs) -> Result<(), SecurityError> {
        for entry in &set.scopes {
            match entry {
                ScopeEntry::Fs(fs) => {
                    if let Some(p) = args.path_ref() {
                        fs.authorize(p)?;
                    }
                }
                ScopeEntry::Exec(exec) => {
                    if let Some(e) = args.exe_ref() {
                        exec.authorize(e)?;
                    }
                }
            }
        }
        Ok(())
    }
}

impl From<CapabilitySet> for Capabilities {
    fn from(set: CapabilitySet) -> Self {
        let mut caps = Capabilities::default();
        caps.sets.insert("default".into(), set);
        caps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fs_set() -> Capabilities {
        let set = CapabilitySet {
            permissions: ["fs:read", "fs:write"]
                .into_iter()
                .map(str::to_string)
                .collect(),
            scopes: vec![ScopeEntry::Fs(FsScope::allow(vec!["/tmp/app-data"]))],
            description: None,
        };
        set.into()
    }

    #[test]
    fn grants_exact_permission() {
        let caps = fs_set();
        assert!(caps.authorize_flat("fs:read").is_ok());
        assert!(caps.authorize_flat("fs:delete").is_err());
    }

    #[test]
    fn scope_denies_outside_allowlist() {
        let caps = fs_set();
        assert!(caps
            .authorize("fs:read", &ScopeArgs::new().path("/tmp/app-data/a.txt"))
            .is_ok());
        let denied = caps.authorize("fs:read", &ScopeArgs::new().path("/etc/passwd"));
        assert!(denied.is_err());
    }
}
