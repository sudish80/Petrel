//! The Petrel runtime facade.
//!
//! [`Builder`] assembles configuration, capabilities, plugins and
//! resource management into a [`Runtime`]. A runtime owns the event
//! loop, native windows, the IPC bus, and the plugin registry.

pub mod bridge;
pub mod config;

use std::collections::HashSet;
use std::sync::Arc;

use parking_lot::Mutex;
use serde_json::Value;
use tao::event::{Event, WindowEvent};
use tao::event_loop::ControlFlow;
use tao::event_loop::EventLoop;

use petrel_ipc::{EventEnvelope, IpcBus, IpcRequest, IpcResponse, PermissionChecker};
use petrel_plugin_system::{Plugin, PluginContext, PluginRegistry};
use petrel_resource_manager::{ResourceLimits, ResourceManager};
use petrel_runtime_core::hardware::ProfileSettings;
use petrel_runtime_core::lifecycle::LifecycleState;
use petrel_runtime_core::{AppManifest, DetectedHardware, Error, HardwareProfile};
use petrel_security::{Capabilities, ScopeArgs};
use petrel_window_manager::{WindowManager, WindowOptions};

pub use config::RuntimeConfig;

/// Builds and configures a [`Runtime`].
#[derive(Default)]
pub struct Builder {
    config: RuntimeConfig,
    plugins: Vec<Box<dyn Plugin>>,
    resource_limits: ResourceLimits,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the application manifest.
    pub fn manifest(mut self, manifest: AppManifest) -> Self {
        self.config.manifest = manifest;
        self
    }

    /// Explicitly set the hardware profile (never overridden by detection).
    pub fn profile(mut self, profile: HardwareProfile) -> Self {
        self.config.profile_override = Some(profile);
        self
    }

    /// Provide the capability sets (permissions).
    pub fn capabilities(mut self, capabilities: Capabilities) -> Self {
        self.config.capabilities = capabilities;
        self
    }

    /// Replace the runtime configuration wholesale (for example loaded
    /// from `petrel.toml`).
    pub fn config(mut self, config: RuntimeConfig) -> Self {
        self.config = config;
        self
    }

    /// Override the application data directory.
    pub fn data_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.config.data_dir = Some(dir);
        self
    }

    /// Register a plugin.
    pub fn plugin(mut self, plugin: Box<dyn Plugin>) -> Self {
        self.plugins.push(plugin);
        self
    }

    /// Configure resource limits.
    pub fn resource_limits(mut self, limits: ResourceLimits) -> Self {
        self.resource_limits = limits;
        self
    }

    /// Build the runtime (detects hardware if no explicit profile).
    pub fn build(self) -> Result<Runtime, Error> {
        let hardware = DetectedHardware::detect();
        let profile = self
            .config
            .profile_override
            .unwrap_or_else(|| hardware.default_profile());
        let settings = ProfileSettings::for_profile(profile);

        let data_dir = self
            .config
            .data_dir
            .clone()
            .unwrap_or_else(|| app_data_dir(&self.config.manifest));
        std::fs::create_dir_all(&data_dir).map_err(Error::Io)?;

        let local_commands: Arc<Mutex<HashSet<String>>> = Arc::new(Mutex::new(HashSet::new()));
        let caps = Arc::new(AclChecker {
            caps: self.config.capabilities.clone(),
            local: local_commands.clone(),
        });
        let bus = IpcBus::new(caps.clone());
        if settings.event_batching {
            bus.enable_batching(32);
        }

        let resources = Arc::new(Mutex::new(ResourceManager::new(self.resource_limits)));
        let windows = Arc::new(MainThreadWindowManager(parking_lot::Mutex::new(
            WindowManager::new(data_dir.clone()),
        )));
        let manifest = self.config.manifest.clone();
        let pending_exit: Arc<Mutex<Option<i32>>> = Arc::new(Mutex::new(None));
        let pending_windows: Arc<Mutex<Vec<PendingWindow>>> = Arc::new(Mutex::new(Vec::new()));

        // Core commands exposed to the frontend SDK (compiled in, trusted).
        core_commands(
            &bus,
            &local_commands,
            &manifest,
            &hardware,
            &windows,
            &pending_exit,
            &pending_windows,
        )?;

        let plugin_ctx = PluginContext {
            data_dir: data_dir.clone(),
            config_dir: data_dir.clone(),
            config: self.config.plugin_config.clone(),
        };
        let mut registry = PluginRegistry::new(plugin_ctx);
        for plugin in self.plugins {
            registry
                .register(plugin)
                .map_err(|e| Error::Plugin(e.to_string()))?;
        }
        registry
            .initialize_all()
            .map_err(|e| Error::Plugin(e.to_string()))?;
        let registry = Arc::new(Mutex::new(registry));
        // Plugins are only wired up when their permissions are granted.
        for command in registry.lock().commands() {
            if self
                .config
                .capabilities
                .authorize_flat(command.name)
                .is_ok()
            {
                bus.register(
                    command.name,
                    Arc::new(PluginCommandAdapter(command.handler)),
                );
            }
        }
        let plugins = registry.clone();
        {
            let local = local_commands.clone();
            let plugins2 = registry.clone();
            bus.on("plugin:list", move |_| {
                let list = plugins2
                    .lock()
                    .list()
                    .into_iter()
                    .map(|(name, version, state)| {
                        serde_json::json!({ "name": name, "version": version, "state": format!("{state:?}") })
                    })
                    .collect::<Vec<_>>();
                Ok(serde_json::Value::Array(list))
            });
            local.lock().insert("plugin:list".into());
        }

        Ok(Runtime {
            manifest: self.config.manifest,
            profile: settings,
            hardware,
            bus,
            resources,
            plugins,
            windows,
            lifecycle: Mutex::new(LifecycleState::Starting),
            local_commands,
            pending_exit,
            pending_windows,
            owner_thread: std::thread::current().id(),
        })
    }
}

