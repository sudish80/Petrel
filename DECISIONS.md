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

## 2026-12-10

- **Phase 5/6 slices are honest partials.** `petrel optimize` only writes
  recommended `[profile.release]` keys that are missing (never overwrites
  user choices, idempotent). `petrel package` produces portable bundles
  only; installer formats and code signing return errors instead of fake
  success. `petrel update` checks a JSON feed and reports availability —
  it does not download, verify signatures, or install anything.
- **Clipboard/dialog plugins shell out to platform tools** (`wl-copy`/
  `xclip`/`xsel`, `zenity`/`kdialog`, `pbcopy`, `osascript`, …) via an
  injectable backend instead of adding GUI dependencies. A missing tool
  is a clear runtime error, not a panic.
- **Shortcut plugin is a local registry, not OS-global hotkeys.** Global
  grab APIs are platform-specific and unavailable via `std` alone, so the
  plugin validates/normalizes accelerators and stores bindings for the
  host app to bind locally, and says so in its docs instead of claiming
  global registration it cannot perform.
- **Process plugin is deny-by-default.** The runtime capability check is
  necessary but not sufficient; the plugin additionally requires the
  program to be on its configured `allowed_programs` allowlist.
- **SHA-256 is implemented locally, signatures stay injectable.** The
  updater ships a small FIPS-tested streaming SHA-256 for artifact
  checksums instead of adding a crypto dependency. Authenticity remains
  the caller's verifier (a closure): `install_update` refuses to install
  on checksum mismatch or verifier rejection, and the CLI refuses to
  install at all because it has no verifier configured.
- **`.deb` packaging shells out to `dpkg-deb`**, the same system-tool
  pattern as the clipboard/dialog plugins; MSI/NSIS/rpm/AppImage/macOS
  formats stay honestly `Unsupported`.
- **Main-thread discipline is enforced, not just documented.** The
  `unsafe Send/Sync` wrappers around `tao`/`wry` handles stay (the IPC bus
  must share them), but the runtime records its building thread and
  rejects `create_window`/`run` from other threads, and `WebViewHandle`
  methods return `RenderError::WrongThread` off-thread instead of
  invoking platform code unsafely.
