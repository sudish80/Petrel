# Migrating from Tauri

Petrel is not a drop-in replacement for Tauri today. The native WebView and
windowing layers (`wry`, `tao`) are the same upstream components, so concepts
map closely:

| Tauri concept | Petrel equivalent |
| --- | --- |
| `tauri::Builder` | `petrel_runtime::Builder` |
| `app.handle().emit(...)` | `Runtime::emit(...)` |
| `#[tauri::command]` | `Runtime::on("name", \|payload\| ...)` |
| `tauri.conf.json` | `petrel.toml` + typed `RuntimeConfig` |
| `@tauri-apps/api/core.invoke` | `window.__petrel__.invoke` / `@petrel/js` |
| Capabilities ACL | `Capabilities` + `CapabilitySet` + scopes |
| Tauri plugins | `petrel_plugin_system::Plugin` |

Migration steps:

1. Replace the `tauri` dependency with `petrel-sdk` (or `petrel-runtime`).
2. Register Rust commands with `Runtime::on` and return `serde_json::Value`.
3. Translate capability entries into `CapabilitySet` permissions/scopes.
4. Replace frontend imports with `@petrel/js` or `@petrel/typescript-api`.
5. Re-check permissions: Petrel does not grant plugin OS access by default.

A compatibility shim for common Tauri APIs may be added once the core
stabilizes; it will remain optional and clearly documented.
