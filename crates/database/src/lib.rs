//! Optional application storage.
//!
//! The default store is a small JSON-backed key/value database: no
//! database daemon, no background threads, no extra bundled dependency.
//! SQLite-backed storage is planned as an opt-in feature.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("storage not initialized")]
    NotInitialized,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, StorageError>;

/// JSON-backed persistent key/value store.
pub struct KeyValueStore {
    path: PathBuf,
    values: BTreeMap<String, serde_json::Value>,
}

impl KeyValueStore {
    /// Open a store at `path`, loading it if present.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref().to_path_buf();
        let values = match std::fs::read_to_string(&path) {
            Ok(raw) => serde_json::from_str(&raw)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => return Err(e.into()),
        };
        Ok(Self { path, values })
    }

    pub fn get(&self, key: &str) -> Option<&serde_json::Value> {
        self.values.get(key)
    }

    pub fn set(&mut self, key: impl Into<String>, value: serde_json::Value) {
        self.values.insert(key.into(), value);
    }

    pub fn remove(&mut self, key: &str) {
        self.values.remove(key);
    }

    /// Persist the current state atomically (write to temp, then rename).
    pub fn flush(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let temp = self.path.with_extension("tmp");
        let raw = serde_json::to_string_pretty(&self.values)?;
        std::fs::write(&temp, raw)?;
        std::fs::rename(&temp, &self.path)?;
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_across_reopen() {
        let path = std::env::temp_dir().join(format!("petrel-kv-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let mut store = KeyValueStore::open(&path).unwrap();
        store.set("answer", serde_json::json!(42));
        store.flush().unwrap();
        let reopened = KeyValueStore::open(&path).unwrap();
        assert_eq!(reopened.get("answer"), Some(&serde_json::json!(42)));
        std::fs::remove_file(&path).unwrap();
    }
}
