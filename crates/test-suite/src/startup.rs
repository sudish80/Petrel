//! Lifecycle and startup/shutdown benchmarking: real `Builder::build`
//! cycles, first-IPC latency, plugin lifecycle via the registry, and
//! startup under synthetic CPU/memory pressure.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::Instant;

use petrel_ipc::{IpcRequest, IpcResponse};
use petrel_plugin_system::{Plugin, PluginContext, PluginRegistry};
use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::lifecycle::{LifecycleEvent, LifecycleState};
use petrel_runtime_core::AppManifest;
use serde_json::json;

use crate::{temp_dir, timed_samples, BenchmarkResult, SuiteConfig};

fn test_manifest() -> AppManifest {
    AppManifest {
        name: "bench-app".into(),
        version: "0.1.0".into(),
        identifier: "app.petrel.bench".into(),
        ..Default::default()
    }
}

fn build_runtime(dir: &std::path::Path) -> petrel_runtime::Runtime {
    Builder::new()
        .manifest(test_manifest())
        .profile(HardwareProfile::Ultralite)
        .data_dir(dir.to_path_buf())
        .build()
        .expect("bench runtime build")
}

struct CountingPlugin {
    name: &'static str,
    deps: &'static [&'static str],
    cleanups: Arc<AtomicU32>,
}

impl Plugin for CountingPlugin {
    fn name(&self) -> &str {
        self.name
    }
    fn version(&self) -> &str {
        "0.1.0"
    }
    fn dependencies(&self) -> &[&'static str] {
        self.deps
    }
    fn cleanup(&mut self) {
        self.cleanups.fetch_add(1, Ordering::SeqCst);
    }
}

