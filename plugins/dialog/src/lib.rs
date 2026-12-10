//! Dialog plugin.
//!
//! Native message and confirmation dialogs, gated by the runtime
//! capability model like every other plugin. No GUI crates are bundled:
//! the system backend shells out to the platform's standard dialog tool
//! (`zenity`/`kdialog` on Linux, `osascript` on macOS, PowerShell
//! MessageBox on Windows) and reports a clear error when none is
//! available. App authors can inject a different backend with
//! [`DialogPlugin::with_backend`] (used by the tests).

use std::process::{Command, Stdio};
use std::sync::Arc;

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use serde_json::{json, Value};

/// Placeholder public surface (kept from the scaffold).
pub const PLUGIN_NAME: &str = "petrel-plugin-dialog";

/// Permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &["dialog:message", "dialog:confirm"];

/// Native dialog operations, abstracted for testing.
pub trait DialogBackend: Send + Sync {
    /// Show an informational dialog; returns when dismissed.
    fn message(&self, title: &str, message: &str) -> Result<()>;
    /// Show a yes/no confirmation; returns the user's choice.
    fn confirm(&self, title: &str, message: &str) -> Result<bool>;
}

/// The dialog plugin, backed by [`SystemDialog`] by default.
pub struct DialogPlugin {
    backend: Arc<dyn DialogBackend>,
}

impl Default for DialogPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl DialogPlugin {
    pub fn new() -> Self {
        Self {
            backend: Arc::new(SystemDialog),
        }
    }

    pub fn with_backend(backend: Arc<dyn DialogBackend>) -> Self {
        Self { backend }
    }

    fn required_message(payload: &Value) -> Result<String> {
        payload
            .get("message")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| PluginError::Manifest("missing `message`".into()))
    }

    fn title(payload: &Value) -> &str {
        payload.get("title").and_then(|v| v.as_str()).unwrap_or("")
    }

    fn message(backend: &Arc<dyn DialogBackend>, payload: &Value) -> Result<Value> {
        let message = Self::required_message(payload)?;
        backend.message(Self::title(payload), &message)?;
        Ok(json!({ "ok": true }))
    }

    fn confirm(backend: &Arc<dyn DialogBackend>, payload: &Value) -> Result<Value> {
        let message = Self::required_message(payload)?;
        let confirmed = backend.confirm(Self::title(payload), &message)?;
        Ok(json!({ "confirmed": confirmed }))
    }
}

impl Plugin for DialogPlugin {
    fn name(&self) -> &str {
        "dialog"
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
            PluginCommand::new("dialog:message", {
                let backend = self.backend.clone();
                move |payload| Self::message(&backend, payload)
            }),
            PluginCommand::new("dialog:confirm", {
                let backend = self.backend.clone();
                move |payload| Self::confirm(&backend, payload)
            }),
        ]
    }
}

/// System dialogs via the platform's standard tools.
pub struct SystemDialog;

struct ToolOutput {
    success: bool,
    // Read only by the Linux backend (zenity/kdialog exit codes).
    #[allow(dead_code)]
    code: Option<i32>,
    // Read only by the macOS/Windows backends (their tools report the
    // user's choice on stdout).
    #[allow(dead_code)]
    stdout: String,
    stderr: String,
}

/// Run a dialog tool and collect its result. `NotFound` io errors are
/// passed through so callers can fall back to the next tool.
fn run_tool(program: &str, args: &[&str]) -> Result<ToolOutput> {
    let output = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(PluginError::Io)?;
    Ok(ToolOutput {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
    })
}

fn tool_failed(program: &str, out: &ToolOutput) -> PluginError {
    PluginError::Manifest(format!("dialog tool `{program}` failed: {}", out.stderr))
}

