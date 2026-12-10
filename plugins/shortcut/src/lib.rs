//! Shortcut plugin: application-local keyboard accelerator registry.
//!
//! Bindings are stored in an in-memory registry keyed by normalized
//! accelerator (e.g. `Ctrl+Shift+P`). The host application polls
//! [`shortcut:list`](Plugin::commands) / watches registrations and binds
//! them to its own key handling (for example in the webview).
//!
//! Honest limitation: this plugin does **not** register OS-global
//! hotkeys. Global grab APIs are platform-specific (X11 grabs, Wayland
//! portal, Win32 `RegisterHotKey`, Carbon) and are not available
//! through `std` alone; claiming otherwise would be a fake. The
//! registry, parsing, and normalization are real and testable.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use serde_json::{json, Value};

/// Placeholder public surface (kept from the scaffold).
pub const PLUGIN_NAME: &str = "petrel-plugin-shortcut";

/// Permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &["shortcut:register", "shortcut:unregister", "shortcut:list"];

/// Shortcut storage, abstracted for testing.
pub trait ShortcutBackend: Send + Sync {
    fn register(&self, accelerator: &str, action: &str) -> Result<()>;
    fn unregister(&self, accelerator: &str) -> Result<()>;
    fn list(&self) -> Vec<(String, String)>;
}

/// In-memory accelerator registry (the default backend).
#[derive(Default)]
pub struct InMemoryShortcuts {
    bindings: Mutex<BTreeMap<String, String>>,
}

impl ShortcutBackend for InMemoryShortcuts {
    fn register(&self, accelerator: &str, action: &str) -> Result<()> {
        self.bindings
            .lock()
            .map_err(|_| PluginError::Manifest("shortcut registry lock poisoned".into()))?
            .insert(accelerator.to_string(), action.to_string());
        Ok(())
    }

    fn unregister(&self, accelerator: &str) -> Result<()> {
        let removed = self
            .bindings
            .lock()
            .map_err(|_| PluginError::Manifest("shortcut registry lock poisoned".into()))?
            .remove(accelerator);
        if removed.is_some() {
            Ok(())
        } else {
            Err(PluginError::Manifest(format!(
                "shortcut `{accelerator}` is not registered"
            )))
        }
    }

