//! Native window management built on [`tao`].
//!
//! Owns native windows, attaches WebViews (see [`petrel_rendering`]),
//! and persists window state (position, size, maximized) per label.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tao::dpi::{LogicalPosition, LogicalSize};
use tao::event_loop::EventLoopWindowTarget;
use tao::window::{Fullscreen, WindowBuilder};
use thiserror::Error;

use petrel_rendering::{WebViewBuilder, WebViewContent, WebViewHandle};

/// Errors reported by the window manager.
#[derive(Debug, Error)]
pub enum WindowError {
    #[error("window `{0}` does not exist")]
    NotFound(String),
    #[error("window `{0}` already exists")]
    Duplicate(String),
    #[error("failed to create window: {0}")]
    Create(String),
    #[error("failed to attach WebView: {0}")]
    WebView(#[from] petrel_rendering::RenderError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, WindowError>;

/// Options for creating a native window.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowOptions {
    pub title: String,
    #[serde(default = "default_width")]
    pub width: f64,
    #[serde(default = "default_height")]
    pub height: f64,
    #[serde(default)]
    pub min_width: Option<f64>,
    #[serde(default)]
    pub min_height: Option<f64>,
    #[serde(default = "default_true")]
    pub resizable: bool,
    #[serde(default = "default_true")]
    pub decorations: bool,
    #[serde(default)]
    pub always_on_top: bool,
    #[serde(default)]
    pub fullscreen: bool,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub transparent: bool,
    /// `true` restores the window's persisted geometry on creation.
    #[serde(default = "default_true")]
    pub restore_state: bool,
}

fn default_width() -> f64 {
    800.0
}
fn default_height() -> f64 {
    600.0
}
fn default_true() -> bool {
    true
}

impl Default for WindowOptions {
    fn default() -> Self {
        Self {
            title: "Petrel".into(),
            width: default_width(),
            height: default_height(),
            min_width: None,
            min_height: None,
            resizable: true,
            decorations: true,
            always_on_top: false,
            fullscreen: false,
            visible: true,
            transparent: false,
            restore_state: true,
        }
    }
}

/// A live native window with an attached WebView.
pub struct WindowHandle {
    pub label: String,
    pub window: tao::window::Window,
    pub webview: WebViewHandle,
}

/// Persisted window state.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct WindowState {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub maximized: bool,
}

/// Manages native windows and their state.
pub struct WindowManager {
    windows: BTreeMap<String, WindowHandle>,
    data_dir: PathBuf,
    state_file: PathBuf,
    states: BTreeMap<String, WindowState>,
}

impl WindowManager {
    pub fn new(data_dir: PathBuf) -> Self {
        let state_file = data_dir.join("window-state.json");
        let states = std::fs::read_to_string(&state_file)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        Self {
            windows: BTreeMap::new(),
            data_dir,
            state_file,
            states,
        }
    }

    /// Create a window and attach a WebView with the given content.
    ///
    /// Returns the attached WebView handle.
    pub fn create_window(
        &mut self,
        event_loop: &EventLoopWindowTarget<()>,
        label: impl Into<String>,
        options: WindowOptions,
        content: WebViewContent,
        viewport: petrel_rendering::ViewportConfig,
    ) -> Result<WebViewHandle> {
        self.create_window_with_builder(event_loop, label, options, content, viewport, |b| b)
    }

    /// Like [`Self::create_window`], but lets the caller customize the
    /// [`WebViewBuilder`] before it is built (for example to attach an
    /// IPC handler for frontend commands).
    pub fn create_window_with_builder<F>(
        &mut self,
        event_loop: &EventLoopWindowTarget<()>,
        label: impl Into<String>,
        options: WindowOptions,
        content: WebViewContent,
        viewport: petrel_rendering::ViewportConfig,
        configure: F,
    ) -> Result<WebViewHandle>
    where
        F: FnOnce(WebViewBuilder) -> WebViewBuilder,
    {
        let label = label.into();
        if self.windows.contains_key(&label) {
            return Err(WindowError::Duplicate(label));
        }

        let restore = if options.restore_state {
            self.states.get(&label).cloned()
        } else {
            None
        };

        let mut builder = WindowBuilder::new()
            .with_title(&options.title)
            .with_inner_size(LogicalSize::new(options.width, options.height))
            .with_resizable(options.resizable)
            .with_decorations(options.decorations)
            .with_always_on_top(options.always_on_top)
            .with_visible(options.visible)
            .with_transparent(options.transparent);

        if let Some(state) = &restore {
            if let (Some(x), Some(y)) = (state.x, state.y) {
                builder = builder.with_position(LogicalPosition::new(x, y));
            }
            if let (Some(w), Some(h)) = (state.width, state.height) {
                builder = builder.with_inner_size(LogicalSize::new(w as f64, h as f64));
            }
        }
        // Apply whichever minimum dimension is configured; an unset
        // dimension stays unconstrained.
        match (options.min_width, options.min_height) {
            (Some(min_w), Some(min_h)) => {
                builder = builder.with_min_inner_size(LogicalSize::new(min_w, min_h));
            }
            (Some(min_w), None) => {
                builder = builder.with_min_inner_size(LogicalSize::new(min_w, 0.0));
            }
            (None, Some(min_h)) => {
                builder = builder.with_min_inner_size(LogicalSize::new(0.0, min_h));
            }
            (None, None) => {}
        }
        if options.fullscreen {
            builder = builder.with_fullscreen(Some(Fullscreen::Borderless(None)));
        }

        let window = builder
            .build(event_loop)
            .map_err(|e| WindowError::Create(e.to_string()))?;

        let builder = WebViewBuilder::new(content, viewport);
        let builder = configure(builder);
        let webview = builder.build(&window)?;

        if restore.as_ref().is_some_and(|s| s.maximized) {
            window.set_maximized(true);
        }

        let handle = WindowHandle {
            label: label.clone(),
            window,
            webview: webview.clone(),
        };
        self.windows.insert(label.clone(), handle);
        Ok(webview)
    }