fn core_commands(
    bus: &IpcBus,
    local: &Arc<Mutex<HashSet<String>>>,
    manifest: &AppManifest,
    hardware: &DetectedHardware,
    windows: &Arc<MainThreadWindowManager>,
    pending_exit: &Arc<Mutex<Option<i32>>>,
    pending_windows: &Arc<Mutex<Vec<PendingWindow>>>,
) -> Result<(), Error> {
    let manifest_owned = manifest.clone();
    bus.on("app:manifest", move |_| {
        serde_json::to_value(&manifest_owned)
            .map_err(|e| petrel_ipc::IpcError::command("app:manifest", e.to_string()))
    });
    local.lock().insert("app:manifest".into());

    let version = manifest.version.clone();
    bus.on("app:version", move |_| {
        Ok(serde_json::Value::String(version.clone()))
    });
    local.lock().insert("app:version".into());

    let hw = *hardware;
    bus.on("system:info", move |_| {
        Ok(serde_json::json!({
            "os": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "logicalCpus": hw.logical_cpus,
            "totalRamBytes": hw.total_ram_bytes,
            "availableRamBytes": hw.available_ram_bytes,
        }))
    });
    local.lock().insert("system:info".into());

    {
        let windows = windows.clone();
        bus.on("window:close", move |payload| {
            let label = payload
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("main");
            windows
                .0
                .lock()
                .close(label)
                .map_err(|e| petrel_ipc::IpcError::command("window:close", e.to_string()))?;
            Ok(serde_json::Value::Null)
        });
    }
    local.lock().insert("window:close".into());

    for (cmd, op) in [
        ("window:minimize", WindowOp::Minimize),
        ("window:maximize", WindowOp::Maximize),
        ("window:set_title", WindowOp::SetTitle),
        ("window:is_maximized", WindowOp::IsMaximized),
    ] {
        let windows = windows.clone();
        bus.on(cmd.to_string(), move |payload| {
            let label = payload
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("main");
            let wm = windows.0.lock();
            let handle = wm.get(label).ok_or_else(|| {
                petrel_ipc::IpcError::command(cmd, format!("no window `{label}`"))
            })?;
            let value = match op {
                WindowOp::Minimize => {
                    handle.window.set_minimized(true);
                    serde_json::Value::Null
                }
                WindowOp::Maximize => {
                    handle.window.set_maximized(true);
                    serde_json::Value::Null
                }
                WindowOp::SetTitle => {
                    let title = payload.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    handle.window.set_title(title);
                    serde_json::Value::Null
                }
                WindowOp::IsMaximized => serde_json::Value::Bool(handle.window.is_maximized()),
            };
            Ok(value)
        });
        local.lock().insert(cmd.to_string());
    }

    {
        let pending = pending_exit.clone();
        bus.on("app:exit", move |payload| {
            *pending.lock() = Some(extract_exit_code(payload));
            Ok(serde_json::Value::Null)
        });
    }
    local.lock().insert("app:exit".into());

    {
        // Frontend window creation is queued: tao windows may only be
        // created on the event-loop thread, while IPC handlers can run
        // on the WebView callback thread. The run loop drains this queue
        // on `MainEventsCleared` (see `Runtime::drain_pending_windows`).
        let pending = pending_windows.clone();
        bus.on("window:create", move |payload| {
            let request = parse_window_create(payload)?;
            let label = request.label.clone();
            pending.lock().push(request);
            Ok(serde_json::json!({ "queued": true, "label": label }))
        });
    }
    local.lock().insert("window:create".into());

    Ok(())
}

