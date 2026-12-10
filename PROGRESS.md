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
