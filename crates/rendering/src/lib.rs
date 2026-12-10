//! Native WebView management built on [`wry`].
//!
//! This crate owns everything WebView-specific: construction,
//! lifecycle (reload, navigation), initialization scripts, the IPC
//! bridge hook, and rendering configuration derived from the active
//! hardware profile.

use raw_window_handle::{HasDisplayHandle, HasWindowHandle};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors reported by the rendering layer.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("cannot build WebView: {0}")]
    Build(String),
    #[error("WebView evaluate failed: {0}")]
    Evaluate(String),
    #[error("WebView navigation failed: {0}")]
    Navigate(String),
    #[error("WebView not available: {0}")]
    Missing(String),
    #[error("WebView used from a non-owner thread (WebViews are main-thread affine)")]
    WrongThread,
}

pub type Result<T> = std::result::Result<T, RenderError>;

/// Rendering configuration, derived from the hardware profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ViewportConfig {
    /// RGBA background (none = system default).
    pub background_color: Option<(u8, u8, u8, u8)>,
    /// Whether the WebView inspector/devtools is available (debug builds).
    pub devtools: bool,
    /// Whether hardware-accelerated compositing is enabled.
    pub gpu_acceleration: bool,
    /// Prefer low-power rendering where the platform supports it.
    pub low_power: bool,
    /// 0.0–1.0 animation intensity multiplier (frontend hint).
    pub animation_scale: f32,
}

impl Default for ViewportConfig {
    fn default() -> Self {
        Self {
            background_color: None,
            devtools: false,
            gpu_acceleration: true,
            low_power: false,
            animation_scale: 1.0,
        }
    }
}

impl ViewportConfig {
    /// Build a viewport config from a hardware profile's settings.
    pub fn from_profile(settings: &petrel_runtime_core::ProfileSettings) -> Self {
        Self {
            background_color: None,
            devtools: false,
            gpu_acceleration: settings.profile != petrel_runtime_core::HardwareProfile::Ultralite,
            low_power: settings.profile == petrel_runtime_core::HardwareProfile::Ultralite,
            animation_scale: settings.animation_scale,
        }
    }

