//! Secure self-update hooks.
//!
//! Updates are opt-in and must be delivered over a trusted channel and
//! verified by the application before installation. This crate provides
//! the comparison/verification primitives, not a background updater.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("invalid version string: {0}")]
    Version(String),
}

pub type Result<T> = std::result::Result<T, UpdateError>;

/// Release metadata supplied by the application's update feed.
#[derive(Debug, Clone)]
pub struct Release {
    pub version: String,
    pub notes: Option<String>,
    pub signature: Vec<u8>,
}

/// Compare dotted numeric versions (`1.2.3`).
pub fn is_newer(candidate: &str, current: &str) -> Result<bool> {
    fn parts(v: &str) -> Result<Vec<u64>> {
        v.trim_start_matches('v')
            .split('.')
            .map(|p| p.parse::<u64>().map_err(|_| UpdateError::Version(v.into())))
            .collect()
    }
    let a = parts(candidate)?;
    let b = parts(current)?;
    for i in 0..a.len().max(b.len()) {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        if av != bv {
            return Ok(av > bv);
        }
    }
    Ok(false)
}

/// Verify a detached signature via the platform verifier (placeholder).
///
/// Implementations must check a trusted public key and a signed manifest;
/// never install unverified artifacts.
pub fn verify_signature(_release: &Release, _public_key: &[u8]) -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.3.0", "1.2.9").unwrap());
        assert!(!is_newer("1.2.3", "1.2.3").unwrap());
        assert!(is_newer("2.0", "1.99.99").unwrap());
    }
}
