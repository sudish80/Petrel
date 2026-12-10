//! Resource management for the Petrel runtime.
//!
//! Tracks memory usage, applies configurable limits, and runs registered
//! cleanup hooks when the application approaches its configured budget.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use thiserror::Error;

/// Errors reported by the resource manager.
#[derive(Debug, Error)]
pub enum ResourceError {
    #[error("cannot read memory statistics: {0}")]
    Stats(#[from] std::io::Error),
    #[error("resource allocation exceeds configured limit: {0}")]
    Limit(String),
}

/// Configurable resource limits.
#[derive(Debug, Clone, Copy)]
pub struct ResourceLimits {
    /// Hard ceiling on resident memory (bytes). 0 disables the ceiling.
    pub max_rss_bytes: u64,
    /// Fraction of `max_rss_bytes` at which `should_compact` returns true.
    pub soft_warn_fraction: f32,
    /// Fraction of `max_rss_bytes` at which aggregated allocations are rejected.
    pub hard_reclaim_fraction: f32,
    /// Maximum tracked logical allocations before aggregation kicks in.
    pub max_tracked_allocations: usize,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        Self {
            max_rss_bytes: 0,
            soft_warn_fraction: 0.7,
            hard_reclaim_fraction: 0.9,
            max_tracked_allocations: 4096,
        }
    }
}

/// Snapshot of live application resource usage.
#[derive(Debug, Clone, Copy, Default)]
pub struct ResourceStats {
    /// Resident set size of this process (bytes), where available.
    pub rss_bytes: u64,
    /// Virtual memory size of this process (bytes), where available.
    pub virtual_bytes: u64,
    /// Sum of allocations currently tracked by the manager.
    pub tracked_allocations_bytes: u64,
    /// Number of named allocations currently tracked.
    pub tracked_allocation_count: u32,
    /// Number of cleanup passes performed since start.
    pub cleanup_passes: u32,
    /// Bytes reclaimed by cleanup hooks, where hooks report it.
    pub reclaimed_bytes: u64,
}

/// A cleanup hook; the returned value is the estimated reclaimed bytes.
pub type CleanupHook = Box<dyn FnMut() -> u64 + Send>;

/// Shared handle used to register cleanup hooks.
#[derive(Clone, Default)]
pub struct CleanupRegistry {
    hooks: Arc<std::sync::Mutex<Vec<CleanupHook>>>,
}

impl CleanupRegistry {
    /// Register a cleanup hook; the returned value is the estimated reclaimed bytes.
    pub fn register(&self, hook: CleanupHook) {
        self.hooks.lock().unwrap().push(hook);
    }

    fn run(&self) -> (u32, u64) {
        let mut hooks = self.hooks.lock().unwrap();
        let mut passes = 0u32;
        let mut reclaimed = 0u64;
        for hook in hooks.iter_mut() {
            passes += 1;
            reclaimed += hook();
        }
        (passes, reclaimed)
    }
}

/// The resource manager.
///
/// Cheap to construct; call [`ResourceManager::stats`] for diagnostics
/// and [`ResourceManager::tick`] periodically (for example from the
/// application event loop) to enforce idle cleanup.
pub struct ResourceManager {
    limits: ResourceLimits,
    allocations: std::collections::BTreeMap<String, u64>,
    tracked_bytes: AtomicU64,
    cleanup: CleanupRegistry,
    passes: AtomicU64,
    reclaimed: AtomicU64,
}

impl ResourceManager {
    pub fn new(limits: ResourceLimits) -> Self {
        Self {
            limits,
            allocations: Default::default(),
            tracked_bytes: AtomicU64::new(0),
            cleanup: CleanupRegistry::default(),
            passes: AtomicU64::new(0),
            reclaimed: AtomicU64::new(0),
        }
    }

    pub fn cleanup_registry(&self) -> &CleanupRegistry {
        &self.cleanup
    }

    /// Track a named allocation of `bytes`.
    pub fn track_allocation(
        &mut self,
        name: impl Into<String>,
        bytes: u64,
    ) -> Result<(), ResourceError> {
        let name = name.into();
        if self.limits.max_rss_bytes > 0 {
            let rss = rss_bytes()?;
            let ceiling =
                (self.limits.max_rss_bytes as f32 * self.limits.hard_reclaim_fraction) as u64;
            if rss.saturating_add(bytes) > ceiling {
                return Err(ResourceError::Limit(format!(
                    "rss={rss}B budget={ceiling}B"
                )));
            }
        }
        let prev = self.allocations.insert(name, bytes).unwrap_or(0);
        if bytes > prev {
            self.tracked_bytes
                .fetch_add(bytes - prev, Ordering::Relaxed);
        } else {
            // Overwriting a name with a smaller value must lower the total.
            self.tracked_bytes
                .fetch_sub(prev - bytes, Ordering::Relaxed);
        }
        if self.allocations.len() > self.limits.max_tracked_allocations {
            let total: u64 = self
                .allocations
                .values()
                .fold(0u64, |a, b| a.saturating_add(*b));
            self.allocations.clear();
            self.allocations.insert("__aggregated__".into(), total);
        }
        Ok(())
    }

    /// Drop a tracked allocation by name.
    pub fn release_allocation(&mut self, name: &str) {
        if let Some(bytes) = self.allocations.remove(name) {
            self.tracked_bytes.fetch_sub(bytes, Ordering::Relaxed);
        }
    }

    /// Whether the soft threshold has been crossed.
    pub fn should_compact(&self) -> Result<bool, ResourceError> {
        let max = self.limits.max_rss_bytes;
        if max == 0 {
            return Ok(false);
        }
        let rss = rss_bytes()?;
        Ok((rss as f32) >= (max as f32 * self.limits.soft_warn_fraction))
    }