/// A frontend-requested window creation (`window:create`), queued until
/// the event loop can create it on the owner thread.
#[derive(Debug, Clone)]
struct PendingWindow {
    label: String,
    options: WindowOptions,
    html: String,
}

/// Parse and validate a `window:create` payload:
/// `{ label, html, title?, width?, height? }`.
fn parse_window_create(payload: &Value) -> Result<PendingWindow, petrel_ipc::IpcError> {
    let command = "window:create";
    let label = payload
        .get("label")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| petrel_ipc::IpcError::command(command, "missing `label`"))?
        .to_string();
    let html = payload
        .get("html")
        .and_then(|v| v.as_str())
        .ok_or_else(|| petrel_ipc::IpcError::command(command, "missing `html`"))?
        .to_string();
    let title = payload
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or(&label)
        .to_string();
    let width = payload
        .get("width")
        .and_then(|v| v.as_f64())
        .unwrap_or(800.0);
    let height = payload
        .get("height")
        .and_then(|v| v.as_f64())
        .unwrap_or(600.0);
    Ok(PendingWindow {
        label,
        options: WindowOptions {
            title,
            width,
            height,
            ..Default::default()
        },
        html,
    })
}

/// Verify `current` is the thread that built/owns a runtime or window.
/// `tao`/`wry` objects are main-thread affine; the `unsafe Send/Sync`
/// wrappers around them are only sound while this discipline holds, so
/// entry points check it and fail with a typed error instead of UB.
fn check_owner_thread(
    owner: std::thread::ThreadId,
    current: std::thread::ThreadId,
) -> Result<(), Error> {
    if current == owner {
        Ok(())
    } else {
        Err(Error::Window(
            "runtime used from a non-owner thread (tao windows and wry WebViews are main-thread affine)".into(),
        ))
    }
}

/// Extract the requested exit code from an `app:exit` payload.
///
/// Absent or non-numeric `code` values default to `0`.
fn extract_exit_code(payload: &Value) -> i32 {
    payload
        .get("code")
        .and_then(|v| v.as_i64())
        .unwrap_or(0)
        .clamp(i32::MIN as i64, i32::MAX as i64) as i32
}

#[derive(Clone, Copy)]
enum WindowOp {
    Minimize,
    Maximize,
    SetTitle,
    IsMaximized,
}

/// Window state is only accessed from the application main loop; tao
/// windows hold platform pointers that are otherwise not thread-safe.
///
/// SAFETY: the runtime records its building thread and refuses
/// `create_window`/`run` from any other thread (`check_owner_thread`),
/// and window creation plus the event loop — the paths that touch
/// `tao::Window` objects — only happen there. IPC handlers that operate
/// on windows run inside wry's IPC callback on the platform main
/// thread, the same thread that created the windows.
struct MainThreadWindowManager(parking_lot::Mutex<WindowManager>);

unsafe impl Send for MainThreadWindowManager {}
unsafe impl Sync for MainThreadWindowManager {}

