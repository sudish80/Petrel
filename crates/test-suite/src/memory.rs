//! Memory benchmarking: process RSS (via the resource-manager probes),
//! tracked-allocation accounting, peak (VmHWM), growth during repeated
//! workloads, and per-plugin tracked allocations.

use petrel_ipc::{IpcBus, IpcRequest};
use petrel_resource_manager::{ResourceLimits, ResourceManager};
use serde_json::json;

use crate::cpu_mem::Sampler;
use crate::{timed_batch, BenchmarkResult, SuiteConfig};

fn rss_now() -> u64 {
    petrel_resource_manager::memory_usage()
        .map(|(rss, _)| rss)
        .unwrap_or(0)
}

fn peak_rss_bytes() -> u64 {
    // Linux VmHWM is the kernel-tracked peak RSS.
    if let Ok(body) = std::fs::read_to_string("/proc/self/status") {
        for line in body.lines() {
            if let Some(rest) = line.strip_prefix("VmHWM:") {
                let kb: u64 = rest
                    .split_whitespace()
                    .next()
                    .and_then(|n| n.parse().ok())
                    .unwrap_or(0);
                return kb * 1024;
            }
        }
    }
    rss_now()
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "memory";
    let mut results = Vec::new();

    // Initial (process-start-ish) RSS and peak so far.
    let mut sampler = Sampler::new();
    let first = sampler.sample();
    results.push(BenchmarkResult::pass(
        category,
        "initial_rss",
        "bytes",
        vec![first.rss_bytes as f64],
    ));
    results.push(BenchmarkResult::pass(
        category,
        "peak_rss_vmHWM",
        "bytes",
        vec![peak_rss_bytes() as f64],
    ));

    // Idle: RSS across a short sleep.
    let before_idle = rss_now();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let after_idle = rss_now();
    results.push(BenchmarkResult::pass(
        category,
        "idle_rss_delta_200ms",
        "bytes",
        vec![after_idle.saturating_sub(before_idle) as f64],
    ));

    // Tracked-allocation accounting correctness + overhead.
    let mut rm = ResourceManager::new(ResourceLimits::default());
    let track_samples = crate::timed_samples(cfg.iterations(1000), || {
        let _ = rm.track_allocation("bench-page", 4096);
        rm.release_allocation("bench-page");
    });
    results.push(BenchmarkResult::pass(
        category,
        "tracked_allocate_release",
        "ns/op",
        track_samples,
    ));
    let stats_after = rm.stats();
    results.push(BenchmarkResult::pass(
        category,
        "tracked_bytes_after_release",
        "bytes",
        vec![stats_after.tracked_allocations_bytes as f64],
    ));
    if stats_after.tracked_allocations_bytes != 0 {
        results.push(BenchmarkResult::fail(
            category,
            "tracked_bytes_leak_check",
            format!(
                "tracked bytes not zero after release: {}",
                stats_after.tracked_allocations_bytes
            ),
        ));
    }

    // RSS during an IPC workload (delta around 10k round-trips).
    let bus = IpcBus::default();
    bus.on("echo", |payload| Ok(payload.clone()));
    let before = rss_now();
    let n = cfg.iterations(10_000);
    for i in 0..n as u64 {
        let _ = bus.handle(IpcRequest {
            id: i,
            command: "echo".into(),
            payload: json!({ "value": "x".repeat(64) }),
        });
    }
    let after = rss_now();
    results.push(BenchmarkResult::pass(
        category,
        "rss_delta_during_ipc_workload",
        "bytes",
        vec![after.saturating_sub(before) as f64],
    ));

    // RSS growth over repeated allocate/release cycles (leak signal:
    // monotonic growth across rounds would show up here).
    let mut growth_samples = Vec::new();
    let mut previous = rss_now();
    for _round in 0..5 {
        let mut blocks: Vec<Vec<u8>> = Vec::new();
        for _ in 0..100 {
            blocks.push(vec![0xABu8; 64 * 1024]);
        }
        std::hint::black_box(&blocks);
        drop(blocks);
        // Force allocator return paths to settle a little.
        std::thread::sleep(std::time::Duration::from_millis(10));
        let now = rss_now();
        growth_samples.push(now.saturating_sub(previous) as f64);
        previous = now;
    }
    results.push(BenchmarkResult::pass(
        category,
        "rss_delta_per_alloc_release_round",
        "bytes",
        growth_samples,
    ));

    // Per-plugin tracked allocations, using plugin names as track keys.
    let mut rm = ResourceManager::new(ResourceLimits::default());
    for (plugin, bytes) in [
        ("filesystem", 64 * 1024u64),
        ("clipboard", 4 * 1024),
        ("dialog", 4 * 1024),
        ("process", 32 * 1024),
        ("notification", 2 * 1024),
        ("shortcut", 2 * 1024),
    ] {
        let _ = rm.track_allocation(plugin, bytes);
    }
    let per_plugin = rm.stats().tracked_allocations_bytes;
    results.push(BenchmarkResult::pass(
        category,
        "tracked_bytes_six_plugins_simulated",
        "bytes",
        vec![per_plugin as f64],
    ));

    // Virtual memory footprint.
    results.push(BenchmarkResult::pass(
        category,
        "virtual_memory_size",
        "bytes",
        vec![sampler.sample().virtual_bytes as f64],
    ));

    // Timed batch sanity: stats() overhead already covered in the
    // original benchmarks crate; here we measure it under suite scale.
    let rm = ResourceManager::new(ResourceLimits::default());
    let _ = timed_batch(|| {
        for _ in 0..1000 {
            std::hint::black_box(rm.stats());
        }
    });
    results
}
