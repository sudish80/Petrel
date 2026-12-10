//! Hand-rolled benchmark harness.
//!
//! Run with `cargo run --release -p petrel-benchmarks`.
//! Measurements use `std::time::Instant`; results are printed as a table.

use std::sync::Arc;
use std::time::{Duration, Instant};

use petrel_ipc::{EventEnvelope, IpcBus, IpcRequest, PermissionChecker};
use petrel_resource_manager::{ResourceLimits, ResourceManager};
use petrel_runtime_core::hardware::{HardwareProfile, ProfileSettings};
use petrel_security::{Capabilities, CapabilitySet};
use serde_json::json;

fn main() {
    println!("Petrel benchmark suite (run with --release for meaningful numbers)");
    println!(
        "{:<40} {:>10} {:>12} {:>12}",
        "benchmark", "iters", "ns/op", "ops/s"
    );
    println!("{}", "-".repeat(78));

    bench("ipc: request/response round-trip", 100_000, ipc_roundtrip);
    bench("ipc: batched event delivery", 100_000, ipc_batched_events);
    bench("ipc: envelope serialize+parse", 1_000_000, envelope_serde);
    bench("security: authorize flat", 1_000_000, security_authorize);
    bench("resources: stats() overhead", 1_000_000, resource_stats);
    bench(
        "hardware: profile settings build",
        1_000_000,
        profile_settings,
    );
    bench("runtime: builder construction", 200, runtime_build);
}

fn bench(name: &str, iters: usize, mut f: impl FnMut()) {
    // warmup
    for _ in 0..iters.min(1000) {
        f();
    }
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    let elapsed = start.elapsed();
    let per_op = elapsed.as_nanos() as f64 / iters as f64;
    println!(
        "{name:<40} {iters:>10} {per_op:>12.1} {:>12.0}",
        1e9 / per_op
    );
}

fn allow_all() -> Arc<dyn PermissionChecker> {
    struct AllowAll;
    impl PermissionChecker for AllowAll {
        fn check(&self, _c: &str, _p: &serde_json::Value) -> Result<(), petrel_ipc::IpcError> {
            Ok(())
        }
    }
    Arc::new(AllowAll)
}

fn ipc_roundtrip() {
    let bus = IpcBus::new(allow_all());
    bus.on("echo", |payload| Ok(payload.clone()));
    let request = IpcRequest {
        id: 1,
        command: "echo".into(),
        payload: json!({ "value": "hello" }),
    };
    let _ = bus.handle(request);
}

fn ipc_batched_events() {
    let bus = IpcBus::new(allow_all());
    bus.enable_batching(64);
    let event = EventEnvelope {
        name: "tick".into(),
        payload: json!(1),
        target: None,
    };
    bus.emit(event.clone());
    bus.emit(event.clone());
    bus.emit(event.clone());
    bus.flush();
}

fn envelope_serde() {
    let request = IpcRequest {
        id: 42,
        command: "fs:read_text_file".into(),
        payload: json!({ "path": "/tmp/a.txt" }),
    };
    let raw = serde_json::to_string(&request).unwrap();
    let _: IpcRequest = serde_json::from_str(&raw).unwrap();
}

fn security_authorize() {
    let set = CapabilitySet {
        permissions: [
            "fs:read",
            "fs:write",
            "fs:remove",
            "process:spawn",
            "app:meta",
            "app:info",
        ]
        .into_iter()
        .map(str::to_string)
        .collect(),
        scopes: vec![],
        description: None,
    };
    let caps: Capabilities = set.into();
    let _ = caps.authorize_flat("fs:read");
}

fn resource_stats() {
    let rm = ResourceManager::new(ResourceLimits::default());
    let _ = rm.stats();
}

fn profile_settings() {
    let _ = ProfileSettings::for_profile(HardwareProfile::Ultralite);
}

fn runtime_build() {
    let _ = petrel_runtime::Builder::new()
        .profile(HardwareProfile::Ultralite)
        .build()
        .expect("runtime build");
}

#[allow(dead_code)]
fn format_duration(d: Duration) -> String {
    format!("{d:?}")
}
