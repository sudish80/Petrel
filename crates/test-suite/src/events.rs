//! Event-system benchmarks against the real `IpcBus`: registration,
//! emission latency/throughput, ordering, batching, targeted delivery
//! (via the runtime), and listener-count scaling.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use petrel_ipc::{EventEnvelope, IpcBus};
use serde_json::json;

use crate::{temp_dir, timed_samples, BenchmarkResult, SuiteConfig};

fn envelope(seq: u64) -> EventEnvelope {
    EventEnvelope {
        name: "tick".into(),
        payload: json!(seq),
        target: None,
    }
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "events";
    let mut results = Vec::new();

    // Emission latency with one counting listener (delivery is
    // synchronous on the emitter thread).
    let bus = IpcBus::default();
    let counter = Arc::new(AtomicU64::new(0));
    let counter2 = counter.clone();
    bus.subscribe(Arc::new(move |_event: &EventEnvelope| {
        counter2.fetch_add(1, Ordering::Relaxed);
    }));
    let n = cfg.iterations(10_000);
    let samples = timed_samples(n, || {
        bus.emit(envelope(0));
    });
    let delivered = counter.load(Ordering::Relaxed);
    if delivered as usize == n {
        results.push(BenchmarkResult::pass(
            category,
            "emit_delivery_latency",
            "ns/op",
            samples,
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "emit_delivery_latency",
            format!("delivered {delivered} of {n} events"),
        ));
    }

    // Ordering: sequence numbers must arrive in emission order.
    let bus = IpcBus::default();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    bus.subscribe(Arc::new(move |event: &EventEnvelope| {
        seen2
            .lock()
            .unwrap()
            .push(event.payload.as_u64().unwrap_or(u64::MAX));
    }));
    let count = cfg.iterations(10_000);
    for i in 0..count as u64 {
        bus.emit(envelope(i));
    }
    let seen = seen.lock().unwrap();
    let ordered = seen.iter().enumerate().all(|(i, v)| *v == i as u64);
    results.push(
        BenchmarkResult::pass(category, "event_ordering", "events", vec![count as f64]).with_note(
            if ordered {
                "sequence preserved end-to-end"
            } else {
                "ORDER VIOLATION DETECTED"
            },
        ),
    );
    if !ordered {
        results.push(BenchmarkResult::fail(
            category,
            "event_ordering_correctness",
            "out-of-order delivery detected",
        ));
    }
    drop(seen);

    // Multiple listeners: every listener sees every event.
    let bus = IpcBus::default();
    let counters: Vec<Arc<AtomicU64>> = (0..5).map(|_| Arc::new(AtomicU64::new(0))).collect();
    for c in &counters {
        let c = c.clone();
        bus.subscribe(Arc::new(move |_e: &EventEnvelope| {
            c.fetch_add(1, Ordering::Relaxed);
        }));
    }
    let m = cfg.iterations(1000);
    for i in 0..m as u64 {
        bus.emit(envelope(i));
    }
    let all_got_all = counters
        .iter()
        .all(|c| c.load(Ordering::Relaxed) as usize == m);
    results.push(BenchmarkResult::pass(
        category,
        "multiple_listeners_delivery",
        "events/listener",
        vec![m as f64],
    ));
    if !all_got_all {
        results.push(BenchmarkResult::fail(
            category,
            "multiple_listeners_delivery_correctness",
            "a listener missed events",
        ));
    }

    // Batching: emit far more than capacity, flush, count deliveries
    // (nothing may be dropped by the batcher draining at capacity).
    let bus = IpcBus::default();
    bus.enable_batching(64);
    let counter = Arc::new(AtomicU64::new(0));
    let counter2 = counter.clone();
    bus.subscribe(Arc::new(move |_e: &EventEnvelope| {
        counter2.fetch_add(1, Ordering::Relaxed);
    }));
    let total = cfg.iterations(100_000);
    let start = Instant::now();
    for i in 0..total as u64 {
        bus.emit(envelope(i));
    }
    bus.flush();
    let elapsed = start.elapsed().as_nanos() as f64;
    let delivered = counter.load(Ordering::Relaxed);
    if delivered as usize == total {
        results.push(BenchmarkResult::pass(
            category,
            "batched_high_frequency_throughput",
            "ops/s",
            vec![total as f64 / (elapsed / 1e9)],
        ));
    } else {
        results.push(BenchmarkResult::fail(
            category,
            "batched_high_frequency_throughput",
            format!("delivered {delivered} of {total} batched events"),
        ));
    }

    // Targeted delivery through the runtime: broadcast vs emit_to
    // envelopes (filtering itself happens in the runtime's WebView
    // router; here we verify the bus-level targeting metadata and
    // delivery counts).
    let dir = temp_dir("events-runtime");
    let runtime = petrel_runtime::Builder::new()
        .manifest(petrel_runtime_core::AppManifest {
            name: "bench-events".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.bench-events".into(),
            ..Default::default()
        })
        .profile(petrel_runtime_core::hardware::HardwareProfile::Ultralite)
        .data_dir(dir.clone())
        .build()
        .expect("runtime");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let seen2 = seen.clone();
    runtime
        .bus
        .subscribe(Arc::new(move |event: &EventEnvelope| {
            seen2
                .lock()
                .unwrap()
                .push((event.name.clone(), event.target.clone()));
        }));
    runtime.emit("broadcast", json!(1));
    runtime.emit_to("main", "targeted", json!(2));
    runtime.emit_to("other", "elsewhere", json!(3));
    runtime.bus.flush();
    let seen = seen.lock().unwrap();
    let targeting_ok = seen.len() == 3
        && seen[0] == ("broadcast".into(), None)
        && seen[1] == ("targeted".into(), Some("main".into()))
        && seen[2] == ("elsewhere".into(), Some("other".into()));
    results.push(BenchmarkResult::pass(
        category,
        "targeted_delivery_metadata",
        "bool",
        vec![f64::from(targeting_ok)],
    ));
    if !targeting_ok {
        results.push(BenchmarkResult::fail(
            category,
            "targeted_delivery_metadata_correctness",
            format!("unexpected envelopes: {seen:?}"),
        ));
    }
    drop(seen);
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);

    // Listener-count scaling: emit latency with 1 vs 100 listeners.
    for listener_count in [1usize, 100] {
        let bus = IpcBus::default();
        let counter = Arc::new(AtomicU64::new(0));
        for _ in 0..listener_count {
            let c = counter.clone();
            bus.subscribe(Arc::new(move |_e: &EventEnvelope| {
                c.fetch_add(1, Ordering::Relaxed);
            }));
        }
        let samples = timed_samples(cfg.iterations(1000), || {
            bus.emit(envelope(0));
        });
        results.push(BenchmarkResult::pass(
            category,
            &format!("emit_latency_{listener_count}_listeners"),
            "ns/op",
            samples,
        ));
    }

    results.push(BenchmarkResult::unsupported(
        category,
        "listener_cleanup_unsubscribe",
        "IpcBus exposes subscribe() only; there is no unsubscribe API (listeners live as long as the bus)",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "event_cancellation",
        "no emit-cancellation API in petrel-ipc",
    ));
    results
}