    /// Run all registered cleanup hooks; returns bytes reclaimed.
    pub fn run_cleanup(&self) -> u64 {
        let (passes, reclaimed) = self.cleanup.run();
        self.passes.fetch_add(passes as u64, Ordering::Relaxed);
        self.reclaimed.fetch_add(reclaimed, Ordering::Relaxed);
        reclaimed
    }

    /// Current statistics snapshot.
    pub fn stats(&self) -> ResourceStats {
        let (rss, virtual_bytes) = memory_usage().unwrap_or((0, 0));
        ResourceStats {
            rss_bytes: rss,
            virtual_bytes,
            tracked_allocations_bytes: self.tracked_bytes.load(Ordering::Relaxed),
            tracked_allocation_count: self.allocations.len() as u32,
            cleanup_passes: self.passes.load(Ordering::Relaxed) as u32,
            reclaimed_bytes: self.reclaimed.load(Ordering::Relaxed),
        }
    }
}

/// Resident and virtual memory of the current process, in bytes.
///
/// Linux reads `/proc/self/status`; macOS probes `ps`; Windows probes
/// `Get-Process` via PowerShell. Parsers are pure and tested with
/// fixture output on every platform.
pub fn memory_usage() -> std::io::Result<(u64, u64)> {
    #[cfg(target_os = "linux")]
    {
        let body = std::fs::read_to_string("/proc/self/status")?;
        Ok(parse_status_memory(&body))
    }
    #[cfg(target_os = "macos")]
    {
        let pid = std::process::id().to_string();
        let out = run_probe("ps", &["-o", "rss=,vsz=", "-p", &pid])?;
        Ok(parse_ps_memory(&out))
    }
    #[cfg(windows)]
    {
        let script = format!(
            "$p = Get-Process -Id {}; $p.WorkingSet64; $p.PrivateMemorySize64",
            std::process::id()
        );
        let out = run_probe("powershell", &["-NoProfile", "-Command", &script])?;
        Ok(parse_byte_lines_memory(&out))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        Ok((0, 0))
    }
}

/// Run a probe command and return stdout (empty string on any failure).
#[cfg(any(target_os = "macos", windows))]
fn run_probe(program: &str, args: &[&str]) -> std::io::Result<String> {
    let output = std::process::Command::new(program).args(args).output()?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Ok(String::new())
    }
}

/// Parse Linux `/proc/self/status` `VmRSS:`/`VmSize:` (kB) into bytes.
#[allow(dead_code)] // Linux + tests on every platform
fn parse_status_memory(body: &str) -> (u64, u64) {
    let mut rss = 0u64;
    let mut virt = 0u64;
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            rss = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("VmSize:") {
            virt = parse_kb(rest);
        }
    }
    (rss, virt)
}

/// Parse macOS `ps -o rss=,vsz=` output (kB columns) into bytes.
#[allow(dead_code)] // macOS + tests on every platform
fn parse_ps_memory(out: &str) -> (u64, u64) {
    let mut numbers = out.split_whitespace().filter_map(|n| n.parse::<u64>().ok());
    let rss = numbers.next().unwrap_or(0) * 1024;
    let virt = numbers.next().unwrap_or(0) * 1024;
    (rss, virt)
}

/// Parse two bare byte counts (Windows `WorkingSet64`/`PrivateMemorySize64`).
#[allow(dead_code)] // Windows + tests on every platform
fn parse_byte_lines_memory(out: &str) -> (u64, u64) {
    let mut numbers = out.split_whitespace().filter_map(|n| n.parse::<u64>().ok());
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

/// Resident set size of the current process in bytes.
pub fn rss_bytes() -> std::io::Result<u64> {
    Ok(memory_usage()?.0)
}

#[allow(dead_code)] // Linux + tests on every platform
fn parse_kb(value: &str) -> u64 {
    value
        .split_whitespace()
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_and_releases_allocations() {
        let mut rm = ResourceManager::new(ResourceLimits::default());
        rm.track_allocation("page-cache", 1024).unwrap();
        assert_eq!(rm.stats().tracked_allocations_bytes, 1024);
        rm.release_allocation("page-cache");
        assert_eq!(rm.stats().tracked_allocations_bytes, 0);
    }

    #[test]
    fn parses_memory_probe_fixtures_from_all_platforms() {
        // Linux /proc/self/status (kB)
        let status = "Name:\tapp\nVmRSS:\t   20480 kB\nVmSize:\t 102400 kB\n";
        assert_eq!(parse_status_memory(status), (20480 * 1024, 102400 * 1024));

        // macOS ps -o rss=,vsz= (kB columns)
        assert_eq!(
            parse_ps_memory("  20480 102400\n"),
            (20480 * 1024, 102400 * 1024)
        );
        assert_eq!(parse_ps_memory(""), (0, 0));

        // Windows WorkingSet64 / PrivateMemorySize64 (bytes, one per line)
        assert_eq!(
            parse_byte_lines_memory("20971520\n104857600\n"),
            (20_971_520, 104_857_600)
        );
        assert_eq!(parse_byte_lines_memory(""), (0, 0));
    }

    #[test]
    fn limits_reject_over_budget() {
        let limits = ResourceLimits {
            max_rss_bytes: 1,
            hard_reclaim_fraction: 1.0,
            ..Default::default()
        };
        let mut rm = ResourceManager::new(limits);
        assert!(rm.track_allocation("big", u64::MAX).is_err());
    }
}
