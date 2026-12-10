//! Frontend rendering workloads executed in a real headless browser
//! engine (Brave/Chromium via `--dump-dom`): DOM creation at several
//! scales, frequent updates, tables, canvas ops, and JS compute. The
//! page writes measured timings as JSON into the DOM; the runner
//! parses them out of the serialized DOM. If no browser is available
//! every workload reports Skipped with the reason — no fabricated FPS.
//!
//! Note: this measures the *browser engine that is available here*
//! (Chromium), not Petrel's WebKitGTK WebView (which paints blank in
//! this VM — see BLOCKED.md). The dashboard app measures rAF/FPS
//! interactively in the real WebView.

use std::path::Path;
use std::process::Command;

use serde_json::Value;

use crate::{BenchmarkResult, SuiteConfig};

fn find_browser() -> Option<String> {
    for candidate in [
        "brave",
        "brave-browser",
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
    ] {
        if crate::native::tool_available(candidate) {
            return Some(candidate.to_string());
        }
    }
    for absolute in [
        "/opt/brave.com/brave/brave",
        "/usr/bin/brave",
        "/usr/bin/chromium",
        "/usr/bin/google-chrome",
    ] {
        if Path::new(absolute).exists() {
            return Some(absolute.to_string());
        }
    }
    None
}

const WORKLOAD_HTML: &str = r##"<!doctype html>
<html><head><meta charset="utf-8"><title>bench</title></head>
<body><div id="root"></div><pre id="results">PENDING</pre>
<script>
const out = {};
function measure(name, fn) {
  const t0 = performance.now();
  const r = fn();
  out[name] = { ms: performance.now() - t0, extra: r };
}
function makeElements(n) {
  const frag = document.createDocumentFragment();
  for (let i = 0; i < n; i++) {
    const el = document.createElement('div');
    el.textContent = 'item ' + i;
    el.style.color = i % 2 ? '#888' : '#ddd';
    frag.appendChild(el);
  }
  const host = document.createElement('div');
  host.appendChild(frag);
  document.getElementById('root').appendChild(host);
  // Force layout so the measurement includes style/layout work.
  const h = host.offsetHeight;
  host.remove();
  return h;
}
measure('dom_create_1000', () => makeElements(1000));
measure('dom_create_10000', () => makeElements(10000));
measure('dom_create_50000', () => makeElements(50000));

measure('dom_updates_10000', () => {
  const host = document.createElement('div');
  const els = [];
  for (let i = 0; i < 1000; i++) {
    const el = document.createElement('span');
    el.textContent = 'x';
    host.appendChild(el);
    els.push(el);
  }
  document.getElementById('root').appendChild(host);
  for (let round = 0; round < 10; round++) {
    for (const el of els) el.textContent = 'round ' + round;
  }
  const h = host.offsetHeight;
  host.remove();
  return h;
});

measure('large_table_1000_rows', () => {
  let html = '<table>';
  for (let r = 0; r < 1000; r++) {
    html += '<tr>';
    for (let c = 0; c < 8; c++) html += '<td>cell ' + r + '-' + c + '</td>';
    html += '</tr>';
  }
  html += '</table>';
  const host = document.createElement('div');
  host.innerHTML = html;
  document.getElementById('root').appendChild(host);
  const h = host.offsetHeight;
  host.remove();
  return h;
});

measure('canvas_10000_rects', () => {
  const canvas = document.createElement('canvas');
  canvas.width = 800; canvas.height = 600;
  const ctx = canvas.getContext('2d');
  for (let i = 0; i < 10000; i++) {
    ctx.fillStyle = 'hsl(' + (i % 360) + ',70%,50%)';
    ctx.fillRect(i % 800, (i * 7) % 600, 8, 8);
  }
  return canvas.width;
});

measure('svg_2000_nodes', () => {
  let svg = '<svg xmlns="http://www.w3.org/2000/svg" width="400" height="400">';
  for (let i = 0; i < 2000; i++) {
    svg += '<circle cx="' + (i % 400) + '" cy="' + ((i * 3) % 400) + '" r="3"/>';
  }
  svg += '</svg>';
  const host = document.createElement('div');
  host.innerHTML = svg;
  document.getElementById('root').appendChild(host);
  const h = host.offsetHeight;
  host.remove();
  return h;
});

measure('js_compute', () => {
  // Sieve of Eratosthenes to 200k + JSON round-trip of a 10k array.
  const n = 200000;
  const sieve = new Uint8Array(n + 1).fill(1);
  sieve[0] = 0; sieve[1] = 0;
  for (let i = 2; i * i <= n; i++) {
    if (sieve[i]) for (let j = i * i; j <= n; j += i) sieve[j] = 0;
  }
  let primes = 0;
  for (let i = 0; i <= n; i++) primes += sieve[i];
  const arr = Array.from({ length: 10000 }, (_, i) => ({ i, s: 'v' + i }));
  const roundtrip = JSON.parse(JSON.stringify(arr)).length;
  return primes + roundtrip;
});

