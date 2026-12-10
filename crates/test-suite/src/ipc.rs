//! IPC benchmarking against the real `IpcBus`, plus the
//! baseline-vs-custom comparison used by the comparison engine.
//!
//! Baseline implementation: a bare `IpcBus` with an allow-all
//! permission checker (no capability layer, no runtime).
//! Custom implementation: a full Petrel `Runtime` (builder, ACL
//! checker, core commands, resources) handling the same workload.

use std::sync::Arc;
use std::time::Instant;

use petrel_ipc::{IpcBus, IpcError, IpcRequest, IpcResponse, PermissionChecker};
use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::AppManifest;
use serde_json::{json, Value};

use crate::report::ComparisonRow;
use crate::{temp_dir, timed_samples, BenchmarkResult, SuiteConfig};

struct AllowAll;

impl PermissionChecker for AllowAll {
    fn check(&self, _command: &str, _payload: &Value) -> Result<(), IpcError> {
        Ok(())
    }
}

fn baseline_bus() -> IpcBus {
    let bus = IpcBus::new(Arc::new(AllowAll));
    bus.on("echo", |payload| Ok(payload.clone()));
    bus
}

fn custom_runtime() -> (petrel_runtime::Runtime, std::path::PathBuf) {
    let dir = temp_dir("ipc-custom");
    let runtime = Builder::new()
        .manifest(AppManifest {
            name: "bench-ipc".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.bench-ipc".into(),
            ..Default::default()
        })
        .profile(HardwareProfile::Ultralite)
        .data_dir(dir.clone())
        .build()
        .expect("custom runtime");
    runtime.on("echo", |payload| Ok(payload.clone()));
    (runtime, dir)
}

fn echo_request(id: u64, payload: Value) -> IpcRequest {
    IpcRequest {
        id,
        command: "echo".into(),
        payload,
    }
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "ipc";
    let mut results = Vec::new();
    let bus = baseline_bus();
    let small = json!({ "value": "hello" });

    // Single (repeated) request latency.
    let samples = timed_samples(cfg.iterations(10_000), || {
        let resp = bus.handle(echo_request(1, small.clone()));
        assert!(matches!(resp, IpcResponse::Ok { .. }));
    });
    results.push(BenchmarkResult::pass(
        category,
        "single_request_latency",
        "ns/op",
        samples,
    ));

    // Sequential throughput (100k at full scale).
    let seq = cfg.iterations(100_000);
    let start = Instant::now();
    let mut failures = 0usize;
    for i in 0..seq {
        if !matches!(
            bus.handle(echo_request(i as u64, small.clone())),
            IpcResponse::Ok { .. }
        ) {
            failures += 1;
        }
    }
    let seq_ops = seq as f64 / start.elapsed().as_secs_f64();
    if failures == 0 {
        results.push(BenchmarkResult::pass(
            category,
            "sequential_throughput",
            "ops/s",
            vec![seq_ops],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "sequential_throughput",
            format!("{failures} of {seq} requests failed"),
        ));
    }

    // Concurrent requests across threads sharing one bus.
    let workers = cfg.concurrency();
    let per_worker = (seq / workers).max(100);
    let bus = Arc::new(baseline_bus());
    let start = Instant::now();
    let handles: Vec<_> = (0..workers)
        .map(|w| {
            let bus = bus.clone();
            let small = small.clone();
            std::thread::spawn(move || {
                let mut failures = 0usize;
                for i in 0..per_worker {
                    let id = (w * per_worker + i) as u64;
                    if !matches!(
                        bus.handle(echo_request(id, small.clone())),
                        IpcResponse::Ok { .. }
                    ) {
                        failures += 1;
                    }
                }
                failures
            })
        })
        .collect();
    let mut failures = 0usize;
    for h in handles {
        failures += h.join().unwrap_or(1);
    }
    let total = workers * per_worker;
    let conc_ops = total as f64 / start.elapsed().as_secs_f64();
    if failures == 0 {
        results.push(
            BenchmarkResult::pass(category, "concurrent_throughput", "ops/s", vec![conc_ops])
                .with_note(format!("{workers} concurrent threads, {total} requests")),
        );
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "concurrent_throughput",
            format!("{failures} of {total} concurrent requests failed"),
        ));
    }

    // Payload-size scaling: serialization + handling at several sizes,
    // capped by the configured payload limit.
    for (label, size) in [
        ("small", 16usize),
        ("medium_10k", 10 * 1024),
        ("large_1m", 1024 * 1024),
    ] {
        if size > cfg.max_payload_bytes && label == "large_1m" {
            results.push(BenchmarkResult::skipped(
                category,
                &format!("payload_{label}"),
                format!(
                    "size {size} exceeds configured cap {}",
                    cfg.max_payload_bytes
                ),
            ));
            continue;
        }
        let payload = json!({ "data": "x".repeat(size) });
        let samples = timed_samples(cfg.iterations(1000).min(2000), || {
            let resp = bus.handle(echo_request(7, payload.clone()));
            assert!(matches!(resp, IpcResponse::Ok { .. }));
        });
        results.push(BenchmarkResult::pass(
            category,
            &format!("payload_{label}"),
            "ns/op",
            samples,
        ));
    }

    // Serialization overhead alone.
    let request = echo_request(42, json!({ "path": "/tmp/a.txt", "n": 1 }));
    let samples = timed_samples(cfg.iterations(100_000), || {
        let raw = serde_json::to_string(&request).unwrap();
        let back: IpcRequest = serde_json::from_str(&raw).unwrap();
        std::hint::black_box(back);
    });
    results.push(BenchmarkResult::pass(
        category,
        "serialize_deserialize_overhead",
        "ns/op",
        samples,
    ));

    // Error propagation: unknown commands must come back as Err values.
    let err_samples = timed_samples(cfg.iterations(10_000), || {
        let resp = bus.handle(IpcRequest {
            id: 5,
            command: "no:such:command".into(),
            payload: json!({}),
        });
        assert!(matches!(resp, IpcResponse::Err { .. }), "{resp:?}");
    });
    results.push(BenchmarkResult::pass(
        category,
        "unknown_command_error_latency",
        "ns/op",
        err_samples,
    ));

    // API-surface honesty: petrel-ipc is synchronous JSON; there is no
    // timeout, cancellation, or binary-payload facility to measure.
    results.push(BenchmarkResult::unsupported(
        category,
        "timeout_handling",
        "IpcBus::handle is synchronous with no timeout API in petrel-ipc",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "cancellation",
        "no cancellation token in petrel-ipc request handling",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "binary_payloads",
        "IpcRequest payload is serde_json::Value; binary must be base64-encoded by callers",
    ));
    results
}