    fn list(&self) -> Vec<(String, String)> {
        self.bindings
            .lock()
            .map(|bindings| {
                bindings
                    .iter()
                    .map(|(accel, action)| (accel.clone(), action.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
}

/// Normalize an accelerator string to canonical `Ctrl+Alt+Shift+Meta+Key`
/// form. Modifier synonyms (`control`, `option`, `cmd`, `super`,
/// `command`) are accepted case-insensitively; the key is a single
/// character (uppercased) or a named key (`F1`–`F12`, `Space`, `Enter`,
/// `Escape`, `Tab`, `Backspace`, `Delete`, `Home`, `End`, `PageUp`,
/// `PageDown`, arrows). Exactly one non-modifier key is required.
pub fn normalize_accelerator(input: &str) -> Result<String> {
    fn invalid(input: &str, why: &str) -> PluginError {
        PluginError::Manifest(format!("invalid accelerator `{input}`: {why}"))
    }
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    let mut meta = false;
    let mut key: Option<String> = None;

    for raw in input.split('+') {
        let token = raw.trim();
        if token.is_empty() {
            return Err(invalid(input, "empty component"));
        }
        let lower = token.to_lowercase();
        let flag = match lower.as_str() {
            "ctrl" | "control" => &mut ctrl,
            "alt" | "option" => &mut alt,
            "shift" => &mut shift,
            "meta" | "super" | "cmd" | "command" => &mut meta,
            _ => {
                if key.is_some() {
                    return Err(invalid(input, "more than one key"));
                }
                key = Some(normalize_key(token).ok_or_else(|| invalid(input, "unknown key"))?);
                continue;
            }
        };
        if *flag {
            return Err(invalid(input, "duplicate modifier"));
        }
        *flag = true;
    }

    let key = key.ok_or_else(|| invalid(input, "missing key"))?;
    let mut parts: Vec<&str> = Vec::new();
    if ctrl {
        parts.push("Ctrl");
    }
    if alt {
        parts.push("Alt");
    }
    if shift {
        parts.push("Shift");
    }
    if meta {
        parts.push("Meta");
    }
    parts.push(&key);
    Ok(parts.join("+"))
}

fn normalize_key(token: &str) -> Option<String> {
    let mut chars = token.chars();
    if token.chars().count() == 1 {
        let c = chars.next()?;
        if c.is_ascii_alphanumeric() {
            return Some(c.to_ascii_uppercase().to_string());
        }
        return None;
    }
    let lower = token.to_lowercase();
    // F1..F12
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u32>() {
            if (1..=12).contains(&n) {
                return Some(format!("F{n}"));
            }
        }
        return None;
    }
    match lower.as_str() {
        "space" => Some("Space".into()),
        "enter" | "return" => Some("Enter".into()),
        "escape" | "esc" => Some("Escape".into()),
        "tab" => Some("Tab".into()),
        "backspace" => Some("Backspace".into()),
        "delete" | "del" => Some("Delete".into()),
        "home" => Some("Home".into()),
        "end" => Some("End".into()),
        "pageup" => Some("PageUp".into()),
        "pagedown" => Some("PageDown".into()),
        "up" | "arrowup" => Some("ArrowUp".into()),
        "down" | "arrowdown" => Some("ArrowDown".into()),
        "left" | "arrowleft" => Some("ArrowLeft".into()),
        "right" | "arrowright" => Some("ArrowRight".into()),
        _ => None,
    }
}

/// The shortcut plugin, backed by [`InMemoryShortcuts`] by default.
pub struct ShortcutPlugin {
    backend: Arc<dyn ShortcutBackend>,
}

impl Default for ShortcutPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ShortcutPlugin {
    pub fn new() -> Self {
        Self {
            backend: Arc::new(InMemoryShortcuts::default()),
        }
    }

    pub fn with_backend(backend: Arc<dyn ShortcutBackend>) -> Self {
        Self { backend }
    }

    fn required<'a>(payload: &'a Value, field: &str) -> Result<&'a str> {
        payload
            .get(field)
            .and_then(|v| v.as_str())
            .ok_or_else(|| PluginError::Manifest(format!("missing `{field}`")))
    }

    fn register(backend: &Arc<dyn ShortcutBackend>, payload: &Value) -> Result<Value> {
        let accelerator = normalize_accelerator(Self::required(payload, "accelerator")?)?;
        let action = Self::required(payload, "action")?;
        backend.register(&accelerator, action)?;
        Ok(json!({ "ok": true, "accelerator": accelerator }))
    }

    fn unregister(backend: &Arc<dyn ShortcutBackend>, payload: &Value) -> Result<Value> {
        let accelerator = normalize_accelerator(Self::required(payload, "accelerator")?)?;
        backend.unregister(&accelerator)?;
        Ok(json!({ "ok": true, "accelerator": accelerator }))
    }

    fn list(backend: &Arc<dyn ShortcutBackend>, _payload: &Value) -> Result<Value> {
        let shortcuts: Vec<Value> = backend
            .list()
            .into_iter()
            .map(|(accelerator, action)| json!({ "accelerator": accelerator, "action": action }))
            .collect();
        Ok(json!({ "shortcuts": shortcuts }))
    }
}

impl Plugin for ShortcutPlugin {
    fn name(&self) -> &str {
        "shortcut"
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn required_permissions(&self) -> &[&str] {
        PERMISSIONS
    }

    fn initialize(&mut self, _ctx: &PluginContext) -> Result<()> {
        Ok(())
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("shortcut:register", {
                let backend = self.backend.clone();
                move |payload| Self::register(&backend, payload)
            }),
            PluginCommand::new("shortcut:unregister", {
                let backend = self.backend.clone();
                move |payload| Self::unregister(&backend, payload)
            }),
            PluginCommand::new("shortcut:list", {
                let backend = self.backend.clone();
                move |payload| Self::list(&backend, payload)
            }),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(plugin: &ShortcutPlugin, name: &str, payload: Value) -> Result<Value> {
        let command = plugin
            .commands()
            .into_iter()
            .find(|c| c.name == name)
            .expect("command registered");
        (command.handler)(&payload)
    }

    #[test]
    fn normalize_orders_modifiers_and_uppercases_key() {
        assert_eq!(
            normalize_accelerator("shift+ctrl+p").unwrap(),
            "Ctrl+Shift+P"
        );
        assert_eq!(
            normalize_accelerator("cmd+alt+Enter").unwrap(),
            "Alt+Meta+Enter"
        );
        assert_eq!(normalize_accelerator("f5").unwrap(), "F5");
        assert_eq!(normalize_accelerator("escape").unwrap(), "Escape");
        assert_eq!(normalize_accelerator("a").unwrap(), "A");
    }

    #[test]
    fn normalize_rejects_garbage() {
        for bad in [
            "",
            "ctrl+",
            "ctrl+ctrl+a",
            "ctrl",
            "a+b",
            "ctrl+banana",
            "f13",
            "+",
        ] {
            assert!(
                normalize_accelerator(bad).is_err(),
                "{bad:?} should be rejected"
            );
        }
    }

    #[test]
    fn register_list_unregister_roundtrip() {
        let plugin = ShortcutPlugin::new();
        let out = call(
            &plugin,
            "shortcut:register",
            json!({ "accelerator": "ctrl+shift+p", "action": "palette" }),
        )
        .unwrap();
        assert_eq!(out["accelerator"], "Ctrl+Shift+P");

        // Re-registering under different casing replaces the same binding.
        call(
            &plugin,
            "shortcut:register",
            json!({ "accelerator": "Ctrl+Shift+P", "action": "command-palette" }),
        )
        .unwrap();
        let list = call(&plugin, "shortcut:list", json!({})).unwrap();
        assert_eq!(list["shortcuts"].as_array().unwrap().len(), 1);
        assert_eq!(list["shortcuts"][0]["action"], "command-palette");

        let out = call(
            &plugin,
            "shortcut:unregister",
            json!({ "accelerator": "CTRL+SHIFT+P" }),
        )
        .unwrap();
        assert_eq!(out["ok"], true);
        let list = call(&plugin, "shortcut:list", json!({})).unwrap();
        assert_eq!(list["shortcuts"].as_array().unwrap().len(), 0);

        // Unregistering again is an error, not a silent no-op.
        assert!(call(
            &plugin,
            "shortcut:unregister",
            json!({ "accelerator": "Ctrl+Shift+P" })
        )
        .is_err());
    }

    #[test]
    fn payload_validation_and_permissions() {
        let plugin = ShortcutPlugin::new();
        assert!(call(
            &plugin,
            "shortcut:register",
            json!({ "accelerator": "Ctrl+A" })
        )
        .is_err());
        assert!(call(&plugin, "shortcut:register", json!({ "action": "x" })).is_err());
        assert_eq!(plugin.name(), "shortcut");
        assert_eq!(
            plugin.required_permissions(),
            &["shortcut:register", "shortcut:unregister", "shortcut:list"]
        );
    }
}
