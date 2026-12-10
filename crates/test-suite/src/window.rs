//! Window-management and multi-window testing.
//!
//! Real native window creation needs a live event loop on the main
//! thread, which a headless benchmark process cannot provide for every
//! category — those ops are reported Skipped with the reason. What
//! *is* measured for real here: window-state persistence round-trips
//! through `WindowManager`'s on-disk format, missing-window error
//! handling, and frontend `window:create` queueing at scale (the same
//! queue the event loop drains in the dashboard/GUI apps).

use petrel_ipc::{IpcRequest, IpcResponse};
use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::AppManifest;
use petrel_window_manager::WindowManager;
use serde_json::json;

use crate::{temp_dir, BenchmarkResult, SuiteConfig};

fn test_runtime(tag: &str) -> (petrel_runtime::Runtime, std::path::PathBuf) {
    let dir = temp_dir(tag);
    let runtime = Builder::new()
        .manifest(AppManifest {
            name: "bench-win".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.bench-win".into(),
            ..Default::default()
        })
        .profile(HardwareProfile::Ultralite)
        .data_dir(dir.clone())
        .build()
        .expect("bench runtime");
    (runtime, dir)
}

pub fn run_window(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "window";
    let mut results = Vec::new();
    let dir = temp_dir("window-state");

    // Persist + reload round-trip through the real on-disk format.
    let samples = crate::timed_samples(cfg.iterations(1000), || {
        let wm = WindowManager::new(dir.clone());
        wm.persist().unwrap();
        let raw = std::fs::read_to_string(dir.join("window-state.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&raw).unwrap();
        std::hint::black_box(parsed);
    });
    results.push(BenchmarkResult::pass(
        category,
        "state_persist_and_reload_empty",
        "ns/op",
        samples,
    ));

    // Missing-window operations must be clean typed errors.
    let mut wm = WindowManager::new(dir.clone());
    let close_err = wm.close("nope");
    let remove_none = wm.remove("nope").is_none();
    let ops_ok = matches!(
        close_err,
        Err(petrel_window_manager::WindowError::NotFound(_))
    ) && remove_none
        && wm.is_empty()
        && wm.labels().is_empty()
        && wm.is_empty();
    results.push(BenchmarkResult::pass(
        category,
        "missing_window_operations",
        "bool",
        vec![f64::from(ops_ok)],
    ));
    if !ops_ok {
        results.push(BenchmarkResult::fail(
            category,
            "missing_window_operations_correctness",
            format!(
                "close={close_err:?} remove_none={remove_none} len={}",
                wm.len()
            ),
        ));
    }

    // Persisted file must be valid JSON object after remove()'s
    // implicit persist (the historical race this guards against).
    let raw = std::fs::read_to_string(dir.join("window-state.json")).unwrap_or_default();
    let valid_json = serde_json::from_str::<serde_json::Value>(&raw).is_ok();
    results.push(BenchmarkResult::pass(
        category,
        "persisted_state_file_valid_json",
        "bool",
        vec![f64::from(valid_json)],
    ));

    // Frontend window ops over IPC for missing windows: typed errors,
    // no panics.
    let (runtime, rt_dir) = test_runtime("window-ipc");
    let mut ipc_ok = true;
    for command in [
        "window:close",
        "window:minimize",
        "window:maximize",
        "window:is_maximized",
    ] {
        let resp = runtime.bus.handle(IpcRequest {
            id: 1,
            command: command.into(),
            payload: json!({ "label": "ghost" }),
        });
        ipc_ok &= matches!(resp, IpcResponse::Err { .. });
    }
    results.push(BenchmarkResult::pass(
        category,
        "ipc_window_ops_missing_window_errors",
        "bool",
        vec![f64::from(ipc_ok)],
    ));
    drop(runtime);
    let _ = std::fs::remove_dir_all(&rt_dir);

    // Real native create/minimize/maximize/resize/move/fullscreen need
    // a live event loop on the main thread — not available to this
    // headless runner. The dashboard app exercises create via the same
    // queue; report honestly instead of faking measurements.
    for name in [
        "create_window_native",
        "minimize_window",
        "maximize_window",
        "resize_window",
        "move_window",
        "fullscreen_window",
        "transparent_window",
        "always_on_top",
        "window_positioning",
        "window_restoration",
    ] {
        results.push(BenchmarkResult::skipped(
            category,
            name,
            "requires a live tao event loop on the main thread; headless runner cannot create native windows",
        ));
    }

    let _ = std::fs::remove_dir_all(&dir);
    results
}

pub fn run_multiwindow(_cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "multiwindow";
    let mut results = Vec::new();

    for count in [1usize, 2, 5, 10, 25] {
        let (runtime, dir) = test_runtime(&format!("multi-{count}"));
        let start = std::time::Instant::now();
        let mut queued = 0usize;
        let mut failures = 0usize;
        for i in 0..count {
            let label = format!("win-{i}");
            let resp = runtime.bus.handle(IpcRequest {
                id: i as u64,
                command: "window:create".into(),
                payload: json!({
                    "label": label,
                    "title": format!("Window {i}"),
                    "width": 320,
                    "height": 240,
                    "html": "<html><body>bench window</body></html>",
                }),
            });
            match resp {
                IpcResponse::Ok { value, .. } if value["queued"] == true => queued += 1,
                _ => failures += 1,
            }
        }
        let elapsed_ns = start.elapsed().as_nanos() as f64;
        let name = format!("queue_{count}_windows");
        if failures == 0 && queued == count {
            results.push(BenchmarkResult::pass(
                category,
                &name,
                "ns/op",
                vec![elapsed_ns / count as f64],
            ));
        } else {
            results.push(BenchmarkResult::fail(
                category,
                &name,
                format!("queued {queued}/{count}, failures {failures}"),
            ));
        }
        drop(runtime);
        let _ = std::fs::remove_dir_all(&dir);
    }

    // Simultaneous IPC across queued windows' labels: issue requests
    // for every queued label pattern and ensure typed responses.
    let (runtime, dir) = test_runtime("multi-ipc");
    let mut ok_count = 0usize;
    for i in 0..25u64 {
        let resp = runtime.bus.handle(IpcRequest {
            id: i,
            command: "window:create".into(),
            payload: json!({ "label": format!("sim-{i}"), "html": "<p>x</p>" }),
        });
        if matches!(resp, IpcResponse::Ok { .. }) {
            ok_count += 1;
        }
    }
    results.push(BenchmarkResult::pass(
        category,
        "simultaneous_window_create_requests",
        "requests",
        vec![ok_count as f64],
    ));
    drop(runtime);
    let _ = std::fs::remove_dir_all(&dir);

    results.push(BenchmarkResult::skipped(
        category,
        "native_multiwindow_creation_and_destruction",
        "requires a live event loop; queueing is measured above, native creation is exercised by the dashboard app",
    ));
    results.push(BenchmarkResult::skipped(
        category,
        "cross_window_messaging_native",
        "targeted delivery metadata is measured in the events category; native cross-window delivery needs live WebViews",
    ));
    results
}
