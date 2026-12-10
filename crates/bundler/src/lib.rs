//! Application packaging.
//!
//! Phase 6 status: **portable bundles and Debian packages are
//! implemented** — a portable bundle is a directory containing the
//! binary, any extra files, and a `petrel-package.json` manifest with
//! per-file sizes and FNV-1a checksums; a `.deb` is built with the
//! system `dpkg-deb` tool. Remaining installer formats (MSI/NSIS, rpm,
//! AppImage, macOS bundle) and code signing are not implemented yet and
//! are reported as [`BundlerError::Unsupported`] instead of being faked.

use std::fs;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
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

impl PackageFormat {
    /// Lowercase format name as used on the CLI (`--format <name>`).
    pub fn as_str(&self) -> &'static str {
        match self {
            PackageFormat::Msi => "msi",
            PackageFormat::Nsis => "nsis",
            PackageFormat::Deb => "deb",
            PackageFormat::Rpm => "rpm",
            PackageFormat::AppImage => "appimage",
            PackageFormat::MacosBundle => "macos",
            PackageFormat::Portable => "portable",
        }
    }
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
    /// Extra files (e.g. `petrel.toml`, assets) copied next to the binary
    /// in the bundle, flattened by file name.
    #[serde(default)]
    pub extra_files: Vec<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagedFile {
    /// File name inside the bundle.
    pub path: String,
    pub size: u64,
    /// FNV-1a 64-bit checksum, hex. Integrity check only — not a signature.
    pub checksum: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageManifest {
    pub identifier: String,
    pub version: String,
    pub format: PackageFormat,
    pub files: Vec<PackagedFile>,
}

#[derive(Debug, Error)]
pub enum BundlerError {
    #[error("packaging format `{}` is not supported yet (implemented: portable, deb)", .0.as_str())]
    Unsupported(PackageFormat),
    #[error("required packaging tool `{0}` not found")]
    ToolMissing(&'static str),
    #[error("packaging tool failed: {0}")]
    ToolFailed(String),
    #[error("binary not found: {}", .0.display())]
    BinaryNotFound(PathBuf),
    #[error("invalid package request: {0}")]
    Invalid(String),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, BundlerError>;

/// FNV-1a 64-bit checksum of a file's contents, as 16 hex digits.
fn checksum_file(path: &Path) -> Result<String> {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut file = fs::File::open(path)?;
    let mut buf = [0u8; 8192];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        for byte in &buf[..n] {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    Ok(format!("{hash:016x}"))
}

fn file_name_of(path: &Path) -> Result<String> {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .ok_or_else(|| BundlerError::Invalid(format!("path has no file name: {}", path.display())))
}

/// Validate a request for a single-format package and return the
/// binary path. All-or-nothing: nothing is written before this passes.
fn validate_request(request: &PackageRequest, expected: PackageFormat) -> Result<PathBuf> {
    if request.formats.is_empty() {
        return Err(BundlerError::Invalid("no formats requested".into()));
    }
    for format in &request.formats {
        if *format != expected {
            return Err(BundlerError::Unsupported(*format));
        }
    }
    if request.sign {
        return Err(BundlerError::Invalid(
            "code signing is not implemented yet".into(),
        ));
    }
    if request.identifier.is_empty()
        || request.identifier.contains(['/', '\\'])
        || request.identifier.contains("..")
    {
        return Err(BundlerError::Invalid(format!(
            "invalid identifier `{}`",
            request.identifier
        )));
    }
    if request.version.is_empty() {
        return Err(BundlerError::Invalid("empty version".into()));
    }
    let binary = PathBuf::from(&request.binary);
    if !binary.is_file() {
        return Err(BundlerError::BinaryNotFound(binary));
    }
    Ok(binary)
}

/// Describe what packaging would do, step by step.
/// Formats that cannot be produced yet are reported as such, never
/// silently skipped.
pub fn plan(request: &PackageRequest) -> Vec<String> {
    let mut steps = Vec::new();
    if request.formats.is_empty() {
        steps.push("no formats requested".to_string());
    }
    for format in &request.formats {
        match format {
            PackageFormat::Portable => {
                steps.push(format!(
                    "create portable bundle {}-{}/ with binary {}",
                    request.identifier, request.version, request.binary
                ));
                for extra in &request.extra_files {
                    steps.push(format!("copy extra file {}", extra.display()));
                }
                steps.push("write petrel-package.json manifest (sizes + FNV-1a checksums)".into());
            }
            PackageFormat::Deb => {
                steps.push(format!(
                    "build Debian package {} ({}) with dpkg-deb",
                    request.identifier, request.binary
                ));
                for extra in &request.extra_files {
                    steps.push(format!("copy extra file {}", extra.display()));
                }
            }
            other => steps.push(format!(
                "unsupported format `{}` (not implemented yet)",
                other.as_str()
            )),
        }
    }
    if request.sign {
        steps.push("code signing requested but not implemented yet".into());
    }
    steps
}

/// Create a portable bundle in `out_dir` and return the bundle directory.
///
/// All-or-nothing: if any requested format is not `Portable`, or signing
/// is requested, this returns an error before writing anything.
pub fn create_portable_package(request: &PackageRequest, out_dir: &Path) -> Result<PathBuf> {
    let binary = validate_request(request, PackageFormat::Portable)?;

    let bundle_dir = out_dir.join(format!("{}-{}", request.identifier, request.version));
    fs::create_dir_all(&bundle_dir)?;

    let mut sources: Vec<PathBuf> = vec![binary];
    sources.extend(request.extra_files.iter().cloned());

    let mut files = Vec::new();
    let mut seen_names = std::collections::HashSet::new();
    for source in &sources {
        if !source.is_file() {
            return Err(BundlerError::Invalid(format!(
                "extra file not found: {}",
                source.display()
            )));
        }
        let name = file_name_of(source)?;
        if !seen_names.insert(name.clone()) {
            return Err(BundlerError::Invalid(format!(
                "duplicate file name in bundle: {name}"
            )));
        }
        let dest = bundle_dir.join(&name);
        fs::copy(source, &dest)?;
        files.push(PackagedFile {
            size: fs::metadata(&dest)?.len(),
            checksum: checksum_file(&dest)?,
            path: name,
        });
    }

    let manifest = PackageManifest {
        identifier: request.identifier.clone(),
        version: request.version.clone(),
        format: PackageFormat::Portable,
        files,
    };
    let json = serde_json::to_string_pretty(&manifest)?;
    fs::write(bundle_dir.join("petrel-package.json"), json)?;
    Ok(bundle_dir)
}

/// Create a Debian package in `out_dir` using the system `dpkg-deb`
/// tool, and return the `.deb` path. The binary lands in `/usr/bin`,
/// extra files in `/usr/share/<identifier>/`.
///
/// Requires `dpkg-deb` on `PATH` (present on Debian/Ubuntu); otherwise
/// returns [`BundlerError::ToolMissing`].
pub fn create_deb_package(request: &PackageRequest, out_dir: &Path) -> Result<PathBuf> {
    let binary = validate_request(request, PackageFormat::Deb)?;
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        other => {
            return Err(BundlerError::Invalid(format!(
                "unsupported deb architecture `{other}`"
            )))
        }
    };

    fs::create_dir_all(out_dir)?;
    let staging = out_dir.join(format!(
        ".{}-{}-deb-staging",
        request.identifier, request.version
    ));
    let _ = fs::remove_dir_all(&staging);
    let result = build_deb(request, &binary, arch, &staging, out_dir);
    let _ = fs::remove_dir_all(&staging);
    result
}

fn build_deb(
    request: &PackageRequest,
    binary: &Path,
    arch: &str,
    staging: &Path,
    out_dir: &Path,
) -> Result<PathBuf> {
    let debian_dir = staging.join("DEBIAN");
    let bin_dir = staging.join("usr/bin");
    let share_dir = staging.join("usr/share").join(&request.identifier);
    fs::create_dir_all(&debian_dir)?;
    fs::create_dir_all(&bin_dir)?;
    fs::create_dir_all(&share_dir)?;

    let mut total_size: u64 = 0;
    let mut seen_names = std::collections::HashSet::new();

    let binary_name = file_name_of(binary)?;
    seen_names.insert(binary_name.clone());
    let binary_dest = bin_dir.join(&binary_name);
    fs::copy(binary, &binary_dest)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&binary_dest, fs::Permissions::from_mode(0o755))?;
    }
    total_size += fs::metadata(&binary_dest)?.len();

    for source in &request.extra_files {
        if !source.is_file() {
            return Err(BundlerError::Invalid(format!(
                "extra file not found: {}",
                source.display()
            )));
        }
        let name = file_name_of(source)?;
        if !seen_names.insert(name.clone()) {
            return Err(BundlerError::Invalid(format!(
                "duplicate file name in package: {name}"
            )));
        }
        let dest = share_dir.join(&name);
        fs::copy(source, &dest)?;
        total_size += fs::metadata(&dest)?.len();
    }

    let control = format!(
        "Package: {}\n\
         Version: {}\n\
         Section: utils\n\
         Priority: optional\n\
         Architecture: {}\n\
         Maintainer: Petrel contributors\n\
         Installed-Size: {}\n\
         Description: {} (Petrel application)\n\
         \x20Petrel portable application packaged as a Debian package.\n",
        request.identifier,
        request.version,
        arch,
        total_size.div_ceil(1024),
        request.identifier,
    );
    fs::write(debian_dir.join("control"), control)?;

    let dest = out_dir.join(format!(
        "{}_{}_{}.deb",
        request.identifier, request.version, arch
    ));
    let output = std::process::Command::new("dpkg-deb")
        .args(["--build", "--root-owner-group"])
        .arg(staging)
        .arg(&dest)
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => BundlerError::ToolMissing("dpkg-deb"),
            _ => BundlerError::Io(e),
        })?;
    if !output.status.success() {
        return Err(BundlerError::ToolFailed(format!(
            "dpkg-deb failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    Ok(dest)
}

/// Create a package in whichever single format the request asks for.
/// Mixed-format requests are rejected (call once per format).
pub fn create_package(request: &PackageRequest, out_dir: &Path) -> Result<PathBuf> {
    if request.formats.is_empty() {
        return Err(BundlerError::Invalid("no formats requested".into()));
    }
    let first = request.formats[0];
    if let Some(other) = request.formats.iter().find(|f| **f != first) {
        // Report an unsupported format if there is one; two different
        // *supported* formats in one call is a request error.
        if !matches!(first, PackageFormat::Portable | PackageFormat::Deb)
            || !matches!(other, PackageFormat::Portable | PackageFormat::Deb)
        {
            let unsupported = [first, *other]
                .into_iter()
                .find(|f| !matches!(f, PackageFormat::Portable | PackageFormat::Deb))
                .unwrap_or(*other);
            return Err(BundlerError::Unsupported(unsupported));
        }
        return Err(BundlerError::Invalid(
            "mixed formats in one request; call once per format".into(),
        ));
    }
    match first {
        PackageFormat::Portable => create_portable_package(request, out_dir),
        PackageFormat::Deb => create_deb_package(request, out_dir),
        other => Err(BundlerError::Unsupported(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("petrel-bundler-test-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn request(binary: &Path, formats: Vec<PackageFormat>) -> PackageRequest {
        PackageRequest {
            binary: binary.display().to_string(),
            identifier: "app.demo.demo".into(),
            version: "0.1.0".into(),
            icon: None,
            formats,
            sign: false,
            extra_files: Vec::new(),
        }
    }

    #[test]
    fn portable_package_copies_files_and_writes_manifest() {
        let root = temp_dir("portable");
        let src = root.join("src");
        fs::create_dir_all(&src).unwrap();
        let binary = src.join("petrel-demo");
        fs::write(&binary, b"fake-binary").unwrap();
        let extra = src.join("petrel.toml");
        fs::write(&extra, b"name = \"demo\"\n").unwrap();

        let mut req = request(&binary, vec![PackageFormat::Portable]);
        req.extra_files = vec![extra];
        let bundle = create_portable_package(&req, &root.join("dist")).unwrap();

        assert_eq!(bundle, root.join("dist/app.demo.demo-0.1.0"));
        assert_eq!(
            fs::read(bundle.join("petrel-demo")).unwrap(),
            b"fake-binary"
        );
        assert!(bundle.join("petrel.toml").exists());

        let manifest: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(bundle.join("petrel-package.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["identifier"], "app.demo.demo");
        assert_eq!(manifest["format"], "portable");
        assert_eq!(manifest["files"].as_array().unwrap().len(), 2);
        assert_eq!(manifest["files"][0]["path"], "petrel-demo");
        assert_eq!(manifest["files"][0]["size"], 11);
        assert_eq!(manifest["files"][0]["checksum"].as_str().unwrap().len(), 16);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unsupported_format_is_an_error_not_a_fake_success() {
        let root = temp_dir("unsupported");
        let binary = root.join("app");
        fs::write(&binary, b"x").unwrap();
        let err = create_portable_package(
            &request(&binary, vec![PackageFormat::Deb]),
            &root.join("dist"),
        )
        .unwrap_err();
        assert!(
            matches!(err, BundlerError::Unsupported(PackageFormat::Deb)),
            "{err:?}"
        );
        assert!(!root.join("dist").exists());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn missing_binary_is_an_error() {
        let root = temp_dir("missing");
        let err = create_portable_package(
            &request(&root.join("nope"), vec![PackageFormat::Portable]),
            &root.join("dist"),
        )
        .unwrap_err();
        assert!(matches!(err, BundlerError::BinaryNotFound(_)), "{err:?}");
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn deb_package_builds_and_passes_dpkg_info() {
        // Skip (pass) when dpkg-deb is unavailable, e.g. non-Debian CI.
        let available = std::process::Command::new("dpkg-deb")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !available {
            return;
        }
        let root = temp_dir("deb");
        let binary = root.join("petrel-demo");
        fs::write(&binary, b"fake-binary").unwrap();
        let extra = root.join("petrel.toml");
        fs::write(&extra, b"name = \"demo\"\n").unwrap();

        let mut req = request(&binary, vec![PackageFormat::Deb]);
        req.extra_files = vec![extra];
        let deb = create_package(&req, &root.join("dist")).unwrap();

        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        assert_eq!(
            deb,
            root.join(format!("dist/app.demo.demo_0.1.0_{arch}.deb"))
        );
        assert!(deb.is_file() && fs::metadata(&deb).unwrap().len() > 0);
        // Staging directory is cleaned up.
        assert!(!root.join("dist/.app.demo.demo-0.1.0-deb-staging").exists());

        let info = std::process::Command::new("dpkg-deb")
            .args(["--info"])
            .arg(&deb)
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&info.stdout).into_owned();
        assert!(text.contains("Package: app.demo.demo"), "{text}");
        assert!(text.contains(&format!("Architecture: {arch}")), "{text}");

        // Payload listing contains the binary under /usr/bin.
        let contents = std::process::Command::new("dpkg-deb")
            .args(["--contents"])
            .arg(&deb)
            .output()
            .unwrap();
        let listing = String::from_utf8_lossy(&contents.stdout).into_owned();
        assert!(listing.contains("usr/bin/petrel-demo"), "{listing}");

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn plan_describes_steps_and_unsupported_formats() {
        let req = request(
            Path::new("app"),
            vec![PackageFormat::Portable, PackageFormat::Msi],
        );
        let steps = plan(&req);
        assert!(steps[0].contains("portable bundle"), "{steps:?}");
        assert!(
            steps.iter().any(|s| s.contains("unsupported format `msi`")),
            "{steps:?}"
        );
    }
}