/// Adapts plugin command handlers to the IPC bus handler trait.
struct PluginCommandAdapter(petrel_plugin_system::PluginHandler);

impl petrel_ipc::CommandHandler for PluginCommandAdapter {
    fn handle(&self, payload: &Value) -> Result<Value, petrel_ipc::IpcError> {
        self.0(payload).map_err(|e| petrel_ipc::IpcError::command("plugin", e.to_string()))
    }
}

#[derive(Clone)]
struct AclChecker {
    caps: Capabilities,
    local: Arc<Mutex<HashSet<String>>>,
}

impl PermissionChecker for AclChecker {
    fn check(&self, command: &str, payload: &Value) -> Result<(), petrel_ipc::IpcError> {
        // Commands compiled into the application binary are trusted by
        // construction; everything else requires an explicit permission.
        if self.local.lock().contains(command) {
            return Ok(());
        }
        let path = payload.get("path").and_then(|v| v.as_str());
        let exe = payload.get("command").and_then(|v| v.as_str());
        let args = match (path, exe) {
            (Some(p), Some(e)) => ScopeArgs::new().path(p).exe(e),
            (Some(p), None) => ScopeArgs::new().path(p),
            (None, Some(e)) => ScopeArgs::new().exe(e),
            (None, None) => ScopeArgs::new(),
        };
        self.caps
            .authorize(command, &args)
            .map_err(|e| petrel_ipc::IpcError::Permission(e.to_string()))
    }
}

/// The running Petrel application.
pub struct Runtime {
    manifest: AppManifest,
    profile: ProfileSettings,
    hardware: DetectedHardware,
    pub bus: IpcBus,
    pub resources: Arc<Mutex<ResourceManager>>,
    plugins: Arc<Mutex<PluginRegistry>>,
    windows: Arc<MainThreadWindowManager>,
    lifecycle: Mutex<LifecycleState>,
    local_commands: Arc<Mutex<HashSet<String>>>,
    pending_exit: Arc<Mutex<Option<i32>>>,
    /// Frontend `window:create` requests waiting for the event loop.
    pending_windows: Arc<Mutex<Vec<PendingWindow>>>,
    /// Thread that built this runtime. `tao` windows must be created and
    /// the event loop run on this (main) thread; see `check_owner_thread`.
    owner_thread: std::thread::ThreadId,
}

impl Runtime {
    /// Register an application command handler (trusted, compiled in).
    pub fn on<F>(&self, name: &str, handler: F)
    where
        F: Fn(&Value) -> Result<Value, petrel_ipc::IpcError> + Send + Sync + 'static,
    {
        self.local_commands.lock().insert(name.to_string());
        self.bus.on(name.to_string(), handler);
    }

    /// Emit an event to the frontend (broadcasts to all windows).
    pub fn emit(&self, name: &str, payload: Value) {
        self.bus.emit(EventEnvelope {
            name: name.into(),
            payload,
            target: None,
        });
    }

    /// Emit an event to a single window.
    pub fn emit_to(&self, label: &str, name: &str, payload: Value) {
        self.bus.emit(EventEnvelope {
            name: name.into(),
            payload,
            target: Some(label.to_string()),
        });
    }

    /// Create a window with the given HTML content and options.
    ///
    /// The window's WebView is wired to the IPC bus: messages posted by
    /// the frontend bridge (`window.ipc.postMessage`) are parsed as
    /// [`IpcRequest`]s, dispatched through [`IpcBus::handle`], and the
    /// serialized [`IpcResponse`] is delivered back to the page via
    /// `window.__petrel_resolve__`. Malformed request JSON is ignored.
    pub fn create_window(
        &self,
        event_loop: &EventLoop<()>,
        label: &str,
        options: WindowOptions,
        html: String,
    ) -> Result<(), Error> {
        self.create_window_with_target(event_loop, label, options, html)
    }

