//! Clipboard plugin.
//!
//! Exposes system-clipboard text read/write to the frontend, gated by the
//! runtime capability model like every other plugin. No clipboard crates
//! are bundled: the system backend shells out to the platform's standard
//! clipboard tool (`wl-copy`/`xclip`/`xsel` on Linux, `pbcopy`/`pbpaste`
//! on macOS, `clip`/`Get-Clipboard` on Windows) and reports a clear error
//! when none is installed. App authors can inject a different backend
//! with [`ClipboardPlugin::with_backend`] (used by the tests).

use std::io::Write as _;
use std::process::{Command, Stdio};
use std::sync::Arc;

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use serde_json::{json, Value};

/// Placeholder public surface (kept from the scaffold).
pub const PLUGIN_NAME: &str = "petrel-plugin-clipboard";

/// Permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &["clipboard:read_text", "clipboard:write_text"];

/// Text clipboard operations, abstracted for testing.
pub trait ClipboardBackend: Send + Sync {
    fn read_text(&self) -> Result<String>;
    fn write_text(&self, text: &str) -> Result<()>;
}

/// The clipboard plugin, backed by [`SystemClipboard`] by default.
pub struct ClipboardPlugin {
    backend: Arc<dyn ClipboardBackend>,
}

impl Default for ClipboardPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardPlugin {
    pub fn new() -> Self {
        Self {
            backend: Arc::new(SystemClipboard),
        }
    }

    pub fn with_backend(backend: Arc<dyn ClipboardBackend>) -> Self {
        Self { backend }
    }

    fn read_text(backend: &Arc<dyn ClipboardBackend>, _payload: &Value) -> Result<Value> {
        Ok(json!({ "text": backend.read_text()? }))
    }

    fn write_text(backend: &Arc<dyn ClipboardBackend>, payload: &Value) -> Result<Value> {
        let text = payload
            .get("text")
            .and_then(|v| v.as_str())
            .ok_or_else(|| PluginError::Manifest("missing `text`".into()))?;
        backend.write_text(text)?;
        Ok(json!({ "ok": true }))
    }
}

impl Plugin for ClipboardPlugin {
    fn name(&self) -> &str {
        "clipboard"
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn required_permissions(&self) -> &[&str] {
        PERMISSIONS
    }

    fn initialize(&mut self, _ctx: &PluginContext) -> Result<()> {
        // Nothing to set up: the backend is stateless and probed per call.
        Ok(())
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("clipboard:read_text", {
                let backend = self.backend.clone();
                move |payload| Self::read_text(&backend, payload)
            }),
            PluginCommand::new("clipboard:write_text", {
                let backend = self.backend.clone();
                move |payload| Self::write_text(&backend, payload)
            }),
        ]
    }
}

/// System clipboard via the platform's standard command-line tools.
pub struct SystemClipboard;

// Only the Linux backend uses the candidate-tool table; on macOS and
// Windows the direct tool calls below are used instead.
#[allow(dead_code)]
struct ToolSpec {
    program: &'static str,
    args: &'static [&'static str],
}

/// Run a tool, optionally feeding it `input` on stdin.
/// Returns stdout on success; `io::ErrorKind::NotFound` when the tool is
/// not installed (so callers can try the next candidate).
fn run_tool(program: &str, args: &[&str], input: Option<&str>) -> Result<String> {
    let mut child = match Command::new(program)
        .args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(PluginError::Io(e)),
        Err(e) => return Err(PluginError::Io(e)),
    };
    if let Some(text) = input {
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(text.as_bytes()).map_err(PluginError::Io)?;
        }
    }
    let output = child.wait_with_output().map_err(PluginError::Io)?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(PluginError::Manifest(format!(
            "clipboard tool `{program}` failed: {stderr}"
        )))
    }
}

