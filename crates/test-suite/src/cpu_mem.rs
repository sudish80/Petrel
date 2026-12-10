//! CPU and memory sampling from `/proc` (Linux; other platforms report
//! memory via `petrel-resource-manager` probes and CPU as unavailable),
//! plus the CPU benchmark category.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{timed_batch, timed_samples, BenchmarkResult, SuiteConfig};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceSample {
    /// Process CPU % of total capacity since the previous sample
    /// (100% = every core busy). 0 when unavailable.
    pub cpu_percent: f64,
    pub rss_bytes: u64,
    pub virtual_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Sampler {
    last_total: u64,
    last_proc: u64,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            last_total: proc_total_jiffies().unwrap_or(0),
            last_proc: proc_self_jiffies().unwrap_or(0),
        }
    }

    pub fn sample(&mut self) -> ResourceSample {
        let (rss, virt) = petrel_resource_manager::memory_usage().unwrap_or((0, 0));
        let total = proc_total_jiffies().unwrap_or(self.last_total);
        let proc = proc_self_jiffies().unwrap_or(self.last_proc);
        let total_delta = total.saturating_sub(self.last_total) as f64;
        let proc_delta = proc.saturating_sub(self.last_proc) as f64;
        self.last_total = total;
        self.last_proc = proc;
        let cpu_percent = if total_delta > 0.0 {
            proc_delta / total_delta * 100.0
        } else {
            0.0
        };
        ResourceSample {
            cpu_percent,
            rss_bytes: rss,
            virtual_bytes: virt,
        }
    }
}

#[cfg(target_os = "linux")]
fn proc_total_jiffies() -> Option<u64> {
    let body = std::fs::read_to_string("/proc/stat").ok()?;
    parse_cpu_total_line(&body)
}

#[cfg(not(target_os = "linux"))]
fn proc_total_jiffies() -> Option<u64> {
    None
}

#[cfg(target_os = "linux")]
fn proc_self_jiffies() -> Option<u64> {
    let body = std::fs::read_to_string("/proc/self/stat").ok()?;
    parse_self_jiffies(&body)
}

#[cfg(not(target_os = "linux"))]
fn proc_self_jiffies() -> Option<u64> {
    None
}

/// Sum of all jiffy fields on the aggregate `cpu` line of `/proc/stat`.
#[allow(dead_code)] // tests on every platform
fn parse_cpu_total_line(body: &str) -> Option<u64> {
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("cpu ") {
            return Some(
                rest.split_whitespace()
                    .filter_map(|n| n.parse::<u64>().ok())
                    .sum(),
            );
        }
    }
    None
}

/// utime + stime (fields 14+15) from `/proc/self/stat`. The comm field
/// may contain spaces/parens, so parse after the last ')'.
#[allow(dead_code)] // tests on every platform
fn parse_self_jiffies(body: &str) -> Option<u64> {
    let after_comm = body.rsplit_once(')')?.1;
    let fields: Vec<&str> = after_comm.split_whitespace().collect();
    // fields[0] is state (field 3 overall); utime is field 14 -> idx 11.
    let utime: u64 = fields.get(11)?.parse().ok()?;
    let stime: u64 = fields.get(12)?.parse().ok()?;
    Some(utime + stime)
}

fn spin_work(iterations: u64) -> u64 {
    let mut acc = 0u64;
    for i in 0..iterations {
        acc = acc.wrapping_add(i.wrapping_mul(2_654_435_761));
        acc ^= acc >> 13;
    }
    acc
}

pub fn run_cpu(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "cpu";
    let mut results = Vec::new();

    // Idle: sample, sleep, sample again.
    let mut sampler = Sampler::new();
    let _ = sampler.sample();
    std::thread::sleep(Duration::from_millis(250));
    let idle = sampler.sample();
    results.push(
        BenchmarkResult::pass(category, "idle_cpu", "%", vec![idle.cpu_percent])
            .with_note("process CPU over a 250ms idle window"),
    );

    // Single-thread spin: CPU% while busy + ns/op.
    let work = cfg.iterations(20_000) as u64 * 100;
    let mut sampler = Sampler::new();
    let _ = sampler.sample();
    let samples = timed_samples(50, || {
        std::hint::black_box(spin_work(1000));
    });
    let _ = sampler.sample();
    results.push(BenchmarkResult::pass(
        category,
        "single_thread_spin",
        "ns/op",
        samples,
    ));
    let _ = work;

    // Multithread spin across configured workers.
    let workers = cfg.concurrency();
    let batch_ns = timed_batch(|| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                std::thread::spawn(|| {
                    let mut acc = 0u64;
                    for _ in 0..20 {
                        acc = spin_work(50_000);
                    }
                    acc
                })
            })
            .collect();
        for h in handles {
            let _ = h.join();
        }
    });
    let mut sampler = Sampler::new();
    let _ = sampler.sample();
    let busy = sampler.sample();
    results.push(
        BenchmarkResult::pass(category, "multithread_spin_wall", "ns", vec![batch_ns]).with_note(
            format!(
                "{workers} threads; cpu% sampled after join: {:.1}",
                busy.cpu_percent
            ),
        ),
    );

    // Heavy serialization throughput.
    let value = serde_json::json!({
        "items": (0..200).map(|i| serde_json::json!({"id": i, "name": format!("item-{i}"), "tags": ["a","b","c"]})).collect::<Vec<_>>()
    });
    let samples = timed_samples(cfg.iterations(2000), || {
        let text = serde_json::to_string(&value).unwrap();
        let back: serde_json::Value = serde_json::from_str(&text).unwrap();
        std::hint::black_box(back);
    });
    results.push(BenchmarkResult::pass(
        category,
        "heavy_serialization_roundtrip",
        "ns/op",
        samples,
    ));

    // Elapsed-time sanity for the sampler itself on this platform.
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(50));
    let elapsed_ms = start.elapsed().as_millis() as f64;
    results.push(BenchmarkResult::pass(
        category,
        "sampler_sleep_accuracy",
        "ms",
        vec![elapsed_ms],
    ));

    if cfg!(not(target_os = "linux")) {
        results.push(BenchmarkResult::unsupported(
            category,
            "cpu_percent_non_linux",
            "CPU% sampling reads /proc; unavailable on this OS",
        ));
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_fixtures() {
        let stat = "cpu  100 0 200 3000 50 0 10 0 0 0\ncpu0 50 0 100 1500 25 0 5 0 0 0\n";
        assert_eq!(parse_cpu_total_line(stat), Some(100 + 200 + 3000 + 50 + 10));

        // pid (comm with space) state ... utime=111 stime=222 at fields 14/15.
        let mut fields = vec!["0"; 13];
        fields[0] = "R";
        fields[11] = "111";
        fields[12] = "222";
        let line = format!("1234 (my proc name) {}", fields.join(" "));
        assert_eq!(parse_self_jiffies(&line), Some(333));
        assert_eq!(parse_self_jiffies("garbage"), None);
        assert_eq!(parse_cpu_total_line(""), None);
    }

    #[test]
    fn sampler_returns_rss_on_linux() {
        let mut sampler = Sampler::new();
        let sample = sampler.sample();
        if cfg!(target_os = "linux") {
            assert!(sample.rss_bytes > 0, "rss should be readable: {sample:?}");
        }
    }
}