#[cfg(all(unix, not(target_os = "macos")))]
impl DialogBackend for SystemDialog {
    fn message(&self, title: &str, message: &str) -> Result<()> {
        match run_tool("zenity", &["--info", "--title", title, "--text", message]) {
            Ok(out) if out.success => Ok(()),
            Ok(out) => Err(tool_failed("zenity", &out)),
            Err(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                match run_tool("kdialog", &["--title", title, "--msgbox", message]) {
                    Ok(out) if out.success => Ok(()),
                    Ok(out) => Err(tool_failed("kdialog", &out)),
                    Err(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                        Err(PluginError::Manifest(
                            "no dialog tool found (install zenity or kdialog)".into(),
                        ))
                    }
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        }
    }

    fn confirm(&self, title: &str, message: &str) -> Result<bool> {
        match run_tool(
            "zenity",
            &["--question", "--title", title, "--text", message],
        ) {
            Ok(out) if out.success => Ok(true),
            Ok(out) if out.code == Some(1) => Ok(false),
            Ok(out) => Err(tool_failed("zenity", &out)),
            Err(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                match run_tool("kdialog", &["--title", title, "--yesno", message]) {
                    Ok(out) if out.success => Ok(true),
                    Ok(out) if out.code == Some(1) => Ok(false),
                    Ok(out) => Err(tool_failed("kdialog", &out)),
                    Err(PluginError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {
                        Err(PluginError::Manifest(
                            "no dialog tool found (install zenity or kdialog)".into(),
                        ))
                    }
                    Err(e) => Err(e),
                }
            }
            Err(e) => Err(e),
        }
    }
}

#[cfg(target_os = "macos")]
fn apple_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[cfg(target_os = "macos")]
impl DialogBackend for SystemDialog {
    fn message(&self, title: &str, message: &str) -> Result<()> {
        let script = format!(
            "display dialog \"{}\" with title \"{}\" buttons {{\"OK\"}} default button \"OK\"",
            apple_escape(message),
            apple_escape(title)
        );
        let out = run_tool("osascript", &["-e", &script])?;
        if out.success {
            Ok(())
        } else {
            Err(tool_failed("osascript", &out))
        }
    }

    fn confirm(&self, title: &str, message: &str) -> Result<bool> {
        let script = format!(
            "display dialog \"{}\" with title \"{}\" buttons {{\"Cancel\", \"OK\"}} default button \"OK\"",
            apple_escape(message),
            apple_escape(title)
        );
        match run_tool("osascript", &["-e", &script]) {
            Ok(out) if out.success => Ok(out.stdout.contains("button returned:OK")),
            // Clicking Cancel makes osascript exit non-zero.
            Ok(_) => Ok(false),
            Err(e) => Err(e),
        }
    }
}

#[cfg(windows)]
fn powershell_escape(text: &str) -> String {
    text.replace('\'', "''")
}

#[cfg(windows)]
impl DialogBackend for SystemDialog {
    fn message(&self, title: &str, message: &str) -> Result<()> {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.MessageBox]::Show('{}','{}','OK') | Out-Null",
            powershell_escape(message),
            powershell_escape(title)
        );
        let out = run_tool("powershell", &["-NoProfile", "-STA", "-Command", &script])?;
        if out.success {
            Ok(())
        } else {
            Err(tool_failed("powershell", &out))
        }
    }

    fn confirm(&self, title: &str, message: &str) -> Result<bool> {
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; [System.Windows.Forms.MessageBox]::Show('{}','{}','YesNo')",
            powershell_escape(message),
            powershell_escape(title)
        );
        let out = run_tool("powershell", &["-NoProfile", "-STA", "-Command", &script])?;
        if !out.success {
            return Err(tool_failed("powershell", &out));
        }
        Ok(out.stdout.trim() == "Yes")
    }
}

#[cfg(not(any(unix, windows)))]
impl DialogBackend for SystemDialog {
    fn message(&self, _title: &str, _message: &str) -> Result<()> {
        Err(PluginError::Manifest(
            "dialogs are not supported on this platform".into(),
        ))
    }

    fn confirm(&self, _title: &str, _message: &str) -> Result<bool> {
        Err(PluginError::Manifest(
            "dialogs are not supported on this platform".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeDialog {
        confirmed: bool,
        calls: Mutex<Vec<(String, String)>>,
    }

    impl DialogBackend for FakeDialog {
        fn message(&self, title: &str, message: &str) -> Result<()> {
            self.calls
                .lock()
                .unwrap()
                .push((title.to_string(), message.to_string()));
            Ok(())
        }

        fn confirm(&self, title: &str, message: &str) -> Result<bool> {
            self.message(title, message)?;
            Ok(self.confirmed)
        }
    }

    fn plugin(confirmed: bool) -> DialogPlugin {
        DialogPlugin::with_backend(Arc::new(FakeDialog {
            confirmed,
            calls: Mutex::new(Vec::new()),
        }))
    }

    fn call(plugin: &DialogPlugin, name: &str, payload: Value) -> Result<Value> {
        let command = plugin
            .commands()
            .into_iter()
            .find(|c| c.name == name)
            .expect("command registered");
        (command.handler)(&payload)
    }

    #[test]
    fn message_returns_ok() {
        let plugin = plugin(false);
        let out = call(
            &plugin,
            "dialog:message",
            json!({ "title": "Hi", "message": "hello" }),
        )
        .unwrap();
        assert_eq!(out["ok"], true);
    }

    #[test]
    fn confirm_reports_the_users_choice() {
        let yes = call(
            &plugin(true),
            "dialog:confirm",
            json!({ "message": "Sure?" }),
        )
        .unwrap();
        assert_eq!(yes["confirmed"], true);

        let no = call(
            &plugin(false),
            "dialog:confirm",
            json!({ "message": "Sure?" }),
        )
        .unwrap();
        assert_eq!(no["confirmed"], false);
    }

    #[test]
    fn missing_message_is_an_error() {
        let plugin = plugin(true);
        let err = call(&plugin, "dialog:message", json!({})).unwrap_err();
        assert!(err.to_string().contains("missing `message`"), "{err}");
        let err = call(&plugin, "dialog:confirm", json!({ "title": "x" })).unwrap_err();
        assert!(err.to_string().contains("missing `message`"), "{err}");
    }

    #[test]
    fn declares_name_and_permissions() {
        let plugin = plugin(true);
        assert_eq!(plugin.name(), "dialog");
        assert_eq!(
            plugin.required_permissions(),
            &["dialog:message", "dialog:confirm"]
        );
        assert_eq!(plugin.commands().len(), 2);
    }
}