    /// Create a window from an event-loop target (used by the run loop
    /// to drain queued frontend `window:create` requests).
    fn create_window_with_target(
        &self,
        target: &tao::event_loop::EventLoopWindowTarget<()>,
        label: &str,
        options: WindowOptions,
        html: String,
    ) -> Result<(), Error> {
        check_owner_thread(self.owner_thread, std::thread::current().id())?;
        let content = petrel_rendering::WebViewContent {
            html: Some(html),
            url: None,
            initialization_scripts: Vec::new(),
            bridge_script: Some(bridge::BRIDGE_SCRIPT.to_string()),
        };
        let viewport = petrel_rendering::ViewportConfig::from_profile(&self.profile);
        let bus = self.bus.clone();
        let windows = self.windows.clone();

        // The IPC handler needs the WebView handle to evaluate responses;
        // it is placed in this slot as soon as the WebView exists.
        let response_view: Arc<Mutex<Option<petrel_rendering::WebViewHandle>>> =
            Arc::new(Mutex::new(None));
        let handler_view = response_view.clone();
        let handler_bus = bus.clone();

        let webview = {
            let mut wm = windows.0.lock();
            wm.create_window_with_builder(
                target,
                label,
                options,
                content,
                viewport,
                move |builder| {
                    builder.with_ipc_handler(move |body: String| {
                        let Some(response) = handle_inbound(&body, &handler_bus) else {
                            return; // malformed request JSON: ignore, no panic
                        };
                        // Serialize twice: the inner call produces the
                        // response JSON text, the outer call wraps it as a
                        // JS string literal for the bridge resolver (which
                        // JSON.parses its argument). Embedding the inner
                        // text directly would pass an object, which the
                        // resolver cannot parse — invoke() would hang.
                        let js = serde_json::to_string(&response)
                            .ok()
                            .and_then(|json_text| serde_json::to_string(&json_text).ok())
                            .map(|js_string| format!("window.__petrel_resolve__({js_string});"));
                        if let Some(js) = js {
                            if let Some(view) = handler_view.lock().as_ref() {
                                let _ = view.evaluate(&js);
                            }
                        }
                    })
                },
            )
            .map_err(|e| Error::Window(e.to_string()))?
        };
        *response_view.lock() = Some(webview.clone());

        let router = WebViewRouter {
            bus,
            webview,
            label: label.to_string(),
        };
        router.install();
        Ok(())
    }

    /// Create all queued frontend `window:create` windows on the
    /// event-loop thread. Failures are reported to stderr and do not
    /// stop the loop (one bad label must not kill the app).
    fn drain_pending_windows(&self, target: &tao::event_loop::EventLoopWindowTarget<()>) {
        let pending: Vec<PendingWindow> = std::mem::take(&mut *self.pending_windows.lock());
        for request in pending {
            if let Err(e) = self.create_window_with_target(
                target,
                &request.label,
                request.options,
                request.html,
            ) {
                eprintln!(
                    "petrel: failed to create queued window `{}`: {e}",
                    request.label
                );
            }
        }
    }

    /// Run the application main loop.
    pub fn run(self, event_loop: EventLoop<()>) -> ! {
        // The event loop owns the main thread; running it anywhere else
        // would touch tao windows off-thread. Fail loudly at startup.
        check_owner_thread(self.owner_thread, std::thread::current().id())
            .expect("Petrel runtime must run on the thread that built it");
        *self.lifecycle.lock() = LifecycleState::Running;
        let runtime = Arc::new(self);
        // Exit code requested via `app:exit` (or `None` when the loop
        // ends normally, e.g. the last window closed).
        let mut exit_code: Option<i32> = None;

        event_loop.run(move |event, el, control_flow| {
            *control_flow = ControlFlow::Wait;

            match event {
                Event::WindowEvent {
                    event: WindowEvent::CloseRequested,
                    window_id,
                    ..
                } => {
                    let label = window_label(&runtime, window_id);
                    if let Some(label) = label {
                        runtime.windows.0.lock().close(&label).ok();
                        runtime.resources.lock().run_cleanup();
                    }
                    // Closing the last window ends the application.
                    if runtime.windows.0.lock().is_empty() {
                        *control_flow = ControlFlow::Exit;
                    }
                }
                Event::WindowEvent {
                    event: WindowEvent::Destroyed,
                    window_id,
                    ..
                } => {
                    // A window destroyed without going through
                    // `CloseRequested`: drop our handle, capturing and
                    // persisting its state first.
                    if let Some(label) = window_label(&runtime, window_id) {
                        runtime.windows.0.lock().remove(&label);
                    }
                    if runtime.windows.0.lock().is_empty() {
                        *control_flow = ControlFlow::Exit;
                    }
                }
                Event::MainEventsCleared => {
                    runtime.drain_pending_windows(el);
                    runtime.tick();
                    if let Some(code) = runtime.pending_exit.lock().take() {
                        exit_code = Some(code);
                        *runtime.lifecycle.lock() = LifecycleState::Stopping;
                        *control_flow = ControlFlow::ExitWithCode(code);
                    }
                }
                Event::LoopDestroyed => {
                    *runtime.lifecycle.lock() = LifecycleState::Stopping;
                    runtime.plugins.lock().cleanup_all();
                    let wm = runtime.windows.0.lock();
                    wm.persist().ok();
                    *runtime.lifecycle.lock() = LifecycleState::Stopped;

                    // Exit with the requested code only when nonzero; a
                    // zero or normal exit already terminates via tao and
                    // must not skip the cleanup above.
                    if let Some(code) = exit_code {
                        if code != 0 {
                            std::process::exit(code);
                        }
                    }
                }
                _ => {}
            }
        })
    }

