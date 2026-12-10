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
//!     { "version": "1.2.0", "notes": "bug fixes", "signature": [1, 2, 3],
//!       "url": "https://example.com/app-1.2.0", "checksum": "<sha256 hex>" }
//! ] }
//! ```
//!
//! [`install_update`] copies a *locally downloaded* artifact into place
//! after checking its SHA-256 against the release checksum (when
//! present) and asking the caller's verifier to accept its signature.
//! Downloading over the network is intentionally left to the host app.

pub mod sha256;

use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use sha256::Sha256;

#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("invalid version string: {0}")]
    Version(String),
    #[error("invalid update feed: {0}")]
    Feed(String),
    #[error("artifact not found: {}", .0.display())]
    ArtifactNotFound(PathBuf),
    #[error("checksum mismatch: expected {expected}, got {actual}")]
    ChecksumMismatch { expected: String, actual: String },
    #[error("signature verification failed; refusing to install")]
    Unverified,
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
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
    /// Where the host app can download this release's artifact.
    #[serde(default)]
    pub url: Option<String>,
    /// Expected SHA-256 of the artifact file, lowercase hex.
    #[serde(default)]
    pub checksum: Option<String>,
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

/// SHA-256 of a file's contents as lowercase hex, streamed in chunks.
pub fn sha256_hex_file(path: &Path) -> Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    Ok(out)
}

/// Install a downloaded artifact for `release` into `install_dir`.
///
/// Order of checks (any failure installs nothing):
/// 1. the artifact file exists;
/// 2. when `release.checksum` is set, the file's SHA-256 matches it;
/// 3. `verifier(release, artifact)` accepts the signature.
///
/// The copy goes through a temporary sibling renamed into place, so a
/// failed/interrupted install never leaves a partial artifact behind.
/// Returns the installed path.
pub fn install_update<F>(
    artifact: &Path,
    release: &Release,
    install_dir: &Path,
    verifier: F,
) -> Result<PathBuf>
where
    F: Fn(&Release, &Path) -> Result<bool>,
{
    if !artifact.is_file() {
        return Err(UpdateError::ArtifactNotFound(artifact.to_path_buf()));
    }
    if let Some(expected) = &release.checksum {
        let actual = sha256_hex_file(artifact)?;
        if !actual.eq_ignore_ascii_case(expected.trim()) {
            return Err(UpdateError::ChecksumMismatch {
                expected: expected.clone(),
                actual,
            });
        }
    }
    if !verifier(release, artifact)? {
        return Err(UpdateError::Unverified);
    }
    let file_name = artifact.file_name().ok_or_else(|| {
        UpdateError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "artifact path has no file name",
        ))
    })?;
    std::fs::create_dir_all(install_dir)?;
    let tmp_path = install_dir.join(format!(".{}.tmp", file_name.to_string_lossy()));
    std::fs::copy(artifact, &tmp_path)?;
    let dest = install_dir.join(file_name);
    std::fs::rename(&tmp_path, &dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(version: &str) -> Release {
        Release {
            version: version.into(),
            notes: None,
            signature: Vec::new(),
            url: None,
            checksum: None,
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

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("petrel-updater-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn install_copies_artifact_when_checksum_and_signature_pass() {
        let root = temp_dir("install-ok");
        let artifact = root.join("app-2.0.0.bin");
        std::fs::write(&artifact, b"release-bytes").unwrap();
        let mut rel = release("2.0.0");
        rel.checksum = Some(crate::sha256::sha256_hex(b"release-bytes"));

        let dest =
            install_update(&artifact, &rel, &root.join("installed"), |_, _| Ok(true)).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"release-bytes");
        assert_eq!(dest, root.join("installed/app-2.0.0.bin"));
        // No temp file left behind.
        assert!(!root.join("installed/.app-2.0.0.bin.tmp").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn install_rejects_checksum_mismatch_and_unverified() {
        let root = temp_dir("install-reject");
        let artifact = root.join("app.bin");
        std::fs::write(&artifact, b"release-bytes").unwrap();

        let mut bad_checksum = release("2.0.0");
        bad_checksum.checksum = Some("0".repeat(64));
        let err = install_update(&artifact, &bad_checksum, &root.join("installed"), |_, _| {
            Ok(true)
        })
        .unwrap_err();
        assert!(
            matches!(err, UpdateError::ChecksumMismatch { .. }),
            "{err:?}"
        );

        // Checksum passes (unset) but the placeholder verifier rejects all.
        let err = install_update(
            &artifact,
            &release("2.0.0"),
            &root.join("installed"),
            |r, _| verify_signature(r, b"pinned-key"),
        )
        .unwrap_err();
        assert!(matches!(err, UpdateError::Unverified), "{err:?}");
        assert!(!root.join("installed").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn install_missing_artifact_is_an_error() {
        let root = temp_dir("install-missing");
        let err = install_update(
            &root.join("nope.bin"),
            &release("2.0.0"),
            &root.join("i"),
            |_, _| Ok(true),
        )
        .unwrap_err();
        assert!(matches!(err, UpdateError::ArtifactNotFound(_)), "{err:?}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn sha256_hex_file_matches_in_memory() {
        let root = temp_dir("sha256-file");
        let path = root.join("data.bin");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256_hex_file(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        std::fs::remove_dir_all(&root).unwrap();
    }
}
