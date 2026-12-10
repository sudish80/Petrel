# Progress

Each cycle records what changed, which files were touched, and the result.

## Cycle 1 — 2026-12-03

- **ORIENT**: Repo has no commits yet; all project files are untracked. Prior
  review found broken IPC wiring, incomplete config parsing, template
  dependency errors, plugin/resource bugs, and overpromised JS/TS APIs.
- **PICK**: P0 item 1 — finish and verify the IPC/window runtime repair that
  was started before an environment restart.
- **BUILD**: Completed 2026-12-10. Fixed `petrel-runtime` compile errors
  (missing `IpcResponse` import, `pending_exit` borrow, `bus` move into the
  IPC-handler closure, overflowing test literal); fixed the `IpcResponse`
  wire format (`kind` is now `Ok`/`Err`, matching the injected bridge);
  fixed plugin `dependency_order` so missing dependencies report
  `UnmetDependencies` on the declaring plugin; fixed CLI identifier
  sanitization for hyphenated project names; corrected one impossible
  assertion in the CLI template test. Result: `cargo test --workspace`
  40/40 pass, `cargo clippy -- -D warnings` clean, `cargo fmt --check`
  clean, manually verified a generated project compiles with
  `cargo check`.
- **NEXT (Cycle 2)**: Follow the P2/Phase roadmap in order — generated-project
  integration test, clipboard/dialog plugins, GUI + TypeScript verification,
  then Phase 5/6 (`optimize`, packaging, updater).

## Cycle 2 — 2026-12-10

- **Step 1**: Initial commit (`69307fa`) on `main`; P0/P1 verification recorded
  in `BACKLOG.md`.
- **Step 2**: Added `generated_project_compiles_with_cargo_check` integration
  test — `petrel create` + `cargo check --offline` in a temp project with its
  own target dir. Passes (~127 s; slowest test in the suite).
- **Step 3**: Implemented the clipboard and dialog plugins (previously
  6-line scaffolds). Both follow the filesystem-plugin pattern with an
  injectable backend trait (fake backends in tests: 3 + 4 tests) and a
  system backend using only `std` + platform tools (`wl-copy`/`xclip`/
  `xsel`, `pbcopy`/`pbpaste`, `clip`/`Get-Clipboard`; `zenity`/`kdialog`,
  `osascript`, PowerShell MessageBox). Added JS/TS wrappers
  (`clipboard.readText/writeText`, `dialog.message/confirm`) and removed
  stale `app:exit` TODO comments. Still scaffolds: notification, shortcut,
  process plugins.
- **Step 4**: GUI + TypeScript verification. TypeScript: both packages
  compile with 0 diagnostics via the TypeScript 6.0.3 compiler API (VS Code
  bundle ships `typescript.js` but no `tsc.js` CLI shim); tsconfigs moved
  from `moduleResolution: node` (deprecated in TS 6) to `bundler`; added a
  `typescript` CI job. GUI: a display is present and `examples/hello`
  launches verified (window `IsViewable`, 720×480, clean stderr, runs to
  timeout), plus a system-clipboard smoke run that correctly reports the
  missing clipboard tool. Screenshots remain blocked — Mutter ignores
  external raise/move/activate/hide attempts while the focused fullscreen
  terminal covers the app window (see `BLOCKED.md`, narrowed).
- **Step 5**: Phase 5/6 slices. `petrel optimize` reports hardware/profile
  and recommended `[profile.release]` settings, `--apply` writes only the
  missing keys (idempotent; CLI test added). `petrel-bundler` creates
  portable bundles (binary + extras + `petrel-package.json` manifest with
  sizes and FNV-1a checksums); other formats and signing error honestly;
  `petrel package [--format] [--binary]` wired up with an end-to-end test.
  `petrel-updater` parses JSON feeds and selects the newest newer release
  (plus caller-verified selection); `petrel update --feed` is check-only.
  Full suite, clippy, and fmt re-verified after the changes.
