//! Notification plugin.
//!
//! Desktop notifications, gated by the runtime capability model like
//! every other plugin. No notification crates are bundled: the system
//! backend shells out to the platform's standard tool (`notify-send` on
//! Linux, `osascript` on macOS, a PowerShell toast on Windows) and
//! reports a clear error when none is available. App authors can inject
//! a different backend with [`NotificationPlugin::with_backend`] (used
//! by the tests).

use std::process::{Command, Stdio};
use std::sync::Arc;

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use serde_json::{json, Value};

/// Placeholder public surface (kept from the scaffold).
pub const PLUGIN_NAME: &str = "petrel-plugin-notification";

/// Permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &["notification:send"];

/// Default notification title when the payload omits one.
pub const DEFAULT_TITLE: &str = "Petrel";

/// Notification delivery, abstracted for testing.
pub trait NotificationBackend: Send + Sync {
    fn send(&self, title: &str, body: &str) -> Result<()>;
}

/// The notification plugin, backed by [`SystemNotification`] by default.
pub struct NotificationPlugin {
    backend: Arc<dyn NotificationBackend>,
}

impl Default for NotificationPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationPlugin {
    pub fn new() -> Self {
        Self {
            backend: Arc::new(SystemNotification),
        }
    }

    pub fn with_backend(backend: Arc<dyn NotificationBackend>) -> Self {
        Self { backend }
    }

    fn send(backend: &Arc<dyn NotificationBackend>, payload: &Value) -> Result<Value> {
        let body = payload
            .get("body")
            .and_then(|v| v.as_str())
            .ok_or_else(|| PluginError::Manifest("missing `body`".into()))?;
        let title = payload
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or(DEFAULT_TITLE);
        backend.send(title, body)?;
        Ok(json!({ "ok": true }))
    }
}

impl Plugin for NotificationPlugin {
    fn name(&self) -> &str {
        "notification"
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
        vec![PluginCommand::new("notification:send", {
            let backend = self.backend.clone();
            move |payload| Self::send(&backend, payload)
        })]
    }
}

/// System notifications via the platform's standard tools.
pub struct SystemNotification;

fn run_tool(program: &str, args: &[&str], envs: &[(&str, &str)]) -> Result<()> {
    let output = Command::new(program)
        .args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => PluginError::Manifest(format!(
                "notification tool `{program}` not found (install it to enable notifications)"
            )),
            _ => PluginError::Io(e),
        })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(PluginError::Manifest(format!(
            "notification tool `{program}` failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )))
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
impl NotificationBackend for SystemNotification {
    fn send(&self, title: &str, body: &str) -> Result<()> {
        run_tool("notify-send", &[title, body], &[])
    }
}

#[cfg(target_os = "macos")]
fn apple_escape(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

#[cfg(target_os = "macos")]
impl NotificationBackend for SystemNotification {
    fn send(&self, title: &str, body: &str) -> Result<()> {
        let script = format!(
            "display notification \"{}\" with title \"{}\"",
            apple_escape(body),
            apple_escape(title)
        );
        run_tool("osascript", &["-e", &script], &[])
    }
}

#[cfg(windows)]
impl NotificationBackend for SystemNotification {
    fn send(&self, title: &str, body: &str) -> Result<()> {
        // Title/body travel via the environment so payload text is never
        // interpolated into the PowerShell script.
        const SCRIPT: &str = "\
[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
$xml = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
$xml.GetElementsByTagName('text')[0].AppendChild($xml.CreateTextNode($env:PETREL_NOTIF_TITLE)) | Out-Null; \
$xml.GetElementsByTagName('text')[1].AppendChild($xml.CreateTextNode($env:PETREL_NOTIF_BODY)) | Out-Null; \
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml); \
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Petrel').Show($toast)";
        run_tool(
            "powershell",
            &["-NoProfile", "-Command", SCRIPT],
            &[("PETREL_NOTIF_TITLE", title), ("PETREL_NOTIF_BODY", body)],
        )
    }
}

#[cfg(not(any(unix, windows)))]
impl NotificationBackend for SystemNotification {
    fn send(&self, _title: &str, _body: &str) -> Result<()> {
        Err(PluginError::Manifest(
            "notifications are not supported on this platform".into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct FakeNotification(Mutex<Vec<(String, String)>>);

    impl NotificationBackend for FakeNotification {
        fn send(&self, title: &str, body: &str) -> Result<()> {
            self.0
                .lock()
                .unwrap()
                .push((title.to_string(), body.to_string()));
            Ok(())
        }
    }

    fn plugin() -> (NotificationPlugin, Arc<FakeNotification>) {
        let fake = Arc::new(FakeNotification(Mutex::new(Vec::new())));
        (NotificationPlugin::with_backend(fake.clone()), fake)
    }

    fn call(plugin: &NotificationPlugin, payload: Value) -> Result<Value> {
        let command = plugin
            .commands()
            .into_iter()
            .find(|c| c.name == "notification:send")
            .expect("command registered");
        (command.handler)(&payload)
    }

    #[test]
    fn send_delivers_title_and_body() {
        let (plugin, fake) = plugin();
        let out = call(&plugin, json!({ "title": "Hi", "body": "there" })).unwrap();
        assert_eq!(out["ok"], true);
        assert_eq!(
            *fake.0.lock().unwrap(),
            vec![("Hi".to_string(), "there".to_string())]
        );
    }

    #[test]
    fn title_defaults_to_petrel() {
        let (plugin, fake) = plugin();
        call(&plugin, json!({ "body": "hello" })).unwrap();
        assert_eq!(fake.0.lock().unwrap()[0].0, DEFAULT_TITLE);
    }

    #[test]
    fn missing_body_is_an_error() {
        let (plugin, _fake) = plugin();
        let err = call(&plugin, json!({ "title": "x" })).unwrap_err();
        assert!(err.to_string().contains("missing `body`"), "{err}");
    }

    #[test]
    fn name_and_permissions() {
        let (plugin, _fake) = plugin();
        assert_eq!(plugin.name(), "notification");
        assert_eq!(plugin.required_permissions(), &["notification:send"]);
    }
}
