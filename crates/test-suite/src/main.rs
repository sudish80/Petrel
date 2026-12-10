//! `petrel-bench` — headless runner for the Petrel benchmark suite.
//!
//! Examples:
//!   petrel-bench                       # quick full suite
//!   petrel-bench ipc events            # selected categories
//!   petrel-bench --scale standard --compare --out-dir results/
//!   petrel-bench --duration-secs 3600 stability   # 1h endurance run
//!   petrel-bench --list

use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use petrel_test_suite::report::SuiteReport;
use petrel_test_suite::runner;
use petrel_test_suite::{Scale, SuiteConfig};

#[derive(Parser)]
#[command(
    name = "petrel-bench",
    version,
    about = "Petrel benchmark & test suite runner (real workloads only)"
)]
struct Cli {
    /// Category names to run (default: all). See --list.
    categories: Vec<String>,

    /// Workload scale: quick | standard | full
    #[arg(long, default_value = "quick")]
    scale: String,

    /// Concurrent workers for parallel workloads (1..=64)
    #[arg(long, default_value_t = 4)]
    concurrency: usize,

    /// Stability/endurance duration in seconds
    #[arg(long)]
    duration_secs: Option<u64>,

    /// Per-category timeout in seconds
    #[arg(long, default_value_t = 900)]
    timeout_secs: u64,

    /// Cap on any single in-memory payload, bytes
    #[arg(long, default_value_t = 1024 * 1024)]
    max_payload_bytes: usize,

    /// Also run the baseline-vs-custom comparison engine
    #[arg(long)]
    compare: bool,

    /// Write results.json / results.csv / report.html (+history.jsonl) here
    #[arg(long)]
    out_dir: Option<PathBuf>,

    /// List categories and exit
    #[arg(long)]
    list: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.list {
        println!("Available categories:");
        for name in runner::category_names() {
            println!("  {name}");
        }
        return ExitCode::SUCCESS;
    }

    let scale = match cli.scale.as_str() {
        "quick" => Scale::Quick,
        "standard" => Scale::Standard,
        "full" => Scale::Full,
        other => {
            eprintln!("error: unknown scale `{other}` (quick|standard|full)");
            return ExitCode::from(2);
        }
    };
    let duration_secs = cli.duration_secs.unwrap_or(match scale {
        Scale::Quick => 10,
        Scale::Standard => 60,
        Scale::Full => 600,
    });

    let config = SuiteConfig {
        scale,
        concurrency: cli.concurrency,
        duration_secs,
        timeout_secs: cli.timeout_secs,
        max_payload_bytes: cli.max_payload_bytes,
    };

    println!(
        "Petrel benchmark suite (scale={}, categories={})",
        config.scale.as_str(),
        if cli.categories.is_empty() {
            "all".to_string()
        } else {
            cli.categories.join(",")
        }
    );

    let results = runner::run_categories(&config, &cli.categories);
    let mut report = SuiteReport::new(config.clone(), results);
    if cli.compare {
        report.comparison = Some(runner::run_comparison(&config));
    }

    let (pass, fail, skipped, unsupported) = report.counts();
    for result in &report.results {
        let detail = match &result.stats {
            Some(s) => format!(
                "mean={:.1} p50={:.1} p95={:.1} {}",
                s.mean, s.p50, s.p95, result.unit
            ),
            None => result
                .error
                .clone()
                .or_else(|| result.note.clone())
                .unwrap_or_default(),
        };
        println!(
            "[{}] {}/{} {}",
            result.status.as_str(),
            result.category,
            result.name,
            detail
        );
    }

    if let Some(rows) = &report.comparison {
        println!("\nComparison (baseline vs custom):");
        for row in rows {
            println!(
                "  {}: baseline={:.1} custom={:.1} diff={:+.1}% {}",
                row.metric, row.baseline, row.custom, row.diff_percent, row.unit
            );
        }
    }

    println!(
        "\nSummary: {} pass, {} fail, {} skipped, {} unsupported ({} total)",
        pass,
        fail,
        skipped,
        unsupported,
        report.results.len()
    );

    if let Some(dir) = &cli.out_dir {
        match report.write_outputs(dir) {
            Ok(()) => println!(
                "Wrote {}/results.json, results.csv, report.html (+ history.jsonl)",
                dir.display()
            ),
            Err(e) => {
                eprintln!("error: failed to write outputs: {e}");
                return ExitCode::from(2);
            }
        }
    }

    if fail > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
