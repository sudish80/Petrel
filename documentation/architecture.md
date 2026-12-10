# Petrel architecture

## Design intent

Petrel is an independent framework that reuses proven upstream native
components rather than rewriting them:

- `wry` provides native WebViews (WebView2 / WebKitGTK / WKWebView).
- `tao` provides native windows and the platform event loop.
- `serde` provides typed IPC serialization.
- Tokio remains optional: the core uses the platform event loop, and only
  optional async extensions (networking/plugins) will pull in an async runtime.

Petrel does **not** bundle Chromium. Native WebViews are used everywhere.

## Crate map

| Crate | Responsibility |
| --- | --- |
| `petrel-runtime` | Application facade: `Builder`, `Runtime`, main loop |
| `petrel-runtime-core` | Manifest, hardware profiles, lifecycle, errors |
| `petrel-security` | Capabilities, permissions, typed scopes |
| `petrel-ipc` | Request/response envelopes, command dispatch, event bus, batching |
| `petrel-resource-manager` | Memory stats, allocation tracking, budgets, cleanup hooks |
| `petrel-window-manager` | Native windows, state persistence |
| `petrel-rendering` | Native WebView creation, bridge injection, viewport policy |
| `petrel-plugin-system` | Plugin trait, dependency ordering, registry |
| `petrel-process-manager` | Permission-gated subprocesses |
| `petrel-native-integration` | OS helpers (system info, open, notifications) |
| `petrel-networking` | Opt-in TCP primitives |
| `petrel-database` | Optional JSON key/value store (SQLite planned) |
| `petrel-updater` | Update-feed parsing, SHA-256 artifact checksums, and verifier-gated install into a directory (signature verification itself is the caller's job) |
| `petrel-bundler` | Portable bundles and Debian packages (via system `dpkg-deb`); other installer formats are reported unsupported (Phase 6) |
| `petrel-cli` | The `petrel` developer CLI |
| `petrel-sdk` | Public Rust SDK re-exports |
| `petrel-test-suite` | Benchmark/testing suite (`petrel-bench` CLI + dashboard example): 18 categories of real-workload measurements with JSON/CSV/HTML reports and a baseline-vs-custom comparison engine |

## Plugins (`plugins/`)

All six bundled plugins are implemented behind the same permission-gated
command model, with injectable backends for testing:

| Plugin | Commands | Backend notes |
| --- | --- | --- |
| `filesystem` | `fs:*` | Base-directory confinement (symlink/`..` escapes rejected) |
| `clipboard` | `clipboard:read_text`, `clipboard:write_text` | Platform tools (`wl-copy`/`xclip`/`xsel`, `pbcopy`, `clip`) |
| `dialog` | `dialog:message`, `dialog:confirm` | `zenity`/`kdialog`, `osascript`, PowerShell MessageBox |
| `process` | `process:run`, `process:spawn`, `process:kill` | `petrel-process-manager` with a deny-by-default allowlist |
| `notification` | `notification:send` | `notify-send`, `osascript`, PowerShell toast |
| `shortcut` | `shortcut:register`, `shortcut:unregister`, `shortcut:list` | Local accelerator registry only — *not* OS-global hotkeys |

## Startup path

1. `Builder::build` detects hardware unless a profile was set explicitly.
   **Explicit user settings always win.**
2. `ProfileSettings` derived from the profile control event batching, idle
   cleanup, cache budget, animation scale, worker limits and instances.
3. Capabilities are loaded; core commands are registered; plugins are
   registered, dependency-ordered and initialized.
4. Each plugin's commands are only exposed if the app grants a matching
   permission. No plugin gets unrestricted OS access by default.
5. `Runtime::create_window` creates a native window, attaches a WebView,
   injects the bridge script, and installs the event router.
6. `Runtime::run` enters the platform event loop. `MainEventsCleared`
   performs idle cleanup and flushes batched events.

## IPC

Frontend → Rust: `window.__petrel__.invoke(command, payload)` posts a JSON
envelope `{ id, command, payload }` through the native WebView IPC channel.
`IpcBus::handle` validates the command against the capability set and
dispatches to a registered handler. Rust → frontend: `Runtime::emit` creates
an `EventEnvelope` delivered as a `petrel:<name>` CustomEvent. Events are
batched in the ultralite and balanced profiles.

## Thread-safety note

`tao::Window` and `wry::WebView` are main-thread affine. They are wrapped in
documented newtypes (`MainThreadWindowManager`, `PlatformWebView`) so the
shared IPC bus can hold handles while all actual window/WebView calls happen
on the event loop.

## Upstream attribution

Petrel depends on upstream crates under their respective licenses (MIT /
Apache-2.0). We preserve upstream license obligations; upstream code is not
copied into this repository, and stable upstream native integrations are
reused rather than rewritten without measurable cause.