    /// Apply renderer-level environment policies (called before any
    /// WebView is created).
    pub fn apply_env_policy(&self) {
        if !self.gpu_acceleration {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
        }
        if self.low_power {
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

/// What the WebView loads and how it is initialized.
#[derive(Debug, Clone, Default)]
pub struct WebViewContent {
    /// Inline HTML; mutually exclusive with `url`.
    pub html: Option<String>,
    /// Remote or bundled URL; mutually exclusive with `html`.
    pub url: Option<String>,
    /// Scripts injected before any page script runs.
    pub initialization_scripts: Vec<String>,
    /// The bridge script that defines `window.__petrel__`.
    pub bridge_script: Option<String>,
}

/// A builder for native WebViews.
#[derive(Clone)]
pub struct WebViewBuilder {
    pub content: WebViewContent,
    pub viewport: ViewportConfig,
    ipc_handler: Option<std::sync::Arc<dyn Fn(String) + Send + Sync + 'static>>,
    page_load_handler: Option<std::sync::Arc<dyn Fn(bool) + Send + Sync + 'static>>,
}

impl WebViewBuilder {
    pub fn new(content: WebViewContent, viewport: ViewportConfig) -> Self {
        Self {
            content,
            viewport,
            ipc_handler: None,
            page_load_handler: None,
        }
    }

    /// Handle messages arriving from the frontend bridge.
    pub fn with_ipc_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        self.ipc_handler = Some(std::sync::Arc::new(handler));
        self
    }

    /// Notify when a page load finishes (`true` = success).
    pub fn with_page_load_handler<F>(mut self, handler: F) -> Self
    where
        F: Fn(bool) + Send + Sync + 'static,
    {
        self.page_load_handler = Some(std::sync::Arc::new(handler));
        self
    }

    /// Attach the WebView to a native window referenced by raw handles.
    pub fn build<W>(self, window: &W) -> Result<WebViewHandle>
    where
        W: HasWindowHandle + HasDisplayHandle,
    {
        self.viewport.apply_env_policy();

        if self.content.html.is_none() && self.content.url.is_none() {
            return Err(RenderError::Missing("no html or url content".into()));
        }

        let mut wry_builder = wry::WebViewBuilder::new();

        if let Some(script) = &self.content.bridge_script {
            wry_builder = wry_builder.with_initialization_script(script.clone());
        }
        for script in &self.content.initialization_scripts {
            wry_builder = wry_builder.with_initialization_script(script.clone());
        }

        if let Some(color) = self.viewport.background_color {
            wry_builder = wry_builder.with_background_color(color);
        }

        #[cfg(debug_assertions)]
        if self.viewport.devtools {
            wry_builder = wry_builder.with_devtools(true);
        }

        if let Some(html) = &self.content.html {
            wry_builder = wry_builder.with_html(html.clone());
        } else if let Some(url) = &self.content.url {
            wry_builder = wry_builder.with_url(url.clone());
        }

        if let Some(handler) = self.ipc_handler {
            wry_builder = wry_builder.with_ipc_handler(move |request| {
                handler(request.body().to_string());
            });
        }

        if let Some(handler) = self.page_load_handler {
            wry_builder = wry_builder.with_on_page_load_handler(move |event, _url| {
                handler(matches!(event, wry::PageLoadEvent::Finished));
            });
        }

        let webview = wry_builder
            .build(window)
            .map_err(|e| RenderError::Build(e.to_string()))?;
        Ok(WebViewHandle {
            inner: std::sync::Arc::new(PlatformWebView {
                webview,
                owner: std::thread::current().id(),
            }),
        })
    }
}

/// The platform WebView is main-thread affine (wry/WebKitGTK objects are
/// not thread-safe); Petrel only touches it from the event loop.
///
/// The `unsafe impl Send/Sync` below remains necessary to share the
/// handle through the IPC bus, but it is no longer a correctness
/// blank cheque: the creating thread is recorded and every
/// [`WebViewHandle`] method checks it, returning
/// [`RenderError::WrongThread`] instead of invoking platform code
/// off-thread.
struct PlatformWebView {
    webview: wry::WebView,
    owner: std::thread::ThreadId,
}

// SAFETY: every entry point into `webview` goes through `WebViewHandle`
// methods that verify the calling thread is `owner` (see `check_thread`).
unsafe impl Send for PlatformWebView {}
unsafe impl Sync for PlatformWebView {}

/// Whether `current` is the thread that created a platform object.
fn check_owner_thread(owner: std::thread::ThreadId, current: std::thread::ThreadId) -> Result<()> {
    if current == owner {
        Ok(())
    } else {
        Err(RenderError::WrongThread)
    }
}

/// A live WebView handle.
///
/// Cheap to clone; wraps [`wry::WebView`] behind an `Arc`.
#[derive(Clone)]
pub struct WebViewHandle {
    inner: std::sync::Arc<PlatformWebView>,
}

impl WebViewHandle {
    fn check_thread(&self) -> Result<()> {
        check_owner_thread(self.inner.owner, std::thread::current().id())
    }

    /// Execute JavaScript in the page.
    pub fn evaluate(&self, js: &str) -> Result<()> {
        self.check_thread()?;
        self.inner
            .webview
            .evaluate_script(js)
            .map_err(|e| RenderError::Evaluate(e.to_string()))
    }

    /// Navigate to a URL.
    pub fn load_url(&self, url: &str) -> Result<()> {
        self.check_thread()?;
        self.inner
            .webview
            .load_url(url)
            .map_err(|e| RenderError::Navigate(e.to_string()))
    }

    /// Reload the current page.
    pub fn reload(&self) -> Result<()> {
        self.check_thread()?;
        self.inner
            .webview
            .reload()
            .map_err(|e| RenderError::Navigate(e.to_string()))
    }

    /// Current content bounds (logical position and size).
    pub fn bounds(&self) -> Result<wry::Rect> {
        self.check_thread()?;
        self.inner
            .webview
            .bounds()
            .map_err(|e| RenderError::Build(e.to_string()))
    }

    /// Set content bounds.
    pub fn set_bounds(&self, bounds: wry::Rect) -> Result<()> {
        self.check_thread()?;
        self.inner
            .webview
            .set_bounds(bounds)
            .map_err(|e| RenderError::Build(e.to_string()))
    }

    /// Zoom factor (1.0 = 100%).
    pub fn zoom(&self, scale: f64) -> Result<()> {
        self.check_thread()?;
        self.inner
            .webview
            .zoom(scale)
            .map_err(|e| RenderError::Build(e.to_string()))
    }
}

/// Rendering diagnostics snapshot.
#[derive(Debug, Clone, Copy, Default)]
pub struct RenderDiagnostics {
    pub last_page_load_ok: bool,
    pub page_loads: u64,
    pub evaluate_errors: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_thread_check_accepts_owner_and_rejects_others() {
        let current = std::thread::current().id();
        assert!(check_owner_thread(current, current).is_ok());

        let (tx, rx) = std::sync::mpsc::channel();
        let other = std::thread::spawn(move || {
            let _ = tx.send(std::thread::current().id());
        })
        .join()
        .map(|_| rx.recv().unwrap())
        .unwrap();
        assert_ne!(other, current);
        assert!(matches!(
            check_owner_thread(other, current),
            Err(RenderError::WrongThread)
        ));
    }
}