pub fn run_lifecycle(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "lifecycle";
    let mut results = Vec::new();

    // Transition-table validity count over the full 5x5 state matrix.
    let states = [
        LifecycleState::Starting,
        LifecycleState::Running,
        LifecycleState::Suspended,
        LifecycleState::Stopping,
        LifecycleState::Stopped,
    ];
    let valid = states
        .iter()
        .map(|from| states.iter().filter(|to| from.can_transition(**to)).count())
        .sum::<usize>();
    results.push(BenchmarkResult::pass(
        category,
        "transition_table_valid_count",
        "transitions",
        vec![valid as f64],
    ));

    // Canonical sequence Starting -> Running -> Suspended -> Running ->
    // Stopping -> Stopped must be fully valid.
    let sequence = [
        LifecycleState::Starting,
        LifecycleState::Running,
        LifecycleState::Suspended,
        LifecycleState::Running,
        LifecycleState::Stopping,
        LifecycleState::Stopped,
    ];
    let sequence_ok = sequence.windows(2).all(|w| w[0].can_transition(w[1]));
    let event_states_ok = [
        LifecycleEvent::Initialized.state() == LifecycleState::Starting,
        LifecycleEvent::Started.state() == LifecycleState::Running,
        LifecycleEvent::Shutdown.state() == LifecycleState::Stopped,
    ]
    .into_iter()
    .all(|b| b);
    results.push(
        BenchmarkResult::pass(
            category,
            "canonical_lifecycle_sequence",
            "bool",
            vec![f64::from(sequence_ok && event_states_ok)],
        )
        .with_note("1.0 = Starting→Running→Suspended→Running→Stopping→Stopped all valid"),
    );
    if !sequence_ok || !event_states_ok {
        results.push(BenchmarkResult::fail(
            category,
            "canonical_lifecycle_sequence_check",
            "lifecycle transition table rejected the canonical sequence",
        ));
    }

    // Build + drop cycles (construction and teardown of a full runtime).
    let dir = temp_dir("lifecycle-build");
    let samples = timed_samples(cfg.iterations(100), || {
        let runtime = build_runtime(&dir);
        std::hint::black_box(runtime.lifecycle());
        drop(runtime);
    });
    results.push(BenchmarkResult::pass(
        category,
        "runtime_build_drop_cycle",
        "ns/op",
        samples,
    ));

    // Fresh runtime starts in Starting, with the requested profile.
    let runtime = build_runtime(&dir);
    let initial_ok = runtime.lifecycle() == LifecycleState::Starting
        && runtime.profile().profile == HardwareProfile::Ultralite;
    results.push(BenchmarkResult::pass(
        category,
        "initial_lifecycle_and_profile",
        "bool",
        vec![f64::from(initial_ok)],
    ));

    // Plugin lifecycle through the real registry: dependency-ordered
    // init, exactly-once cleanup.
    let cleanups = Arc::new(AtomicU32::new(0));
    let ctx = PluginContext {
        data_dir: dir.clone(),
        config_dir: dir.clone(),
        config: None,
    };
    let mut registry = PluginRegistry::new(ctx);
    registry
        .register(Box::new(CountingPlugin {
            name: "base",
            deps: &[],
            cleanups: cleanups.clone(),
        }))
        .unwrap();
    registry
        .register(Box::new(CountingPlugin {
            name: "dependent",
            deps: &["base"],
            cleanups: cleanups.clone(),
        }))
        .unwrap();
    let init_samples = timed_samples(cfg.iterations(100).min(200), || {
        // Registration is consumed by initialize_all; measure a fresh
        // registry each iteration via a single-plugin registry instead.
        let cleanups2 = cleanups.clone();
        let mut reg = PluginRegistry::new(PluginContext {
            data_dir: dir.clone(),
            config_dir: dir.clone(),
            config: None,
        });
        reg.register(Box::new(CountingPlugin {
            name: "solo",
            deps: &[],
            cleanups: cleanups2,
        }))
        .unwrap();
        reg.initialize_all().unwrap();
        reg.cleanup_all();
    });
    results.push(BenchmarkResult::pass(
        category,
        "plugin_register_init_cleanup",
        "ns/op",
        init_samples,
    ));

    // Exactly-once semantics: two cleanup_all calls must clean each of
    // the two registered plugins exactly once (delta == 2).
    let before = cleanups.load(Ordering::SeqCst);
    registry.initialize_all().unwrap();
    registry.cleanup_all();
    registry.cleanup_all();
    let delta = cleanups.load(Ordering::SeqCst) - before;
    if delta == 2 {
        results.push(BenchmarkResult::pass(
            category,
            "plugin_cleanup_exactly_once_per_plugin",
            "cleanups",
            vec![delta as f64],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "plugin_cleanup_exactly_once_per_plugin",
            format!("expected cleanup delta 2, got {delta}"),
        ));
    }
    let _ = std::fs::remove_dir_all(&dir);
    results
}