- **Step 6**: Implemented the remaining three plugin scaffolds, completing
  the plugin set. `process` wraps `petrel-process-manager` with a
  deny-by-default program allowlist from plugin config (real `echo` test).
  `notification` sends via platform tools (`notify-send`/`osascript`/
  PowerShell toast env payload). `shortcut` is an honest local accelerator
  registry — validated/normalized bindings, explicitly *not* OS-global
  hotkeys (see `DECISIONS.md`). JS/TS wrappers added; `tsc` re-verified
  clean (13 files).
- **Step 7 (P2 hardening)**: Added core-command tests (`app:exit` recording,
  missing-window close error, emit/emit_to envelopes, owner-thread check);
  reviewed the three `unsafe Send/Sync` wrappers and added thread-affinity
  enforcement (runtime owner-thread checks in `create_window`/`run`,
  per-method checks in `WebViewHandle` returning `RenderError::WrongThread`)
  with safety notes at each wrapper; ran the release benchmark suite and
  recorded the dated baseline (with caveats) in
  `documentation/benchmarking.md`; documentation round (README status,
  architecture plugins table, security model).
- **Step 8 (cross-platform)**: Hardware detection reads real RAM on Linux,
  macOS, and Windows (pure parsers fixture-tested for all three OSes, exact
  profile-boundary tests); `resource-manager` memory probes for macOS/Windows
  replace the `(0, 0)` stub. All pure-Rust crates cross-check clean (zero
  warnings) for Windows and macOS targets locally; added the CI
  `cross-check` job.
- **Step 9 (templates)**: Added Vue and Svelte project templates (CDN
  quickstart pattern matching the React template; Svelte compiles its
  component in-browser via the Svelte 4 compiler ESM build, with a comment
  directing production apps to precompile). Fixed a latent bug found by the
  new test: `petrel create` now substitutes placeholders in `ui/index.html`
  too (React template title was affected).
- **Step 10 (window:create)**: Frontend `window:create` implemented as a
  queued command — the IPC handler validates and enqueues, the event loop
  drains on `MainEventsCleared` and creates windows on the owner thread
  (`WindowManager` now takes `&EventLoopWindowTarget`). JS/TS wrappers
  added. GUI smoke-verified end-to-end (second window created from page
  JS, confirmed via X11). The smoke test also exposed a real bug unit tests
  could not see: IPC responses were embedded as JS objects while the bridge
  resolver `JSON.parse`s its argument, so real `invoke()` promises never
  settled — fixed by double-serializing to a JS string literal in the
  runtime and tolerating either form in the bridge.
- **Step 11 (Phase 6 remainder)**: Updater gained a FIPS-tested streaming
  SHA-256 (its streaming test caught a real block-buffer bug), release
  `url`/`checksum` fields, and `install_update` — checksum + caller-verifier
  gated, atomic copy into place; CLI `--install` refuses honestly (no
  verifier configured). Bundler gained real `.deb` output via system
  `dpkg-deb` (verified with `dpkg-deb --info/--contents` in tests) behind a
  shared request validator and a `create_package` dispatcher; MSI/rpm/
  AppImage/macOS formats and code signing remain reported-unsupported.
- **Step 12 (GUI CI)**: Added a `gui-smoke` CI job running the hello example
  under Xvfb (window-tree assertion + screenshot artifact upload).
  `BLOCKED.md` updated: local screenshots remain occluded by Mutter, and
  the CI job has not run yet (no remote configured).
- **Step 13 (test architecture)**: Built `petrel-test-suite` + `petrel-bench`
  CLI implementing all 20 specified areas as 18 runner categories with real
  workloads (IPC/events/memory/CPU/filesystem/SQLite/network/plugins/
  security/startup/stability/build/frontend-headless probes, honest
  Skipped/Unsupported reporting), stats (min/max/mean/median/stddev/
  P50/P95/P99), per-category timeout + panic isolation, baseline-vs-custom
  comparison (--compare), and JSON/CSV/HTML/history exports. Every category
  was executed live during development (real bugs found & fixed: HTTP
  status windows() length, frontend temp dir, dependency-tree parsing,
  SHA-256 streaming buffer). Added `examples/bench-dashboard` Petrel app
  (live CPU/RAM polling, async suite runs, FPS meter, charts, export).
  Local disk filled to 100% during the session (672 MiB free at commit
  time) — freed space by removing stale build artifacts.
