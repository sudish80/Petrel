//! Stability/endurance: continuous mixed workloads for a configured
//! duration, sampling RSS/CPU periodically and counting errors. The
//! run is bounded by `SuiteConfig::duration_secs` — use 3600/10800/
//! 21600/86400 for 1h/3h/6h/24h runs on suitable hardware.

use std::time::{Duration, Instant};

use petrel_ipc::{IpcBus, IpcRequest};
use serde_json::json;

use crate::cpu_mem::Sampler;
use crate::{temp_dir, BenchmarkResult, SuiteConfig};

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "stability";
    let mut results = Vec::new();

    let dir = temp_dir("stability");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return vec![BenchmarkResult::fail(category, "setup", e.to_string())];
    }
    let db_path = dir.join("stab.db");
    let conn = match rusqlite::Connection::open(&db_path) {
        Ok(c) => {
            let _ = c.execute(
                "CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v INTEGER)",
                [],
            );
            c
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&dir);
            return vec![BenchmarkResult::fail(category, "db_open", e.to_string())];
        }
    };

    let bus = IpcBus::default();
    let counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let counter2 = counter.clone();
    bus.on("echo", move |payload| {
        counter2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(payload.clone())
    });
    let event_counter = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
    let ec = event_counter.clone();
    bus.subscribe(std::sync::Arc::new(
        move |_e: &petrel_ipc::EventEnvelope| {
            ec.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        },
    ));

    let duration = Duration::from_secs(cfg.duration_secs.max(1));
    let deadline = Instant::now() + duration;
    let mut sampler = Sampler::new();
    let _ = sampler.sample();
    let start_rss = sampler.sample().rss_bytes;

    let mut ipc_ops = 0u64;
    let mut event_ops = 0u64;
    let mut db_ops = 0u64;
    let mut fs_ops = 0u64;
    let mut errors = 0u64;
    let mut rss_samples: Vec<f64> = Vec::new();
    let mut cpu_samples: Vec<f64> = Vec::new();
    let mut cycle = 0u64;

    while Instant::now() < deadline {
        cycle += 1;
        // IPC round-trip.
        let resp = bus.handle(IpcRequest {
            id: cycle,
            command: "echo".into(),
            payload: json!({ "cycle": cycle }),
        });
        if matches!(resp, petrel_ipc::IpcResponse::Ok { .. }) {
            ipc_ops += 1;
        } else {
            errors += 1;
        }
        // Event emission.
        bus.emit(petrel_ipc::EventEnvelope {
            name: "stab".into(),
            payload: json!(cycle),
            target: None,
        });
        event_ops += 1;
        // Database write+read.
        let key = format!("k{cycle}");
        let db_ok = conn
            .execute(
                "INSERT OR REPLACE INTO kv (k, v) VALUES (?1, ?2)",
                rusqlite::params![key, cycle as i64],
            )
            .is_ok()
            && conn
                .query_row(
                    "SELECT v FROM kv WHERE k = ?1",
                    rusqlite::params![key],
                    |r| r.get::<_, i64>(0),
                )
                .is_ok();
        if db_ok {
            db_ops += 1;
        } else {
            errors += 1;
        }
        // Filesystem write+read+delete.
        let file = dir.join("stab.tmp");
        let fs_ok = std::fs::write(&file, format!("cycle {cycle}")).is_ok()
            && std::fs::read(&file).is_ok()
            && std::fs::remove_file(&file).is_ok();
        if fs_ok {
            fs_ops += 1;
        } else {
            errors += 1;
        }

        if cycle.is_multiple_of(50) {
            let sample = sampler.sample();
            rss_samples.push(sample.rss_bytes as f64);
            cpu_samples.push(sample.cpu_percent);
        }
    }

    let end_rss = sampler.sample().rss_bytes;
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);

    let secs = duration.as_secs_f64();
    results.push(
        BenchmarkResult::pass(category, "endurance_cycles", "cycles", vec![cycle as f64])
            .with_note(format!("duration_secs={}", cfg.duration_secs)),
    );
    results.push(BenchmarkResult::pass(
        category,
        "endurance_ipc_ops",
        "ops",
        vec![ipc_ops as f64],
    ));
    results.push(BenchmarkResult::pass(
        category,
        "endurance_event_ops",
        "ops",
        vec![event_ops as f64],
    ));
    results.push(BenchmarkResult::pass(
        category,
        "endurance_db_ops",
        "ops",
        vec![db_ops as f64],
    ));
    results.push(BenchmarkResult::pass(
        category,
        "endurance_fs_ops",
        "ops",
        vec![fs_ops as f64],
    ));
    results.push(
        BenchmarkResult::pass(
            category,
            "endurance_ipc_throughput",
            "ops/s",
            vec![ipc_ops as f64 / secs],
        )
        .with_note(format!("errors during run: {errors}")),
    );
    if errors > 0 {
        results.push(BenchmarkResult::fail(
            category,
            "endurance_errors",
            format!("{errors} operation errors during endurance run"),
        ));
    }

    if !rss_samples.is_empty() {
        results.push(BenchmarkResult::pass(
            category,
            "endurance_rss_growth",
            "bytes",
            vec![end_rss.saturating_sub(start_rss) as f64],
        ));
        results.push(BenchmarkResult::pass(
            category,
            "endurance_rss_samples",
            "bytes",
            rss_samples,
        ));
    }
    if !cpu_samples.is_empty() {
        results.push(BenchmarkResult::pass(
            category,
            "endurance_cpu_percent",
            "%",
            cpu_samples,
        ));
    }

    // Post-run probe: a fresh IPC request still works (recovery/smoke).
    let probe = bus.handle(IpcRequest {
        id: 999_999,
        command: "echo".into(),
        payload: json!({ "after": "endurance" }),
    });
    let recovered = matches!(probe, petrel_ipc::IpcResponse::Ok { .. });
    results.push(BenchmarkResult::pass(
        category,
        "post_run_recovery_probe",
        "bool",
        vec![f64::from(recovered)],
    ));
    if !recovered {
        results.push(BenchmarkResult::fail(
            category,
            "post_run_recovery_probe_correctness",
            "IPC failed after endurance run",
        ));
    }
    results
}
