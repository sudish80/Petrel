//! Execution engine: independent categories, per-category timeout,
//! panic isolation, and cleanup-friendly reporting. A failing or
//! panicking category never terminates the suite.

use std::sync::mpsc;
use std::time::Duration;

use crate::report::ComparisonRow;
use crate::{BenchmarkResult, SuiteConfig};

pub type CategoryFn = fn(&SuiteConfig) -> Vec<BenchmarkResult>;

/// All benchmark categories, in specification order.
pub fn categories() -> Vec<(&'static str, CategoryFn)> {
    vec![
        ("lifecycle", crate::startup::run_lifecycle),
        ("startup", crate::startup::run_startup),
        ("frontend", crate::frontend::run),
        ("ipc", crate::ipc::run),
        ("events", crate::events::run),
        ("memory", crate::memory::run),
        ("cpu", crate::cpu_mem::run_cpu),
        ("filesystem", crate::filesystem::run),
        ("database", crate::database::run),
        ("window", crate::window::run_window),
        ("multiwindow", crate::window::run_multiwindow),
        ("native", crate::native::run),
        ("plugins", crate::plugins_security::run_plugins),
        ("security", crate::plugins_security::run_security),
        ("network", crate::network::run),
        ("build", crate::buildsys::run),
        ("stability", crate::stability::run),
        ("cross-platform", crate::native::run_compat),
    ]
}

pub fn category_names() -> Vec<&'static str> {
    categories().into_iter().map(|(name, _)| name).collect()
}

/// Run the selected categories (all when `selected` is empty).
/// Each category runs on its own thread with a timeout; panics are
/// caught and reported as failures rather than aborting the suite.
pub fn run_categories(config: &SuiteConfig, selected: &[String]) -> Vec<BenchmarkResult> {
    let all = categories();
    let mut results = Vec::new();

    let to_run: Vec<(&'static str, CategoryFn)> = if selected.is_empty() {
        all.clone()
    } else {
        let mut matched = Vec::new();
        let mut unknown = Vec::new();
        for name in selected {
            match all.iter().find(|(n, _)| *n == name.as_str()) {
                Some(entry) => matched.push(*entry),
                None => unknown.push(name.clone()),
            }
        }
        for name in &unknown {
            results.push(BenchmarkResult::fail(
                "runner",
                &format!("unknown category `{name}`"),
                format!(
                    "available categories: {}",
                    all.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
                ),
            ));
        }
        matched
    };

    for (name, func) in to_run {
        results.extend(run_one(name, func, config));
    }
    results
}

fn run_one(name: &str, func: CategoryFn, config: &SuiteConfig) -> Vec<BenchmarkResult> {
    let (tx, rx) = mpsc::channel::<Vec<BenchmarkResult>>();
    let cfg = config.clone();
    let category = name.to_string();
    std::thread::spawn(move || {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| func(&cfg)));
        let results = match outcome {
            Ok(results) => results,
            Err(payload) => {
                let message = if let Some(s) = payload.downcast_ref::<&str>() {
                    (*s).to_string()
                } else if let Some(s) = payload.downcast_ref::<String>() {
                    s.clone()
                } else {
                    "unknown panic".to_string()
                };
                vec![BenchmarkResult::fail(
                    &category,
                    "category panicked",
                    message,
                )]
            }
        };
        let _ = tx.send(results);
    });

    match rx.recv_timeout(Duration::from_secs(config.timeout_secs.max(1))) {
        Ok(results) => results,
        Err(mpsc::RecvTimeoutError::Timeout) => vec![BenchmarkResult::fail(
            name,
            "category timeout",
            format!(
                "exceeded {}s timeout (worker thread abandoned)",
                config.timeout_secs
            ),
        )],
        Err(mpsc::RecvTimeoutError::Disconnected) => vec![BenchmarkResult::fail(
            name,
            "category worker died",
            "worker thread disconnected without reporting",
        )],
    }
}

/// Baseline-vs-custom comparison rows (same workloads, two runtime
/// stacks). See `ipc::compare_implementations`.
pub fn run_comparison(config: &SuiteConfig) -> Vec<ComparisonRow> {
    crate::ipc::compare_implementations(config)
}

/// A quick subset used by the dashboard app so interactive runs finish
/// in seconds: IPC, events, memory, filesystem, database.
pub fn run_quick_subset(config: &SuiteConfig) -> Vec<BenchmarkResult> {
    let selected: Vec<String> = ["ipc", "events", "memory", "filesystem", "database"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    run_categories(config, &selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passing_category(_cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
        vec![BenchmarkResult::pass(
            "fake",
            "inner",
            "ns/op",
            vec![1.0, 2.0],
        )]
    }

    fn panicking_category(_cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
        panic!("boom from category");
    }

    #[test]
    fn categories_are_unique_and_complete() {
        let names = category_names();
        assert_eq!(names.len(), 18);
        let mut sorted = names.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "duplicate category names");
        for expected in ["lifecycle", "startup", "ipc", "database", "cross-platform"] {
            assert!(names.contains(&expected), "missing {expected}");
        }
    }

    #[test]
    fn panic_is_reported_not_propagated() {
        let cfg = SuiteConfig::default();
        let results = run_one("fake", panicking_category, &cfg);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, crate::Status::Fail);
        assert!(results[0].error.as_deref().unwrap().contains("boom"));
    }

    #[test]
    fn normal_category_runs() {
        let cfg = SuiteConfig::default();
        let results = run_one("fake", passing_category, &cfg);
        assert_eq!(results[0].status, crate::Status::Pass);
    }

    #[test]
    fn unknown_category_is_a_failure_result() {
        let cfg = SuiteConfig::default();
        let results = run_categories(&cfg, &["nope-category".to_string()]);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, crate::Status::Fail);
    }
}
