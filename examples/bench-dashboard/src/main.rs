//! Petrel benchmark dashboard.
//!
//! A Petrel window that:
//! - polls live CPU/RAM samples from Rust once per second,
//! - runs a quick subset of the real benchmark suite on a worker
//!   thread (`run_suite` → poll `suite_status`),
//! - renders results as a table + canvas bar chart,
//! - exports the last run as JSON/CSV/HTML via `export_results`.

use std::sync::{Arc, Mutex};

use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::AppManifest;
use petrel_test_suite::cpu_mem::Sampler;
use petrel_test_suite::{BenchmarkResult, SuiteConfig};
use petrel_window_manager::WindowOptions;
use serde_json::json;
use tao::event_loop::EventLoop;

fn main() {
    let html = include_str!("../ui/index.html");
    let data_dir = std::env::temp_dir().join("petrel-bench-dashboard");

    let runtime = Builder::new()
        .manifest(AppManifest {
            name: "petrel-bench-dashboard".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.bench-dashboard".into(),
            ..Default::default()
        })
        .profile(HardwareProfile::Balanced)
        .data_dir(data_dir.clone())
        .build()
        .expect("failed to build runtime");

    // Live resource sampling (stateful delta sampler behind a mutex).
    let sampler = Arc::new(Mutex::new(Sampler::new()));
    {
        let sampler = sampler.clone();
        runtime.on("sample", move |_| {
            let sample = sampler.lock().expect("sampler lock").sample();
            Ok(json!({
                "cpu_percent": sample.cpu_percent,
                "rss_bytes": sample.rss_bytes,
                "virtual_bytes": sample.virtual_bytes,
            }))
        });
    }

    // Async suite runs: worker thread fills `suite_results`, the
    // frontend polls `suite_status`.
    let suite_results: Arc<Mutex<Option<Vec<BenchmarkResult>>>> = Arc::new(Mutex::new(None));
    let suite_running = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let results = suite_results.clone();
        let running = suite_running.clone();
        runtime.on("run_suite", move |_| {
            if running.swap(true, std::sync::atomic::Ordering::SeqCst) {
                return Ok(json!({ "started": false, "reason": "already running" }));
            }
            let results = results.clone();
            let running = running.clone();
            std::thread::spawn(move || {
                let config = SuiteConfig::default();
                let results_vec = petrel_test_suite::runner::run_quick_subset(&config);
                *results.lock().expect("results lock") = Some(results_vec);
                running.store(false, std::sync::atomic::Ordering::SeqCst);
            });
            Ok(json!({ "started": true }))
        });
    }
    {
        let results = suite_results.clone();
        let running = suite_running.clone();
        runtime.on("suite_status", move |_| {
            let running = running.load(std::sync::atomic::Ordering::SeqCst);
            let guard = results.lock().expect("results lock");
            match (&*guard, running) {
                (Some(vec), false) => Ok(json!({
                    "done": true,
                    "running": false,
                    "results": vec,
                })),
                _ => Ok(json!({ "done": false, "running": running })),
            }
        });
    }

    // Export the last completed run to disk (JSON/CSV/HTML + history).
    {
        let results = suite_results.clone();
        let out_dir = data_dir.join("reports");
        runtime.on("export_results", move |_| {
            let guard = results.lock().expect("results lock");
            let Some(results_vec) = &*guard else {
                return Ok(json!({ "exported": false, "reason": "no completed run yet" }));
            };
            let report = petrel_test_suite::report::SuiteReport::new(
                SuiteConfig::default(),
                results_vec.clone(),
            );
            report
                .write_outputs(&out_dir)
                .map_err(|e| petrel_ipc::IpcError::command("export_results", e.to_string()))?;
            Ok(json!({
                "exported": true,
                "dir": out_dir.display().to_string(),
            }))
        });
    }

    let event_loop = EventLoop::new();
    runtime
        .create_window(
            &event_loop,
            "main",
            WindowOptions {
                title: "Petrel Bench".into(),
                width: 1280.0,
                height: 800.0,
                ..Default::default()
            },
            html.to_string(),
        )
        .expect("failed to create window");

    runtime.run(event_loop);
}