    /// Look up a window handle.
    pub fn get(&self, label: &str) -> Option<&WindowHandle> {
        self.windows.get(label)
    }

    /// Remove a window, persisting its final state first.
    pub fn close(&mut self, label: &str) -> Result<()> {
        self.capture_state(label);
        self.windows
            .remove(label)
            .ok_or_else(|| WindowError::NotFound(label.into()))?;
        self.persist()?;
        Ok(())
    }

    /// Remove a window from management, capturing its state first.
    ///
    /// Unlike [`Self::close`], a missing window is not an error and
    /// persistence failures are swallowed. This is meant for the event
    /// loop's destroy path, where the native window may already be gone
    /// and a duplicate cleanup must not fail the close.
    pub fn remove(&mut self, label: &str) -> Option<WindowHandle> {
        self.capture_state(label);
        let handle = self.windows.remove(label);
        let _ = self.persist();
        handle
    }

    /// Record the current geometry of a window into the state map.
    pub fn capture_state(&mut self, label: &str) {
        let Some(handle) = self.windows.get(label) else {
            return;
        };
        let position = handle.window.outer_position().ok();
        let size = handle.window.outer_size();
        self.states.insert(
            label.to_string(),
            WindowState {
                x: position.map(|p| p.x),
                y: position.map(|p| p.y),
                width: Some(size.width),
                height: Some(size.height),
                maximized: handle.window.is_maximized(),
            },
        );
    }

    /// Persist all captured window states to disk.
    ///
    /// Writes go to a temporary sibling file which is then renamed over
    /// the state file, so concurrent readers (and a crash mid-write)
    /// never observe an empty or partially written state file.
    pub fn persist(&self) -> Result<()> {
        std::fs::create_dir_all(&self.data_dir)?;
        let raw = serde_json::to_string_pretty(&self.states)?;
        let tmp_file = self.data_dir.join("window-state.json.tmp");
        std::fs::write(&tmp_file, raw)?;
        std::fs::rename(&tmp_file, &self.state_file)?;
        Ok(())
    }

    /// Number of live windows.
    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }

    /// All window labels.
    pub fn labels(&self) -> Vec<String> {
        self.windows.keys().cloned().collect()
    }
}

impl WindowHandle {
    /// The attached WebView handle.
    pub fn webview(&self) -> &WebViewHandle {
        &self.webview
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each test gets its own directory: tests run in parallel threads,
    /// and `remove()` persists state, so sharing one state file races
    /// concurrent writers/readers.
    fn test_data_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "petrel-window-manager-test-{}-{tag}",
            std::process::id()
        ))
    }

    #[test]
    fn close_missing_window_reports_not_found() {
        let mut wm = WindowManager::new(test_data_dir("close-missing"));
        assert!(matches!(
            wm.close("nope"),
            Err(WindowError::NotFound(label)) if label == "nope"
        ));
    }

    #[test]
    fn remove_missing_window_returns_none() {
        let mut wm = WindowManager::new(test_data_dir("remove-missing"));
        assert!(wm.remove("nope").is_none());
    }

    #[test]
    fn persist_with_no_windows_writes_empty_state() {
        let dir = test_data_dir("persist-empty");
        let _ = std::fs::remove_dir_all(&dir);
        let wm = WindowManager::new(dir.clone());
        wm.persist().expect("persist should succeed");
        let raw = std::fs::read_to_string(dir.join("window-state.json"))
            .expect("state file should exist");
        let states: BTreeMap<String, WindowState> =
            serde_json::from_str(&raw).expect("state file should be valid JSON");
        assert!(states.is_empty());
    }
}
