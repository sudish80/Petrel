<p align="center">
  <img src="assets/logo.png" width="520" alt="Petrel — Rust-based desktop framework" />
</p>

# Petrel

**Petrel** is an open-source, Rust-based desktop application framework for building
extremely lightweight, high-performance cross-platform applications with HTML, CSS,
JavaScript, TypeScript, and Rust.

Like the seabird it is named after, a Petrel application *glides* on the updrafts of
the native operating system WebView — instead of hauling a heavy bundled engine — so
it stays small, fast, and frugal with memory.

> Status: **Core runtime Phases 1–4, plus Phase 5 (`petrel optimize`) and
> Phase 6 slices (portable packaging, update-feed checking)** — an independent
> branded workspace over upstream crates: `wry` for native WebViews, `tao`
> for native windows. Debian packages are implemented; other installer
> formats (MSI/NSIS/AppImage/…) are not yet implemented and are reported
> as unsupported rather than faked.

## Why Petrel

| Property             | Petrel target                                                        |
| -------------------- | -------------------------------------------------------------------- |
| RAM footprint        | Minimal; optional Ultralite profile for 2–4 GB machines              |
| Startup              | Extremely fast, lazy module loading                                  |
| Bundle size          | Small — no bundled Chromium                                         |
| Rendering            | Native WebViews: WebView2 (Windows), WebKitGTK (Linux), WKWebView (macOS) |
| Backend              | Rust, modular crates, selective Tokio usage                         |
| Language             | Rust + HTML/CSS/JS/TS (vanilla, React, Vue, Svelte templates)      |
| Security             | Capability-based permissions, principle of least privilege           |

## Repository layout

```
crates/
  runtime            petrel-runtime   – top-level application facade (Builder/Runtime)
  runtime-core       petrel-runtime-core – config, hardware profiles, lifecycle, errors
  window-manager     petrel-window-manager – native windows, state persistence
  ipc                petrel-ipc      – optimized frontend↔backend messaging
  resource-manager   petrel-resource-manager – memory tracking, budgets, cleanup
  rendering          petrel-rendering – native WebView wrapper (wry)
  native-integration  petrel-native-integration – OS helpers (system info, probes)
  process-manager    petrel-process-manager – managed child processes
  plugin-system      petrel-plugin-system – plugin trait, registry, lifecycle
  security           petrel-security  – capabilities, permissions, scopes
  networking         petrel-networking – optional raw TCP primitives
  database           petrel-database  – optional JSON key/value store
  updater           petrel-updater   – update feeds, SHA-256, gated install
  bundler           petrel-bundler   – portable bundles + Debian packages
  cli               petrel-cli       – `petrel` developer CLI
  sdk               petrel-sdk       – public SDK facade
  test-suite        petrel-test-suite – benchmark suite (`petrel-bench`)
packages/
  javascript-api     @petrel/js      – runtime bridge (invoke, listen, …)
  typescript-api     @petrel/ts      – typed wrappers over the bridge
  templates          project templates (vanilla, React, Vue, Svelte)
plugins/
  filesystem notification clipboard dialog shortcut process
benchmarks/  examples/  documentation/  tests/  tools/
```

## Hardware profiles

Petrel ships three built-in profiles; explicit user settings always win over
auto-detection.

- **ultralite** – 2–4 GB RAM: minimal services, lazy init, reduced animations, on-demand plugins
- **balanced**    – 4–8 GB RAM: standard features, moderate caching
- **performance** – 8 GB+ RAM: advanced caching, more background processing

## Quickstart

```bash
cargo build --workspace
petrel create hello && cd hello
petrel dev
```

See `documentation/` for architecture, security model, and benchmarking methodology.

## Examples

- **`petrel-hello`** — vertical slice: native window + IPC commands + resource stats.
- **`petrel-opencode-ui`** — an OpenCode-style chat TUI built with Petrel (live Rust
  `chat` IPC command behind the composer):

<p align="center">
  <img src="assets/screenshot-opencode-ui.png" width="900" alt="OpenCode-style UI built with Petrel" />
</p>

- **`petrel-bench-dashboard`** — live CPU/RAM/FPS dashboard that runs the benchmark
  suite from the GUI and exports reports.

```bash
cargo run -p petrel-hello
cargo run -p petrel-opencode-ui
cargo run -p petrel-bench-dashboard
```

## Testing & Benchmarks

```bash
cargo test --workspace                       # 94 tests: unit + integration
cargo run -p petrel-test-suite --bin petrel-bench --list
cargo run -p petrel-test-suite --bin petrel-bench            # quick suite (18 categories)
cargo run -p petrel-test-suite --bin petrel-bench -- ipc --compare --out-dir results/
```

The suite measures real workloads (IPC, events, memory, CPU, filesystem, SQLite,
network loopback, plugins, security, startup, frontend DOM, build timings,
stability) and exports JSON/CSV/HTML reports. CI (`.github/workflows/ci.yml`)
runs quality (fmt/clippy/tests), TypeScript, Windows/macOS cross-checks, an
Xvfb GUI smoke test, and benchmarks.

## Documentation

- **[Complete PDF documentation](petrel-documentation.pdf)** — 16 pages with
  architecture/startup/IPC/plugin diagrams, measured benchmark charts, and
  screenshots. Source: `documentation/petrel.tex`
  (`cd documentation && pdflatex petrel.tex` twice). Figures are regenerable
  with `python3 documentation/assets/make_figures.py`.
- `documentation/architecture.md` — crate map and startup/IPC design.
- `documentation/security.md` — capability model and known gaps.
- `documentation/benchmarking.md` — methodology and recorded baselines.
- `documentation/migration.md` — mapping from Tauri concepts.
- `DECISIONS.md` / `PROGRESS.md` / `BACKLOG.md` — design decisions and status.

## License

Dual-licensed under MIT OR Apache-2.0 (see `LICENSE-MIT`, `LICENSE-APACHE`).