/// Run identical workloads on the baseline (bare bus) and custom (full
/// Petrel runtime) implementations and diff them.
pub fn compare_implementations(cfg: &SuiteConfig) -> Vec<ComparisonRow> {
    let mut rows = Vec::new();
    let iters = cfg.iterations(10_000);
    let small = json!({ "value": "hello" });

    // Latency: median round-trip on each stack.
    let baseline = baseline_bus();
    let base_samples = timed_samples(iters, || {
        let _ = baseline.handle(echo_request(1, small.clone()));
    });
    let base_median = crate::stats::compute(&base_samples).median;

    let (runtime, dir) = custom_runtime();
    let custom_samples = timed_samples(iters, || {
        let _ = runtime.bus.handle(echo_request(1, small.clone()));
    });
    let custom_median = crate::stats::compute(&custom_samples).median;
    rows.push(ComparisonRow::new(
        "ipc_roundtrip_latency",
        "ns/op",
        base_median,
        custom_median,
    ));
    rows.push(ComparisonRow::new(
        "ipc_throughput_from_median",
        "ops/s",
        1e9 / base_median.max(1.0),
        1e9 / custom_median.max(1.0),
    ));
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);

    // Startup: bus construction vs full runtime build.
    let base_start_samples = timed_samples(cfg.iterations(1000), || {
        let _ = baseline_bus();
    });
    let dir2 = temp_dir("compare-startup");
    let custom_start_samples = timed_samples(cfg.iterations(100), || {
        let rt = Builder::new()
            .manifest(AppManifest {
                name: "bench-cmp".into(),
                version: "0.1.0".into(),
                identifier: "app.petrel.bench-cmp".into(),
                ..Default::default()
            })
            .profile(HardwareProfile::Ultralite)
            .data_dir(dir2.clone())
            .build()
            .expect("build");
        std::hint::black_box(rt.lifecycle());
    });
    let _ = std::fs::remove_dir_all(&dir2);
    rows.push(ComparisonRow::new(
        "startup_construction",
        "ns/op",
        crate::stats::compute(&base_start_samples).median,
        crate::stats::compute(&custom_start_samples).median,
    ));

    // Memory: process RSS delta while running each workload (same
    // process, sequential — indicative, labeled as such in the report
    // via the metric name).
    let mut sampler = crate::cpu_mem::Sampler::new();
    let before = sampler.sample().rss_bytes;
    for i in 0..10_000u64 {
        let _ = baseline.handle(echo_request(i, small.clone()));
    }
    let after_baseline = sampler.sample().rss_bytes;
    let (runtime2, dir3) = custom_runtime();
    for i in 0..10_000u64 {
        let _ = runtime2.bus.handle(echo_request(i, small.clone()));
    }
    let after_custom = sampler.sample().rss_bytes;
    drop(runtime2);
    let _ = std::fs::remove_dir_all(&dir3);
    rows.push(ComparisonRow::new(
        "rss_delta_10k_echo_baseline",
        "bytes",
        after_baseline.saturating_sub(before) as f64,
        after_custom.saturating_sub(after_baseline) as f64,
    ));
    rows
}