    /// Per-frame maintenance: idle cleanup, event batching flush.
    fn tick(&self) {
        let resources = self.resources.lock();
        if self.profile.idle_cleanup && resources.should_compact().unwrap_or(false) {
            resources.run_cleanup();
        }
        drop(resources);
        self.bus.flush();
    }

    /// The application manifest.
    pub fn manifest(&self) -> &AppManifest {
        &self.manifest
    }

    /// Current lifecycle state.
    pub fn lifecycle(&self) -> LifecycleState {
        *self.lifecycle.lock()
    }

    /// Active hardware profile settings.
    pub fn profile(&self) -> &ProfileSettings {
        &self.profile
    }

    /// Detected hardware snapshot.
    pub fn hardware(&self) -> DetectedHardware {
        self.hardware
    }

    /// Resource statistics.
    pub fn resource_stats(&self) -> petrel_resource_manager::ResourceStats {
        self.resources.lock().stats()
    }
}

struct WebViewRouter {
    bus: IpcBus,
    webview: petrel_rendering::WebViewHandle,
    label: String,
}

/// Event subscriptions deliver on the emitter thread; Petrel only emits
/// from the application main loop, so the WebView handle is only ever
/// used there. wry/WebKitGTK objects are main-thread affine.
///
/// SAFETY: `WebViewHandle` methods verify the creating thread and
/// return `WrongThread` off-thread (the router ignores evaluation
/// errors), so even a stray off-thread `emit` drops the event instead
/// of invoking WebKitGTK unsafely.
struct UnsafeSendWebView(petrel_rendering::WebViewHandle);

unsafe impl Send for UnsafeSendWebView {}
unsafe impl Sync for UnsafeSendWebView {}

/// Whether an event envelope should be delivered to the window `label`.
fn matches_target(target: &Option<String>, label: &str) -> bool {
    target.as_deref().is_none_or(|t| t == label)
}

impl WebViewRouter {
    fn install(&self) {
        // Route events to this window's page: broadcasts (no target) and
        // events targeted at this window's label.
        let webview = Arc::new(UnsafeSendWebView(self.webview.clone()));
        let label = self.label.clone();
        self.bus.subscribe(Arc::new(move |event: &EventEnvelope| {
            if matches_target(&event.target, &label) {
                let payload =
                    serde_json::to_string(&event.payload).unwrap_or_else(|_| "null".into());
                let js = format!(
                    "window.dispatchEvent(new CustomEvent('petrel:{name}', {{ detail: {payload} }}));",
                    name = event.name,
                    payload = payload
                );
                let _ = webview.0.evaluate(&js);
            }
        }));
    }
}

/// Parse and dispatch a raw IPC message body.
///
/// Returns `None` (without panicking) when the body is not a valid
/// [`IpcRequest`]; otherwise returns the bus-produced response.
fn handle_inbound(body: &str, bus: &IpcBus) -> Option<IpcResponse> {
    let request = serde_json::from_str::<IpcRequest>(body).ok()?;
    Some(bus.handle(request))
}

