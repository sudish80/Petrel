//! Petrel test & benchmark suite.
//!
//! Every result in this crate comes from executing a real workload:
//! IPC round-trips through the actual bus, filesystem operations on
//! real temp files, SQL against a real SQLite database, loopback TCP,
//! and so on. Things that cannot execute in the current environment
//! (OS-global GUI operations in a headless CLI process, TLS without a
//! TLS stack, …) are reported as `Skipped`/`Unsupported` with the
//! reason — never as fabricated passes.
//!
//! Entry points:
//! - [`runner::run_categories`] — the execution engine (independent
//!   categories, per-category timeout, panic isolation, cleanup).
//! - [`report::SuiteReport`] — JSON/CSV/HTML export + history.
//! - `petrel-bench` binary (src/main.rs) — the CLI runner.
//! - The dashboard example (`examples/bench-dashboard`) drives the same
//!   library from a Petrel window.

pub mod buildsys;
pub mod cpu_mem;
pub mod database;
pub mod events;
pub mod filesystem;
pub mod frontend;
pub mod ipc;
pub mod memory;
pub mod native;
pub mod network;
pub mod plugins_security;
pub mod report;
pub mod runner;
pub mod stability;
pub mod startup;
pub mod stats;
pub mod window;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde::{Deserialize, Serialize};

use stats::SampleStats;

/// Workload scale presets. Higher scales mean more iterations/data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Scale {
    Quick,
    Standard,
    Full,
}

impl Scale {
    pub fn as_str(&self) -> &'static str {
        match self {
            Scale::Quick => "quick",
            Scale::Standard => "standard",
            Scale::Full => "full",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Pass,
    Fail,
    Skipped,
    Unsupported,
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::Pass => "pass",
            Status::Fail => "fail",
            Status::Skipped => "skipped",
            Status::Unsupported => "unsupported",
        }
    }
}

/// One measured (or explicitly not-measured) benchmark result.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkResult {
    pub category: String,
    pub name: String,
    pub status: Status,
    /// Unit of the samples in `stats` (e.g. "ns/op", "MiB", "ops/s").
    pub unit: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<SampleStats>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl BenchmarkResult {
    pub fn pass(category: &str, name: &str, unit: &str, samples: Vec<f64>) -> Self {
        let stats = stats::compute(&samples);
        Self {
            category: category.into(),
            name: name.into(),
            status: Status::Pass,
            unit: unit.into(),
            stats: Some(stats),
            error: None,
            note: None,
        }
    }

    pub fn fail(category: &str, name: &str, error: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            name: name.into(),
            status: Status::Fail,
            unit: String::new(),
            stats: None,
            error: Some(error.into()),
            note: None,
        }
    }

    pub fn skipped(category: &str, name: &str, reason: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            name: name.into(),
            status: Status::Skipped,
            unit: String::new(),
            stats: None,
            error: None,
            note: Some(reason.into()),
        }
    }

    pub fn unsupported(category: &str, name: &str, reason: impl Into<String>) -> Self {
        Self {
            category: category.into(),
            name: name.into(),
            status: Status::Unsupported,
            unit: String::new(),
            stats: None,
            error: None,
            note: Some(reason.into()),
        }
    }

    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

/// Suite-wide configuration. All limits are explicit and configurable so
/// the suite can run on low-end hardware.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteConfig {
    pub scale: Scale,
    /// Concurrency for parallel IPC/filesystem workloads (clamped 1..=64).
    pub concurrency: usize,
    /// Stability/endurance loop duration in seconds.
    pub duration_secs: u64,
    /// Per-category timeout in seconds.
    pub timeout_secs: u64,
    /// Hard cap on any single in-memory payload (bytes).
    pub max_payload_bytes: usize,
}

impl Default for SuiteConfig {
    fn default() -> Self {
        Self {
            scale: Scale::Quick,
            concurrency: 4,
            duration_secs: 10,
            timeout_secs: 300,
            max_payload_bytes: 1024 * 1024,
        }
    }
}

impl SuiteConfig {
    /// Base iteration count for a workload, scaled by preset.
    /// `base` is the standard-scale count.
    pub fn iterations(&self, base: usize) -> usize {
        match self.scale {
            Scale::Quick => (base / 10).max(10),
            Scale::Standard => base,
            Scale::Full => base.saturating_mul(5),
        }
    }

    pub fn concurrency(&self) -> usize {
        self.concurrency.clamp(1, 64)
    }
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A unique temp directory for a workload. Caller removes it when done
/// (modules do so on both success and handled-error paths).
pub fn temp_dir(tag: &str) -> PathBuf {
    let n = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("petrel-bench-{}-{tag}-{n}", std::process::id()))
}

/// Time `count` iterations of `f`, returning per-op durations in ns.
pub fn timed_samples<F: FnMut()>(count: usize, mut f: F) -> Vec<f64> {
    let mut samples = Vec::with_capacity(count);
    for _ in 0..count {
        let start = Instant::now();
        f();
        samples.push(start.elapsed().as_nanos() as f64);
    }
    samples
}

/// Time one whole batch, returning elapsed nanoseconds.
pub fn timed_batch<F: FnMut()>(mut f: F) -> f64 {
    let start = Instant::now();
    f();
    start.elapsed().as_nanos() as f64
}

/// ns/op derived from a batch time and count, as a single-sample result.
pub fn ops_per_second(batch_ns: f64, count: usize) -> f64 {
    if batch_ns <= 0.0 || count == 0 {
        return 0.0;
    }
    count as f64 / (batch_ns / 1e9)
}

/// Environment metadata recorded alongside every report.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MachineInfo {
    pub os: String,
    pub arch: String,
    pub logical_cpus: usize,
    pub total_ram_bytes: u64,
    pub rustc_version: String,
    pub petrel_version: String,
}

pub fn machine_info() -> MachineInfo {
    let hw = petrel_runtime_core::DetectedHardware::detect();
    let rustc_version = std::process::Command::new("rustc")
        .arg("--version")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|_| "unknown".into());
    MachineInfo {
        os: std::env::consts::OS.into(),
        arch: std::env::consts::ARCH.into(),
        logical_cpus: hw.logical_cpus,
        total_ram_bytes: hw.total_ram_bytes,
        rustc_version,
        petrel_version: env!("CARGO_PKG_VERSION").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scale_multipliers() {
        let mut cfg = SuiteConfig::default();
        assert_eq!(cfg.iterations(1000), 100);
        cfg.scale = Scale::Standard;
        assert_eq!(cfg.iterations(1000), 1000);
        cfg.scale = Scale::Full;
        assert_eq!(cfg.iterations(1000), 5000);
        assert_eq!(cfg.iterations(5), 25);
        cfg.scale = Scale::Quick;
        assert_eq!(cfg.iterations(5), 10);
    }

    #[test]
    fn result_constructors() {
        let ok = BenchmarkResult::pass("ipc", "echo", "ns/op", vec![1.0, 2.0]);
        assert_eq!(ok.status, Status::Pass);
        assert_eq!(ok.stats.unwrap().count, 2);
        let bad = BenchmarkResult::fail("ipc", "echo", "boom");
        assert_eq!(bad.status, Status::Fail);
        assert_eq!(bad.error.as_deref(), Some("boom"));
        let skip = BenchmarkResult::skipped("window", "create", "no display");
        assert_eq!(skip.status, Status::Skipped);
        let uns = BenchmarkResult::unsupported("network", "https", "no tls stack");
        assert_eq!(uns.status, Status::Unsupported);
    }
}
