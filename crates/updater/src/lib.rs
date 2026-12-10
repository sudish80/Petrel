//! Secure self-update hooks.
//!
//! Updates are opt-in and must be delivered over a trusted channel and
//! verified by the application before installation. This crate provides
//! the comparison and selection primitives — parsing a JSON update feed
//! and picking the newest release newer than the current version — not
//! a background updater and not an installer. Signature verification
//! stays with the caller: [`verify_signature`] without a real verifier
//! always reports `false`, and [`select_verified_update`] only returns
//! releases the caller's verifier accepts.
//!
//! Feed format (JSON):
//!
//! ```json
//! { "releases": [
//!     { "version": "1.2.0", "notes": "bug fixes", "signature": [1, 2, 3] }
//! ] }
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("invalid version string: {0}")]
    Version(String),
    #[error("invalid update feed: {0}")]
    Feed(String),
}

pub type Result<T> = std::result::Result<T, UpdateError>;

/// Release metadata supplied by the application's update feed.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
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

/// The newest release in `releases`, if any. Every version string must
/// parse; an invalid one is an error rather than being silently skipped.
pub fn latest_release(releases: &[Release]) -> Result<Option<Release>> {
    let mut best: Option<&Release> = None;
    for release in releases {
        // Validate even releases that turn out not to be newest.
        let _ = is_newer(&release.version, "0")?;
        match best {
            None => best = Some(release),
            Some(current_best) if is_newer(&release.version, &current_best.version)? => {
                best = Some(release);
            }
            _ => {}
        }
    }
    Ok(best.cloned())
}

/// The newest release that is strictly newer than `current`, if any.
/// Invalid version strings (in `current` or any release) are errors.
pub fn select_update(current: &str, releases: &[Release]) -> Result<Option<Release>> {
    // Validate `current` up front.
    let _ = is_newer(current, current)?;
    let mut newer = Vec::new();
    for release in releases {
        if is_newer(&release.version, current)? {
            newer.push(release.clone());
        }
    }
    latest_release(&newer)
}

/// Parse a JSON update feed and select the newest release newer than
/// `current`.
pub fn select_update_from_feed(current: &str, feed_json: &str) -> Result<Option<Release>> {
    #[derive(Deserialize)]
    struct Feed {
        releases: Vec<Release>,
    }
    let feed: Feed =
        serde_json::from_str(feed_json).map_err(|e| UpdateError::Feed(e.to_string()))?;
    select_update(current, &feed.releases)
}

/// Select the newest update that `verifier` accepts.
///
/// The verifier decides trust (e.g. a detached signature against a
/// pinned public key). Releases it rejects — or errors on — never
/// produce an update; verifier errors are propagated.
pub fn select_verified_update<F>(
    current: &str,
    releases: &[Release],
    verifier: F,
) -> Result<Option<Release>>
where
    F: Fn(&Release) -> Result<bool>,
{
    let mut accepted = Vec::new();
    for release in releases {
        if verifier(release)? {
            accepted.push(release.clone());
        }
    }
    select_update(current, &accepted)
}

/// Verify a detached signature via the platform verifier (placeholder).
///
/// Implementations must check a trusted public key and a signed manifest;
/// never install unverified artifacts. Until a real verifier is wired
/// in, this always reports `false`.
pub fn verify_signature(_release: &Release, _public_key: &[u8]) -> Result<bool> {
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            notes: None,
            signature: Vec::new(),
        }
    }

    #[test]
    fn compares_versions() {
        assert!(is_newer("1.3.0", "1.2.9").unwrap());
        assert!(!is_newer("1.2.3", "1.2.3").unwrap());
        assert!(is_newer("2.0", "1.99.99").unwrap());
    }

    #[test]
    fn selects_highest_newer_release() {
        let releases = vec![release("1.0.0"), release("1.2.0"), release("1.1.0")];
        let update = select_update("1.0.0", &releases).unwrap().unwrap();
        assert_eq!(update.version, "1.2.0");
    }

    #[test]
    fn no_update_when_nothing_is_newer() {
        let releases = vec![release("0.9.0"), release("1.0.0")];
        assert!(select_update("1.0.0", &releases).unwrap().is_none());
        assert!(select_update("1.0.0", &[]).unwrap().is_none());
    }

    #[test]
    fn invalid_versions_are_errors() {
        assert!(select_update("1.0.0", &[release("not-a-version")]).is_err());
        assert!(select_update("bogus", &[release("1.0.0")]).is_err());
        assert!(latest_release(&[release("1.x")]).is_err());
    }

    #[test]
    fn selects_from_json_feed() {
        let feed = r#"{"releases":[
            {"version":"1.0.1","notes":"fixes","signature":[1,2,3]},
            {"version":"1.1.0"}
        ]}"#;
        let update = select_update_from_feed("1.0.0", feed).unwrap().unwrap();
        assert_eq!(update.version, "1.1.0");

        let feed_notes = r#"{"releases":[{"version":"2.0.0","notes":"big"}]}"#;
        let update = select_update_from_feed("1.0.0", feed_notes)
            .unwrap()
            .unwrap();
        assert_eq!(update.notes.as_deref(), Some("big"));
        assert!(update.signature.is_empty());
    }

    #[test]
    fn malformed_feed_is_an_error() {
        assert!(matches!(
            select_update_from_feed("1.0.0", "not json"),
            Err(UpdateError::Feed(_))
        ));
        assert!(matches!(
            select_update_from_feed("1.0.0", r#"{"nope":[]}"#),
            Err(UpdateError::Feed(_))
        ));
    }

    #[test]
    fn verified_selection_skips_unaccepted_releases() {
        let mut signed = release("2.0.0");
        signed.signature = vec![9];
        let releases = vec![release("3.0.0"), signed];
        let update = select_verified_update("1.0.0", &releases, |r| Ok(!r.signature.is_empty()))
            .unwrap()
            .unwrap();
        assert_eq!(update.version, "2.0.0");
    }

    #[test]
    fn placeholder_verifier_accepts_nothing() {
        assert!(!verify_signature(&release("2.0.0"), b"key").unwrap());
    }
}