pub fn run_startup(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "startup";
    let mut results = Vec::new();
    let dir = temp_dir("startup");

    // First build in this process vs warm builds — reported separately
    // so "cold" is not conflated with steady-state.
    let first_start = Instant::now();
    let first_runtime = build_runtime(&dir);
    let first_ns = first_start.elapsed().as_nanos() as f64;
    results.push(
        BenchmarkResult::pass(category, "first_build_in_process", "ns", vec![first_ns])
            .with_note("first Builder::build in this process (cold-ish)"),
    );

    // Time to first IPC response on that first runtime.
    let ipc_start = Instant::now();
    let response = first_runtime.bus.handle(IpcRequest {
        id: 1,
        command: "app:version".into(),
        payload: json!({}),
    });
    let first_ipc_ns = ipc_start.elapsed().as_nanos() as f64;
    assert!(matches!(response, IpcResponse::Ok { .. }));
    results.push(BenchmarkResult::pass(
        category,
        "first_ipc_response",
        "ns",
        vec![first_ipc_ns],
    ));
    drop(first_runtime);

    // Warm builds.
    let warm = timed_samples(cfg.iterations(100), || {
        let runtime = build_runtime(&dir);
        std::hint::black_box(runtime.profile().profile);
    });
    results.push(BenchmarkResult::pass(
        category,
        "warm_builder_build",
        "ns/op",
        warm,
    ));

    // Backend initialization components measured separately:
    // hardware detection + profile settings + IPC bus construction.
    let backend = timed_samples(cfg.iterations(1000), || {
        let hw = petrel_runtime_core::DetectedHardware::detect();
        let settings =
            petrel_runtime_core::hardware::ProfileSettings::for_profile(hw.default_profile());
        std::hint::black_box(settings);
    });
    results.push(BenchmarkResult::pass(
        category,
        "backend_init_detect_and_profile",
        "ns/op",
        backend,
    ));

    // Frontend init cannot run without a live WebView in this process;
    // the dashboard app measures it interactively. Report honestly.
    results.push(BenchmarkResult::skipped(
        category,
        "frontend_initialization",
        "requires a live WebView (event loop); not measurable in the headless runner",
    ));
    results.push(BenchmarkResult::skipped(
        category,
        "time_to_first_window",
        "requires a live event loop/display; window creation latency is covered by the window module queue tests",
    ));
    results.push(BenchmarkResult::skipped(
        category,
        "time_to_interactive",
        "requires a live WebView; measured interactively in the dashboard app",
    ));

    // Shutdown: drop a built runtime.
    let shutdown_samples = timed_samples(cfg.iterations(100), || {
        let runtime = build_runtime(&dir);
        drop(runtime);
    });
    // build+drop measured above includes build; isolate drop by
    // timing drop of a pre-built runtime via channel handoff is
    // overkill — report build+drop and label it precisely.
    results.push(BenchmarkResult::pass(
        category,
        "build_plus_drop_cycle",
        "ns/op",
        shutdown_samples,
    ));

    // Repeated startup/shutdown cycles completed without error.
    let cycles = cfg.iterations(100);
    let mut failures = 0usize;
    for _ in 0..cycles {
        let runtime = Builder::new()
            .manifest(test_manifest())
            .profile(HardwareProfile::Ultralite)
            .data_dir(dir.clone())
            .build();
        match runtime {
            Ok(rt) => {
                let resp = rt.bus.handle(IpcRequest {
                    id: 9,
                    command: "app:version".into(),
                    payload: json!({}),
                });
                if !matches!(resp, IpcResponse::Ok { .. }) {
                    failures += 1;
                }
            }
            Err(_) => failures += 1,
        }
    }
    results.push(
        BenchmarkResult::pass(
            category,
            "repeated_start_stop_cycles",
            "cycles",
            vec![cycles as f64],
        )
        .with_note(format!("failures during cycles: {failures}")),
    );
    if failures > 0 {
        results.push(BenchmarkResult::fail(
            category,
            "repeated_start_stop_cycles_failures",
            format!("{failures} of {cycles} cycles failed"),
        ));
    }

    // Startup under CPU + memory pressure: background spinners and a
    // 32 MiB allocation held while building.
    let stop = Arc::new(AtomicBool::new(false));
    let mut handles = Vec::new();
    for _ in 0..cfg.concurrency().min(4) {
        let stop = stop.clone();
        handles.push(std::thread::spawn(move || {
            let mut acc = 0u64;
            while !stop.load(Ordering::Relaxed) {
                for i in 0..10_000u64 {
                    acc = acc.wrapping_add(i ^ (acc >> 7));
                }
            }
            acc
        }));
    }
    let pressure_hog = vec![0xABu8; 32 * 1024 * 1024];
    std::hint::black_box(&pressure_hog);
    let pressured = timed_samples(cfg.iterations(20).max(10), || {
        let runtime = build_runtime(&dir);
        std::hint::black_box(runtime.lifecycle());
    });
    stop.store(true, Ordering::Relaxed);
    for h in handles {
        let _ = h.join();
    }
    results.push(BenchmarkResult::pass(
        category,
        "builder_build_under_cpu_memory_pressure",
        "ns/op",
        pressured,
    ));

    let _ = std::fs::remove_dir_all(&dir);
    results
}