fn window_label(runtime: &Runtime, window_id: tao::window::WindowId) -> Option<String> {
    let wm = runtime.windows.0.lock();
    wm.labels()
        .into_iter()
        .find(|label| wm.get(label).is_some_and(|h| h.window.id() == window_id))
}

fn app_data_dir(manifest: &AppManifest) -> std::path::PathBuf {
    let base = dirs::data_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
    base.join(format!("{}.{}", manifest.identifier, manifest.name))
}

/// Convenience: build a runtime from a config with defaults.
pub fn default_builder() -> Builder {
    Builder::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn inbound_request_round_trips_via_bus() {
        let bus = IpcBus::default();
        bus.on("greet", |payload| {
            let name = payload["name"].as_str().unwrap_or_default();
            Ok(json!({ "reply": format!("hi {name}") }))
        });

        let body = r#"{"id":7,"command":"greet","payload":{"name":"petrel"}}"#;
        let response = handle_inbound(body, &bus).expect("valid request should yield a response");
        assert!(matches!(response, IpcResponse::Ok { id: 7, .. }));

        // The bridge expects `{ kind: "Ok", id, value }` in JSON.
        let json = serde_json::to_string(&response).unwrap();
        assert!(
            json.contains(r#""kind":"Ok""#),
            "unexpected response JSON: {json}"
        );
        assert!(
            json.contains(r#""id":7"#),
            "unexpected response JSON: {json}"
        );
        assert!(
            json.contains(r#""reply":"hi petrel""#),
            "unexpected response JSON: {json}"
        );
    }

    #[test]
    fn malformed_inbound_request_yields_no_response() {
        let bus = IpcBus::default();
        assert!(handle_inbound("not json{", &bus).is_none());
        assert!(handle_inbound(r#"{"id":1}"#, &bus).is_none()); // missing command
        assert!(handle_inbound(r#"{"id":1,"command":42,"payload":{}}"#, &bus).is_none());
    }

    #[test]
    fn unknown_command_produces_error_response() {
        let bus = IpcBus::default();
        let body = r#"{"id":3,"command":"nope","payload":{}}"#;
        let response = handle_inbound(body, &bus).unwrap();
        assert!(matches!(response, IpcResponse::Err { id: 3, .. }));
        let json = serde_json::to_string(&response).unwrap();
        assert!(
            json.contains(r#""kind":"Err""#),
            "unexpected response JSON: {json}"
        );
        assert!(
            json.contains(r#""error":"#),
            "unexpected response JSON: {json}"
        );
    }

    #[test]
    fn event_routing_matches_target() {
        assert!(matches_target(&None, "main"));
        assert!(matches_target(&Some("main".into()), "main"));
        assert!(!matches_target(&Some("other".into()), "main"));
        assert!(!matches_target(&Some("main".into()), "other"));
    }

    #[test]
    fn exit_code_extraction_defaults_to_zero() {
        assert_eq!(extract_exit_code(&json!({})), 0);
        assert_eq!(extract_exit_code(&json!({ "code": 3 })), 3);
        assert_eq!(extract_exit_code(&json!({ "code": -1 })), -1);
        assert_eq!(extract_exit_code(&json!({ "code": "nope" })), 0);
        assert_eq!(extract_exit_code(&json!({ "code": null })), 0);
        assert_eq!(
            extract_exit_code(&json!({ "code": 99999999999999_i64 })),
            i32::MAX
        );
    }

    fn test_runtime(tag: &str) -> (Runtime, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("petrel-runtime-test-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let runtime = Builder::new()
            .manifest(AppManifest {
                name: "test-app".into(),
                version: "0.1.0".into(),
                identifier: "app.petrel.test".into(),
                ..Default::default()
            })
            .data_dir(dir.clone())
            .profile(HardwareProfile::Balanced)
            .build()
            .expect("build test runtime");
        (runtime, dir)
    }

    #[test]
    fn owner_thread_check_rejects_other_threads() {
        let current = std::thread::current().id();
        assert!(check_owner_thread(current, current).is_ok());
        let other = std::thread::spawn(|| std::thread::current().id())
            .join()
            .unwrap();
        assert_ne!(other, current);
        match check_owner_thread(other, current) {
            Err(Error::Window(msg)) => assert!(msg.contains("non-owner thread"), "{msg}"),
            other => panic!("expected window error, got {other:?}"),
        }
    }

    #[test]
    fn app_exit_records_requested_code() {
        let (runtime, dir) = test_runtime("exit");
        let response = runtime.bus.handle(IpcRequest {
            id: 1,
            command: "app:exit".into(),
            payload: json!({ "code": 3 }),
        });
        assert!(
            matches!(response, IpcResponse::Ok { id: 1, .. }),
            "{response:?}"
        );
        assert_eq!(*runtime.pending_exit.lock(), Some(3));

        let response = runtime.bus.handle(IpcRequest {
            id: 2,
            command: "app:exit".into(),
            payload: json!({}),
        });
        assert!(
            matches!(response, IpcResponse::Ok { id: 2, .. }),
            "{response:?}"
        );
        assert_eq!(*runtime.pending_exit.lock(), Some(0));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn window_close_for_missing_window_is_an_error_response() {
        let (runtime, dir) = test_runtime("close-missing");
        let response = runtime.bus.handle(IpcRequest {
            id: 1,
            command: "window:close".into(),
            payload: json!({ "label": "nope" }),
        });
        match response {
            IpcResponse::Err { id: 1, error } => {
                assert!(error.contains("nope"), "{error}");
            }
            other => panic!("expected Err for missing window, got {other:?}"),
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn emit_and_emit_to_produce_broadcast_and_targeted_envelopes() {
        let (runtime, dir) = test_runtime("emit");
        let seen = Arc::new(parking_lot::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        runtime
            .bus
            .subscribe(Arc::new(move |event: &EventEnvelope| {
                seen2.lock().push(event.clone());
            }));
        runtime.emit("hello", json!(1));
        runtime.emit_to("main", "targeted", json!(2));
        // Balanced profile enables event batching; flush before asserting.
        runtime.bus.flush();
        let seen = seen.lock();
        assert_eq!(seen.len(), 2);
        assert_eq!(seen[0].name, "hello");
        assert_eq!(seen[0].target, None);
        assert_eq!(seen[1].name, "targeted");
        assert_eq!(seen[1].target.as_deref(), Some("main"));
        drop(seen);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn window_create_queues_validated_requests() {
        let (runtime, dir) = test_runtime("window-create");

        // Missing html: error response, nothing queued.
        let response = runtime.bus.handle(IpcRequest {
            id: 1,
            command: "window:create".into(),
            payload: json!({ "label": "second" }),
        });
        assert!(
            matches!(response, IpcResponse::Err { id: 1, .. }),
            "{response:?}"
        );
        assert!(runtime.pending_windows.lock().is_empty());

        // Missing label: error response, nothing queued.
        let response = runtime.bus.handle(IpcRequest {
            id: 2,
            command: "window:create".into(),
            payload: json!({ "html": "<p>hi</p>" }),
        });
        assert!(
            matches!(response, IpcResponse::Err { id: 2, .. }),
            "{response:?}"
        );
        assert!(runtime.pending_windows.lock().is_empty());

        // Valid request: queued with parsed options (title defaults to label).
        let response = runtime.bus.handle(IpcRequest {
            id: 3,
            command: "window:create".into(),
            payload: json!({ "label": "second", "html": "<p>hi</p>", "width": 640 }),
        });
        match response {
            IpcResponse::Ok { id: 3, value } => {
                assert_eq!(value["queued"], true);
                assert_eq!(value["label"], "second");
            }
            other => panic!("expected queued Ok, got {other:?}"),
        }
        let pending = runtime.pending_windows.lock();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].label, "second");
        assert_eq!(pending[0].html, "<p>hi</p>");
        assert_eq!(pending[0].options.title, "second");
        assert_eq!(pending[0].options.width, 640.0);
        assert_eq!(pending[0].options.height, 600.0);
        drop(pending);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
