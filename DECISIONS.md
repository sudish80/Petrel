# Decisions

Decisions are recorded so autonomous work remains explainable.

## 2026-12-03

- **Repair current code before new features.** The codebase already contains
  in-flight fixes from interrupted work; completing and verifying them is more
  valuable than starting unrelated features.
- **Use the existing dependency policy.** Add dependencies only when required
  (`toml` for real config parsing); avoid publishing/packaging assumptions
  while the repository is still pre-release.
- **Keep API surface honest.** JS/TS declarations should expose only commands
  implemented in the Rust runtime and plugins; future APIs stay documented as
  planned rather than callable.
- **Generated projects use local framework paths for now.** The framework is
  not published yet, so `petrel create` substitutes the repository root into
  template `Cargo.toml` files to make quickstart projects compile.
- **No GUI screenshot verification unless a display is available.** CI/local
  tests avoid launching real windows; UI verification is limited to static
  checks and non-GUI integration tests.