/// Try each candidate tool in order, skipping ones that are not installed.
#[allow(dead_code)]
fn run_first(candidates: &[ToolSpec], input: Option<&str>) -> Result<String> {
    let mut last_not_found: Option<PluginError> = None;
    for tool in candidates {
        match run_tool(tool.program, tool.args, input) {
            Ok(out) => return Ok(out),
            Err(e @ PluginError::Io(_)) => last_not_found = Some(e),
            Err(e) => return Err(e),
        }
    }
    match last_not_found {
        Some(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            Err(PluginError::Manifest(
                "no clipboard tool found (install wl-clipboard, xclip or xsel)".into(),
            ))
        }
        other => Err(other.unwrap_or_else(|| {
            PluginError::Manifest("no clipboard tool configured for this platform".into())
        })),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
const READ_TOOLS: &[ToolSpec] = &[
    ToolSpec {
        program: "wl-paste",
        args: &["--no-newline"],
    },
    ToolSpec {
        program: "xclip",
        args: &["-selection", "clipboard", "-o"],
    },
    ToolSpec {
        program: "xsel",
        args: &["--clipboard", "--output"],
    },
];

#[cfg(all(unix, not(target_os = "macos")))]
const WRITE_TOOLS: &[ToolSpec] = &[
    ToolSpec {
        program: "wl-copy",
        args: &[],
    },
    ToolSpec {
        program: "xclip",
        args: &["-selection", "clipboard", "-i"],
    },
    ToolSpec {
        program: "xsel",
        args: &["--clipboard", "--input"],
    },
];

impl ClipboardBackend for SystemClipboard {
    fn read_text(&self) -> Result<String> {
        #[cfg(target_os = "macos")]
        {
            run_tool("pbpaste", &[], None)
        }
        #[cfg(windows)]
        {
            let out = run_tool(
                "powershell",
                &["-NoProfile", "-Command", "Get-Clipboard"],
                None,
            )?;
            Ok(out.trim_end_matches(['\r', '\n']).to_string())
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            // Prefer the tool matching the session type: on Wayland only
            // wl-paste can read the clipboard, on X11 wl-paste would fail.
            let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
            if wayland {
                run_first(READ_TOOLS, None)
            } else {
                run_first(&READ_TOOLS[1..], None).or_else(|_| run_first(&READ_TOOLS[..1], None))
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            Err(PluginError::Manifest(
                "clipboard is not supported on this platform".into(),
            ))
        }
    }

    fn write_text(&self, text: &str) -> Result<()> {
        #[cfg(target_os = "macos")]
        {
            run_tool("pbcopy", &[], Some(text))?;
        }
        #[cfg(windows)]
        {
            run_tool("clip", &[], Some(text))?;
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
            if wayland {
                run_first(WRITE_TOOLS, Some(text))?;
            } else {
                run_first(&WRITE_TOOLS[1..], Some(text))
                    .or_else(|_| run_first(&WRITE_TOOLS[..1], Some(text)))?;
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            return Err(PluginError::Manifest(
                "clipboard is not supported on this platform".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeClipboard(Mutex<String>);

    impl ClipboardBackend for FakeClipboard {
        fn read_text(&self) -> Result<String> {
            Ok(self.0.lock().unwrap().clone())
        }

        fn write_text(&self, text: &str) -> Result<()> {
            *self.0.lock().unwrap() = text.to_string();
            Ok(())
        }
    }

    fn plugin() -> ClipboardPlugin {
        ClipboardPlugin::with_backend(Arc::new(FakeClipboard(Mutex::new(String::new()))))
    }

    fn call(plugin: &ClipboardPlugin, name: &str, payload: Value) -> Result<Value> {
        let command = plugin
            .commands()
            .into_iter()
            .find(|c| c.name == name)
            .expect("command registered");
        (command.handler)(&payload)
    }

    #[test]
    fn write_then_read_roundtrips() {
        let plugin = plugin();
        let written = call(&plugin, "clipboard:write_text", json!({ "text": "hello" })).unwrap();
        assert_eq!(written["ok"], true);
        let read = call(&plugin, "clipboard:read_text", json!({})).unwrap();
        assert_eq!(read["text"], "hello");
    }

    #[test]
    fn write_without_text_is_an_error() {
        let plugin = plugin();
        let err = call(&plugin, "clipboard:write_text", json!({})).unwrap_err();
        assert!(err.to_string().contains("missing `text`"), "{err}");
    }

    #[test]
    fn declares_name_and_permissions() {
        let plugin = plugin();
        assert_eq!(plugin.name(), "clipboard");
        assert_eq!(
            plugin.required_permissions(),
            &["clipboard:read_text", "clipboard:write_text"]
        );
        assert_eq!(plugin.commands().len(), 2);
    }
}
