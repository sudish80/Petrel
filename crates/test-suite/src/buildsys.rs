//! Build-system benchmarking: timed `cargo check` subprocesses in an
//! isolated target directory (cold vs incremental), dependency-tree
//! size, executable/package sizes, and packaging throughput.

use std::process::Command;
use std::time::Instant;

use crate::{temp_dir, BenchmarkResult, SuiteConfig};

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_cargo(args: &[&str], target_dir: &std::path::Path) -> Result<std::time::Duration, String> {
    let start = Instant::now();
    let output = Command::new("cargo")
        .args(args)
        .current_dir(repo_root())
        .env("CARGO_TARGET_DIR", target_dir)
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .map_err(|e| format!("failed to spawn cargo: {e}"))?;
    if output.status.success() {
        Ok(start.elapsed())
    } else {
        Err(format!(
            "cargo {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(400)
                .collect::<String>()
        ))
    }
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "build";
    let mut results = Vec::new();
    let target_dir = temp_dir("build-target");
    let _ = std::fs::create_dir_all(&target_dir);

    // Cold check of one mid-size crate (full workspace cold builds are
    // measured in CI by the quality job's wall time; here we keep the
    // suite runnable in minutes).
    match run_cargo(&["check", "-p", "petrel-ipc", "--offline"], &target_dir) {
        Ok(d) => results.push(BenchmarkResult::pass(
            category,
            "cold_cargo_check_petrel_ipc",
            "ms",
            vec![d.as_millis() as f64],
        )),
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "cold_cargo_check_petrel_ipc",
            e,
        )),
    }

    // Incremental (warm) check: same command, everything cached.
    match run_cargo(&["check", "-p", "petrel-ipc", "--offline"], &target_dir) {
        Ok(d) => results.push(BenchmarkResult::pass(
            category,
            "incremental_cargo_check_petrel_ipc",
            "ms",
            vec![d.as_millis() as f64],
        )),
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "incremental_cargo_check_petrel_ipc",
            e,
        )),
    }

    // Touch-free repeated warm checks (3 samples for a median).
    let mut warm_samples = Vec::new();
    for _ in 0..3 {
        match run_cargo(&["check", "-p", "petrel-ipc", "--offline"], &target_dir) {
            Ok(d) => warm_samples.push(d.as_millis() as f64),
            Err(_) => break,
        }
    }
    if !warm_samples.is_empty() {
        results.push(BenchmarkResult::pass(
            category,
            "warm_cargo_check_repeated",
            "ms",
            warm_samples,
        ));
    }

    // Dependency resolution tree size (real `cargo tree` output).
    match Command::new("cargo")
        .args(["tree", "--offline", "--edges", "normal"])
        .current_dir(repo_root())
        .env("CARGO_TERM_COLOR", "never")
        .output()
    {
        Ok(out) if out.status.success() => {
            let text = String::from_utf8_lossy(&out.stdout);
            // Tree lines look like `├── serde v1.0.219` (root: `name vX.Y.Z (path)`);
            // the package name is the first token after the tree-drawing prefix.
            let unique: std::collections::HashSet<&str> = text
                .lines()
                .filter_map(|line| {
                    let trimmed = line.trim_start_matches([' ', '├', '└', '─', '│']);
                    trimmed.split_whitespace().next()
                })
                .collect();
            results.push(BenchmarkResult::pass(
                category,
                "dependency_tree_unique_packages",
                "packages",
                vec![unique.len() as f64],
            ));
        }
        Ok(out) => results.push(BenchmarkResult::fail(
            category,
            "dependency_tree_unique_packages",
            format!("cargo tree exited {:?}", out.status.code()),
        )),
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "dependency_tree_unique_packages",
            e.to_string(),
        )),
    }

    // Executable sizes for binaries already built in the workspace
    // target dir (whatever the developer/CI built last).
    let workspace_target = repo_root().join("target/debug");
    for (name, rel) in [
        ("petrel_cli_debug_size", "petrel"),
        ("petrel_bench_debug_size", "petrel-bench"),
        ("petrel_hello_debug_size", "petrel-hello"),
    ] {
        let path = workspace_target.join(rel);
        match std::fs::metadata(&path) {
            Ok(meta) => results.push(BenchmarkResult::pass(
                category,
                name,
                "bytes",
                vec![meta.len() as f64],
            )),
            Err(_) => results.push(BenchmarkResult::skipped(
                category,
                name,
                format!("{} not built (run cargo build first)", path.display()),
            )),
        }
    }

    // Release-build timing is opt-in (very slow): measure a release
    // *check* of the smallest crate when scale is Standard/Full.
    if cfg.scale != crate::Scale::Quick {
        match run_cargo(
            &["check", "-p", "petrel-ipc", "--release", "--offline"],
            &target_dir,
        ) {
            Ok(d) => results.push(BenchmarkResult::pass(
                category,
                "cold_cargo_check_release_petrel_ipc",
                "ms",
                vec![d.as_millis() as f64],
            )),
            Err(e) => results.push(BenchmarkResult::fail(
                category,
                "cold_cargo_check_release_petrel_ipc",
                e,
            )),
        }
    } else {
        results.push(BenchmarkResult::skipped(
            category,
            "cold_cargo_check_release_petrel_ipc",
            "release checks run at standard/full scale only (quick mode keeps the suite fast)",
        ));
    }

    // Packaging throughput + sizes through the real bundler, on a fake
    // binary (content is arbitrary bytes; structure is what's measured).
    let pkg_dir = temp_dir("build-packaging");
    let _ = std::fs::create_dir_all(&pkg_dir);
    let fake_bin = pkg_dir.join("bench-app");
    std::fs::write(&fake_bin, vec![0xABu8; 256 * 1024]).unwrap();
    let request = petrel_bundler::PackageRequest {
        binary: fake_bin.display().to_string(),
        identifier: "app.petrel.bench".into(),
        version: "0.1.0".into(),
        icon: None,
        formats: vec![petrel_bundler::PackageFormat::Portable],
        sign: false,
        extra_files: vec![],
    };
    let start = Instant::now();
    match petrel_bundler::create_portable_package(&request, &pkg_dir.join("dist")) {
        Ok(bundle) => {
            let elapsed = start.elapsed().as_nanos() as f64;
            let bundle_size = dir_size(&bundle);
            results.push(BenchmarkResult::pass(
                category,
                "portable_package_creation",
                "ns",
                vec![elapsed],
            ));
            results.push(BenchmarkResult::pass(
                category,
                "portable_package_size",
                "bytes",
                vec![bundle_size as f64],
            ));
        }
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "portable_package_creation",
            e.to_string(),
        )),
    }

    let _ = std::fs::remove_dir_all(&target_dir);
    let _ = std::fs::remove_dir_all(&pkg_dir);
    results
}

fn dir_size(path: &std::path::Path) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(p) = stack.pop() {
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.is_dir() {
                if let Ok(entries) = std::fs::read_dir(&p) {
                    for entry in entries.flatten() {
                        stack.push(entry.path());
                    }
                }
            } else {
                total += meta.len();
            }
        }
    }
    total
}
