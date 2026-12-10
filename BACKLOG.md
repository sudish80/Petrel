# Backlog

Priorities are reviewed at the start of every autonomous loop cycle.

## P0 — correctness / broken core flow

1. **Complete and verify the IPC/window runtime fixes** — frontend→Rust invoke
   response routing, targeted event routing, graceful `app:exit`, last-window
   close behavior, and window options must work together and compile.
   ✅ Compile + unit/integration verified 2026-12-10 (incl. `Ok`/`Err` wire
   format fix). GUI smoke-run verified (window viewable, correct geometry,
   clean stderr); screenshot verification still blocked by window-manager
   occlusion — see `BLOCKED.md`.
2. **Validate the in-flight config/CLI/template changes** — `petrel.toml`
   parsing, generated project dependencies, local framework paths, and
   `petrel profile` must produce a compilable generated project.
   ✅ Verified 2026-12-10: CLI tests pass and a generated project passes
   `cargo check` (automating this is item 6).
3. **Verify plugin/resource/filesystem fixes** — plugin lifecycle, resource
   accounting, and filesystem symlink confinement need test evidence.
   ✅ Verified 2026-12-10: `cargo test --workspace` green, including the
   fixed missing-dependency reporting.

## P1 — API and integration consistency

4. **Keep JS/TS API surface aligned with the Rust command surface** — only
   implemented commands should be declared; filesystem wrappers must match the
   plugin payloads.
   ✅ Done 2026-12-10: command lists aligned (clipboard/dialog wrappers
   added with the real plugins; stale `app:exit` TODOs removed) and both JS
   packages type-check with 0 diagnostics (TypeScript 6.0.3; tsconfigs
   modernized from `moduleResolution: node` to `bundler`). A `typescript`
   job was added to CI (not yet run on a remote).
5. **Run the full workspace regression suite and fix any fallout** from the
   parallel repair work.
   ✅ Done 2026-12-10: 40/40 tests pass, clippy `-D warnings` clean,
   `cargo fmt --check` clean.

## P2 — quality and hardening

6. Add integration tests for generated projects (`cargo check` in a temporary
   `petrel create` project).
   ✅ Done 2026-12-10: `generated_project_compiles_with_cargo_check` in
   `crates/cli/tests/cli.rs` (slowest test in the suite, ~2 min).
7. Add missing tests for core commands (`app:exit`, event targeting, malformed
   IPC request handling).
8. Review unsafe `Send`/`Sync` wrappers and tighten main-thread assumptions if
   possible.
9. Improve cross-platform hardware detection and native integrations.
10. Documentation update after every 5 cycles: README, architecture, migration.
