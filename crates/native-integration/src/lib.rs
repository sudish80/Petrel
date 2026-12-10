//! Reusable native OS integration helpers.
//!
//! Platform-specific desktop features (tray, notifications, global
//! shortcuts, dialogs) are exposed as small opt-in modules. This crate
//! intentionally avoids GTK/WebKit dependencies beyond the runtime.

use std::process::Command;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum IntegrationError {
    #[error("platform operation failed: {0}")]
    Platform(String),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, IntegrationError>;

/// A snapshot of native system information.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    pub os: &'static str,
    pub arch: &'static str,
    pub logical_cpus: usize,
    pub total_ram_bytes: u64,
    pub available_ram_bytes: u64,
}

impl SystemInfo {
    pub fn detect() -> Self {
        let (total, available) = read_meminfo().unwrap_or((0, 0));
        Self {
            os: std::env::consts::OS,
            arch: std::env::consts::ARCH,
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            total_ram_bytes: total,
            available_ram_bytes: available,
        }
    }
}

fn read_meminfo() -> std::io::Result<(u64, u64)> {
    let body = std::fs::read_to_string("/proc/meminfo")?;
    let mut total = 0;
    let mut available = 0;
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = parse_kb(rest);
        }
    }
    Ok((total, available))
}

fn parse_kb(s: &str) -> u64 {
    s.split_whitespace()
        .next()
        .and_then(|v| v.parse().ok())
        .map(|kb: u64| kb * 1024)
        .unwrap_or(0)
}

/// Open a URL or file with the operating system's default handler.
pub fn open(url: &str) -> Result<()> {
    #[cfg(target_os = "linux")]
    let (program, args): (&str, &[&str]) = ("xdg-open", &[url]);
    #[cfg(target_os = "macos")]
    let (program, args): (&str, &[&str]) = ("open", &[url]);
    #[cfg(target_os = "windows")]
    let (program, args): (&str, &[&str]) = ("cmd", &["/C", "start", "", url]);

    let status = Command::new(program).args(args).status()?;
    if status.success() {
        Ok(())
    } else {
        Err(IntegrationError::Platform(format!(
            "{program} exited with {status}"
        )))
    }
}

/// Send a desktop notification using a permitted external helper.
///
/// Petrel does not start a background notification daemon; the host's
/// existing notification service is used where available.
pub fn notify(title: &str, body: &str) -> Result<()> {
    let status = Command::new("notify-send").args([title, body]).status();
    match status {
        Ok(s) if s.success() => Ok(()),
        Ok(s) => Err(IntegrationError::Platform(format!(
            "notify-send exited with {s}"
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(IntegrationError::Platform(
            "notify-send not available".into(),
        )),
        Err(e) => Err(e.into()),
    }
}