document.getElementById('results').textContent = JSON.stringify(out);
</script>
</body></html>"##;

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let _ = cfg;
    let category = "frontend";
    let names = [
        "dom_create_1000",
        "dom_create_10000",
        "dom_create_50000",
        "dom_updates_10000",
        "large_table_1000_rows",
        "canvas_10000_rects",
        "svg_2000_nodes",
        "js_compute",
    ];

    let Some(browser) = find_browser() else {
        return names
            .iter()
            .map(|name| {
                BenchmarkResult::skipped(
                    category,
                    name,
                    "no headless browser (brave/chromium/chrome) found on PATH",
                )
            })
            .collect();
    };

    let dir = crate::temp_dir("frontend");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return vec![BenchmarkResult::fail(
            category,
            "workload_dir",
            e.to_string(),
        )];
    }
    let html_path = dir.join("workload.html");
    if let Err(e) = std::fs::write(&html_path, WORKLOAD_HTML) {
        let _ = std::fs::remove_dir_all(&dir);
        return vec![BenchmarkResult::fail(
            category,
            "workload_write",
            e.to_string(),
        )];
    }

    let output = Command::new(&browser)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-sandbox",
            "--virtual-time-budget=60000",
            "--dump-dom",
        ])
        .arg(format!("file://{}", html_path.display()))
        .output();
    let _ = std::fs::remove_dir_all(&dir);

    let dom = match output {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout).into_owned(),
        Ok(out) => {
            return names
                .iter()
                .map(|name| {
                    BenchmarkResult::fail(
                        category,
                        name,
                        format!(
                            "browser `{browser}` exited with {:?}: {}",
                            out.status.code(),
                            String::from_utf8_lossy(&out.stderr)
                                .chars()
                                .take(200)
                                .collect::<String>()
                        ),
                    )
                })
                .collect();
        }
        Err(e) => {
            return names
                .iter()
                .map(|name| BenchmarkResult::fail(category, name, e.to_string()))
                .collect();
        }
    };

    let Some(json_text) = extract_results_json(&dom) else {
        return names
            .iter()
            .map(|name| {
                BenchmarkResult::fail(
                    category,
                    name,
                    "workload results not found in dumped DOM (page JS may have failed)",
                )
            })
            .collect();
    };
    let parsed: Value = match serde_json::from_str(&json_text) {
        Ok(v) => v,
        Err(e) => {
            return names
                .iter()
                .map(|name| BenchmarkResult::fail(category, name, format!("results parse: {e}")))
                .collect();
        }
    };

    let mut results = Vec::new();
    for name in names {
        match parsed
            .get(name)
            .and_then(|v| v.get("ms"))
            .and_then(|v| v.as_f64())
        {
            Some(ms) => results.push(
                BenchmarkResult::pass(category, name, "ms", vec![ms])
                    .with_note(format!("measured in {browser} headless (Chromium engine)")),
            ),
            None => results.push(BenchmarkResult::fail(
                category,
                name,
                "missing from workload results",
            )),
        }
    }

    // Workloads with no meaningful headless measurement: be explicit.
    for (name, why) in [
        (
            "css_animation_fps",
            "headless dump-dom has no compositor clock; FPS is measured by rAF in the dashboard app",
        ),
        (
            "webgl_rendering",
            "GPU/WebGL unavailable in headless software rendering here",
        ),
        (
            "virtualized_scrolling",
            "scroll compositing cannot be measured from dump-dom timings",
        ),
        (
            "component_mount_unmount_churn",
            "framework component churn needs a framework runtime; raw DOM mount/unmount is covered by dom_create_*",
        ),
    ] {
        results.push(BenchmarkResult::unsupported(category, name, why));
    }
    results
}

fn extract_results_json(dom: &str) -> Option<String> {
    let marker = "id=\"results\"";
    let start = dom.find(marker)?;
    let json_start = dom[start..].find('{')? + start;
    // Balance braces to find the end of the JSON object.
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (i, ch) in dom[json_start..].char_indices() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => in_string = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(dom[json_start..json_start + i + ch.len_utf8()].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_results_json_from_dom() {
        let dom = r#"<pre id="results">{"a":{"ms":1.5},"b":{"ms":2}}</pre>"#;
        let json = extract_results_json(dom).unwrap();
        let v: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["a"]["ms"], 1.5);
    }
}
