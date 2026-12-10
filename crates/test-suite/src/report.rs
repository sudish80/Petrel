//! Report generation: JSON/CSV/HTML export, history persistence, and
//! the baseline-vs-custom comparison rows. Everything emitted is
//! derived from actual `BenchmarkResult`s measured by the runner.

use std::io::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{BenchmarkResult, MachineInfo, Status, SuiteConfig};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ComparisonRow {
    pub metric: String,
    pub unit: String,
    pub baseline: f64,
    pub custom: f64,
    /// (custom - baseline) / baseline * 100. Negative means the custom
    /// implementation measured lower (better for latency/memory metrics).
    pub diff_percent: f64,
}

impl ComparisonRow {
    pub fn new(metric: &str, unit: &str, baseline: f64, custom: f64) -> Self {
        let diff_percent = if baseline != 0.0 {
            (custom - baseline) / baseline * 100.0
        } else {
            0.0
        };
        Self {
            metric: metric.into(),
            unit: unit.into(),
            baseline,
            custom,
            diff_percent,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuiteReport {
    pub generated_at_unix_secs: u64,
    pub machine: MachineInfo,
    pub config: SuiteConfig,
    pub results: Vec<BenchmarkResult>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comparison: Option<Vec<ComparisonRow>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub generated_at_unix_secs: u64,
    pub scale: String,
    pub total: usize,
    pub passed: usize,
    pub failed: usize,
    pub skipped: usize,
    pub unsupported: usize,
}

impl SuiteReport {
    pub fn new(config: SuiteConfig, results: Vec<BenchmarkResult>) -> Self {
        Self {
            generated_at_unix_secs: unix_now(),
            machine: crate::machine_info(),
            config,
            results,
            comparison: None,
        }
    }

    pub fn counts(&self) -> (usize, usize, usize, usize) {
        let (mut pass, mut fail, mut skip, mut unsup) = (0, 0, 0, 0);
        for result in &self.results {
            match result.status {
                Status::Pass => pass += 1,
                Status::Fail => fail += 1,
                Status::Skipped => skip += 1,
                Status::Unsupported => unsup += 1,
            }
        }
        (pass, fail, skip, unsup)
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into())
    }

    pub fn to_csv(&self) -> String {
        let mut out = String::from(
            "category,name,status,unit,count,min,max,mean,median,stddev,p50,p95,p99,error,note\n",
        );
        for r in &self.results {
            let (count, min, max, mean, median, stddev, p50, p95, p99) = match &r.stats {
                Some(s) => (
                    s.count.to_string(),
                    fmt(s.min),
                    fmt(s.max),
                    fmt(s.mean),
                    fmt(s.median),
                    fmt(s.stddev),
                    fmt(s.p50),
                    fmt(s.p95),
                    fmt(s.p99),
                ),
                None => (
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                    String::new(),
                ),
            };
            out.push_str(&format!(
                "{},{},{},{},{count},{min},{max},{mean},{median},{stddev},{p50},{p95},{p99},{},{}\n",
                csv_escape(&r.category),
                csv_escape(&r.name),
                r.status.as_str(),
                csv_escape(&r.unit),
                csv_escape(r.error.as_deref().unwrap_or("")),
                csv_escape(r.note.as_deref().unwrap_or("")),
            ));
        }
        out
    }

    /// Self-contained HTML report: summary, comparison table, per-result
    /// table, and a canvas bar chart of mean values for pass results.
    /// No external resources.
    pub fn to_html(&self) -> String {
        let (pass, fail, skip, unsup) = self.counts();
        let machine = &self.machine;
        let mut rows = String::new();
        for r in &self.results {
            let stats = match &r.stats {
                Some(s) => format!(
                    "n={} min={:.1} mean={:.1} p50={:.1} p95={:.1} max={:.1}",
                    s.count, s.min, s.mean, s.p50, s.p95, s.max
                ),
                None => String::new(),
            };
            let detail = match (&r.error, &r.note) {
                (Some(e), _) => html_escape(e),
                (None, Some(n)) => html_escape(n),
                _ => String::new(),
            };
            rows.push_str(&format!(
                "<tr class=\"{}\"><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                r.status.as_str(),
                html_escape(&r.category),
                html_escape(&r.name),
                r.status.as_str(),
                html_escape(&r.unit),
                format!("{stats} {detail}").trim(),
            ));
        }

        let comparison_section = match &self.comparison {
            Some(rows_cmp) => {
                let mut table = String::from(
                    "<h2>Comparison: baseline vs custom</h2><table><tr><th>Metric</th><th>Unit</th><th>Baseline</th><th>Custom</th><th>Diff %</th></tr>\n",
                );
                for row in rows_cmp {
                    table.push_str(&format!(
                        "<tr><td>{}</td><td>{}</td><td>{:.1}</td><td>{:.1}</td><td class=\"{}\">{:+.1}%</td></tr>\n",
                        html_escape(&row.metric),
                        html_escape(&row.unit),
                        row.baseline,
                        row.custom,
                        if row.diff_percent <= 0.0 { "ok" } else { "bad" },
                        row.diff_percent,
                    ));
                }
                table.push_str("</table>\n");
                table
            }
            None => String::new(),
        };

        // Chart data: mean of every pass result, embedded as JSON.
        let chart_data: Vec<(String, f64)> = self
            .results
            .iter()
            .filter_map(|r| {
                r.stats
                    .map(|s| (format!("{}/{}", r.category, r.name), s.mean))
            })
            .collect();
        let chart_json = serde_json::to_string(&chart_data).unwrap_or_else(|_| "[]".into());

        format!(
            r##"<!doctype html>
<html><head><meta charset="utf-8"><title>Petrel Benchmark Report</title>
<style>
body{{font-family:ui-monospace,monospace;background:#0c0e10;color:#d4d8dd;margin:24px;font-size:13px}}
h1{{font-size:18px}} h2{{font-size:14px;margin-top:28px;color:#9aa3ad}}
table{{border-collapse:collapse;width:100%;margin-top:8px}}
th,td{{border:1px solid #26292f;padding:5px 8px;text-align:left;vertical-align:top}}
.pass td:nth-child(3){{color:#5fb878}} .fail td:nth-child(3){{color:#e06c6c}}
.skipped td:nth-child(3),.unsupported td:nth-child(3){{color:#d8a24a}}
.ok{{color:#5fb878}} .bad{{color:#e06c6c}}
.meta{{color:#79828d}} canvas{{background:#101317;border:1px solid #22262c;max-width:100%}}
</style></head><body>
<h1>Petrel Benchmark Report</h1>
<p class="meta">Generated (unix): {ts} · OS: {os}/{arch} · CPUs: {cpus} · RAM: {ram} bytes<br>
rustc: {rustc} · petrel-test-suite: {ver} · scale: {scale}</p>
<p>Pass: <b>{pass}</b> · Fail: <b>{fail}</b> · Skipped: <b>{skip}</b> · Unsupported: <b>{unsup}</b></p>
{comparison}
<h2>Results</h2>
<table><tr><th>Category</th><th>Benchmark</th><th>Status</th><th>Unit</th><th>Stats / detail</th></tr>
{rows}</table>
<h2>Mean values (pass results)</h2>
<canvas id="chart" width="1100" height="320"></canvas>
<script>
const data = {chart_json};
const canvas = document.getElementById('chart');
const ctx = canvas.getContext('2d');
if (data.length) {{
  const max = Math.max(...data.map(d => d[1]));
  const bw = Math.max(2, Math.min(28, (canvas.width - 10) / data.length));
  ctx.fillStyle = '#101317'; ctx.fillRect(0, 0, canvas.width, canvas.height);
  data.forEach((d, i) => {{
    const h = Math.max(1, (d[1] / max) * (canvas.height - 30));
    ctx.fillStyle = '#6ea8fe';
    ctx.fillRect(5 + i * (bw + 2), canvas.height - h - 5, bw, h);
  }});
}} else {{
  ctx.fillStyle = '#79828d'; ctx.fillText('no pass results with samples', 10, 20);
}}
</script>
</body></html>"##,
            ts = self.generated_at_unix_secs,
            os = html_escape(&machine.os),
            arch = html_escape(&machine.arch),
            cpus = machine.logical_cpus,
            ram = machine.total_ram_bytes,
            rustc = html_escape(&machine.rustc_version),
            ver = html_escape(&machine.petrel_version),
            scale = self.config.scale.as_str(),
            pass = pass,
            fail = fail,
            skip = skip,
            unsup = unsup,
            comparison = comparison_section,
            rows = rows,
            chart_json = chart_json,
        )
    }

    /// Write `results.json`, `results.csv`, `report.html` into `dir`
    /// (created if needed) and append a summary line to
    /// `history.jsonl` in the same directory.
    pub fn write_outputs(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        std::fs::write(dir.join("results.json"), self.to_json())?;
        std::fs::write(dir.join("results.csv"), self.to_csv())?;
        std::fs::write(dir.join("report.html"), self.to_html())?;
        let (pass, fail, skip, unsup) = self.counts();
        let entry = HistoryEntry {
            generated_at_unix_secs: self.generated_at_unix_secs,
            scale: self.config.scale.as_str().into(),
            total: self.results.len(),
            passed: pass,
            failed: fail,
            skipped: skip,
            unsupported: unsup,
        };
        let line = serde_json::to_string(&entry).unwrap_or_default();
        let mut history = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("history.jsonl"))?;
        writeln!(history, "{line}")?;
        Ok(())
    }
}

fn fmt(value: f64) -> String {
    format!("{value:.1}")
}

fn csv_escape(text: &str) -> String {
    if text.contains(',') || text.contains('"') || text.contains('\n') {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Status;

    fn sample_report() -> SuiteReport {
        let mut report = SuiteReport::new(
            SuiteConfig::default(),
            vec![
                BenchmarkResult::pass("ipc", "echo", "ns/op", vec![100.0, 200.0, 300.0]),
                BenchmarkResult::fail("ipc", "boom", "something broke, badly"),
                BenchmarkResult::skipped("window", "create", "no display"),
            ],
        );
        report.comparison = Some(vec![ComparisonRow::new(
            "ipc latency",
            "ns/op",
            1000.0,
            800.0,
        )]);
        report
    }

    #[test]
    fn csv_escapes_and_counts() {
        let report = sample_report();
        assert_eq!(report.counts(), (1, 1, 1, 0));
        let csv = report.to_csv();
        assert!(csv.starts_with("category,name,status,unit"));
        assert!(csv.contains("\"something broke, badly\""), "{csv}");
    }

    #[test]
    fn json_roundtrip_and_html() {
        let report = sample_report();
        let json = report.to_json();
        let back: SuiteReport = serde_json::from_str(&json).unwrap();
        assert_eq!(back.results.len(), 3);
        assert_eq!(back.results[0].status, Status::Pass);
        let html = report.to_html();
        assert!(html.contains("Petrel Benchmark Report"));
        assert!(html.contains("baseline vs custom"));
        assert!(html.contains("-20.0%"), "{html}");
    }

    #[test]
    fn write_outputs_creates_files_and_history() {
        let dir = crate::temp_dir("report");
        let report = sample_report();
        report.write_outputs(&dir).unwrap();
        assert!(dir.join("results.json").exists());
        assert!(dir.join("results.csv").exists());
        assert!(dir.join("report.html").exists());
        let history = std::fs::read_to_string(dir.join("history.jsonl")).unwrap();
        assert!(history.contains("\"passed\":1"), "{history}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
