//! Process plugin.
//!
//! Permission-gated subprocess execution on top of
//! [`petrel_process_manager::ProcessManager`]. The runtime capability
//! model decides whether the payloads may call these commands at all;
//! on top of that the plugin enforces its own program allowlist. The
//! allowlist comes from plugin config:
//!
//! ```json
//! { "allowed_programs": ["git", "echo"] }
//! ```
//!
//! With no allowlist configured, every execution is denied — the plugin
//! never reaches the OS by default. Programs are resolved via `PATH`
//! by the OS; keep allowlist entries to program names.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, Result};
use petrel_process_manager::{ExecutionPolicy, ProcessError, ProcessManager};
use serde_json::{json, Value};

/// Placeholder public surface (kept from the scaffold).
pub const PLUGIN_NAME: &str = "petrel-plugin-process";

/// Permissions this plugin asks for.
pub const PERMISSIONS: &[&str] = &["process:run", "process:spawn", "process:kill"];

/// Captured result of a finished process.
#[derive(Debug, Clone)]
pub struct ProcessOutput {
    /// `None` when the process was terminated by a signal.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

/// Subprocess operations, abstracted for testing.
pub trait ProcessBackend: Send + Sync {
    fn run(&self, program: &str, args: &[String]) -> Result<ProcessOutput>;
    fn spawn(&self, program: &str, args: &[String]) -> Result<u64>;
    fn kill(&self, id: u64) -> Result<()>;
}

/// Process plugin backed by a [`SystemProcess`] by default.
pub struct ProcessPlugin {
    backend: Arc<dyn ProcessBackend>,
}

impl Default for ProcessPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessPlugin {
    /// A plugin that denies every program until configured with an
    /// allowlist (via [`Self::with_allowed_programs`] or plugin config).
    pub fn new() -> Self {
        Self::with_allowed_programs(Vec::<String>::new())
    }

    pub fn with_allowed_programs(allowed: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            backend: Arc::new(SystemProcess::new(allowed)),
        }
    }

    pub fn with_backend(backend: Arc<dyn ProcessBackend>) -> Self {
        Self { backend }
    }

    fn program_and_args(payload: &Value) -> Result<(String, Vec<String>)> {
        let program = payload
            .get("program")
            .and_then(|v| v.as_str())
            .map(str::to_string)
            .ok_or_else(|| PluginError::Manifest("missing `program`".into()))?;
        let args =
            match payload.get("args") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(items)) => {
                    let mut out = Vec::with_capacity(items.len());
                    for item in items {
                        out.push(item.as_str().map(str::to_string).ok_or_else(|| {
                            PluginError::Manifest("`args` must be strings".into())
                        })?);
                    }
                    out
                }
                Some(_) => {
                    return Err(PluginError::Manifest("`args` must be an array".into()));
                }
            };
        Ok((program, args))
    }

    fn run(backend: &Arc<dyn ProcessBackend>, payload: &Value) -> Result<Value> {
        let (program, args) = Self::program_and_args(payload)?;
        let output = backend.run(&program, &args)?;
        Ok(json!({
            "exitCode": output.exit_code,
            "stdout": output.stdout,
            "stderr": output.stderr,
        }))
    }

    fn spawn(backend: &Arc<dyn ProcessBackend>, payload: &Value) -> Result<Value> {
        let (program, args) = Self::program_and_args(payload)?;
        let id = backend.spawn(&program, &args)?;
        Ok(json!({ "id": id }))
    }

    fn kill(backend: &Arc<dyn ProcessBackend>, payload: &Value) -> Result<Value> {
        let id = payload
            .get("id")
            .and_then(|v| v.as_u64())
            .ok_or_else(|| PluginError::Manifest("missing `id`".into()))?;
        backend.kill(id)?;
        Ok(json!({ "ok": true }))
    }
}

impl Plugin for ProcessPlugin {
    fn name(&self) -> &str {
        "process"
    }

    fn version(&self) -> &str {
        env!("CARGO_PKG_VERSION")
    }

    fn required_permissions(&self) -> &[&str] {
        PERMISSIONS
    }

    fn initialize(&mut self, ctx: &PluginContext) -> Result<()> {
        if let Some(allowed) = ctx
            .config
            .as_ref()
            .and_then(|c| c.get("allowed_programs"))
            .and_then(|v| v.as_array())
        {
            let programs: Vec<String> = allowed
                .iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect();
            self.backend = Arc::new(SystemProcess::new(programs));
        }
        Ok(())
    }

    fn commands(&self) -> Vec<PluginCommand> {
        vec![
            PluginCommand::new("process:run", {
                let backend = self.backend.clone();
                move |payload| Self::run(&backend, payload)
            }),
            PluginCommand::new("process:spawn", {
                let backend = self.backend.clone();
                move |payload| Self::spawn(&backend, payload)
            }),
            PluginCommand::new("process:kill", {
                let backend = self.backend.clone();
                move |payload| Self::kill(&backend, payload)
            }),
        ]
    }
}

/// [`ProcessManager`] with an allowlist policy.
pub struct SystemProcess {
    manager: Arc<Mutex<ProcessManager>>,
}

impl SystemProcess {
    pub fn new(allowed: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let allowed: HashSet<String> = allowed.into_iter().map(Into::into).collect();
        let policy: ExecutionPolicy = Box::new(move |program: &str| allowed.contains(program));
        Self {
            manager: Arc::new(Mutex::new(ProcessManager::new(policy))),
        }
    }
}

fn map_process_error(error: ProcessError) -> PluginError {
    match error {
        ProcessError::Denied(program) => {
            PluginError::Manifest(format!("execution of `{program}` is not permitted"))
        }
        ProcessError::NotFound(id) => PluginError::Manifest(format!("process {id} not found")),
        ProcessError::Io(e) => PluginError::Io(e),
    }
}

impl ProcessBackend for SystemProcess {
    fn run(&self, program: &str, args: &[String]) -> Result<ProcessOutput> {
        let manager = self
            .manager
            .lock()
            .map_err(|_| PluginError::Manifest("process manager lock poisoned".into()))?;
        let output = manager.output(program, args).map_err(map_process_error)?;
        Ok(ProcessOutput {
            exit_code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn spawn(&self, program: &str, args: &[String]) -> Result<u64> {
        let mut manager = self
            .manager
            .lock()
            .map_err(|_| PluginError::Manifest("process manager lock poisoned".into()))?;
        manager.spawn(program, args).map_err(map_process_error)
    }

    fn kill(&self, id: u64) -> Result<()> {
        let mut manager = self
            .manager
            .lock()
            .map_err(|_| PluginError::Manifest("process manager lock poisoned".into()))?;
        manager.kill(id).map_err(map_process_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FakeProcess;

    impl ProcessBackend for FakeProcess {
        fn run(&self, program: &str, args: &[String]) -> Result<ProcessOutput> {
            Ok(ProcessOutput {
                exit_code: Some(0),
                stdout: format!("ran {program} {}", args.join(" ")),
                stderr: String::new(),
            })
        }

        fn spawn(&self, _program: &str, _args: &[String]) -> Result<u64> {
            Ok(7)
        }

        fn kill(&self, id: u64) -> Result<()> {
            if id == 7 {
                Ok(())
            } else {
                Err(PluginError::Manifest(format!("process {id} not found")))
            }
        }
    }

    fn plugin() -> ProcessPlugin {
        ProcessPlugin::with_backend(Arc::new(FakeProcess))
    }

    fn call(plugin: &ProcessPlugin, name: &str, payload: Value) -> Result<Value> {
        let command = plugin
            .commands()
            .into_iter()
            .find(|c| c.name == name)
            .expect("command registered");
        (command.handler)(&payload)
    }

    #[test]
    fn run_spawn_kill_roundtrip() {
        let plugin = plugin();
        let out = call(
            &plugin,
            "process:run",
            json!({ "program": "echo", "args": ["hi"] }),
        )
        .unwrap();
        assert_eq!(out["exitCode"], 0);
        assert_eq!(out["stdout"], "ran echo hi");

        let spawned = call(&plugin, "process:spawn", json!({ "program": "sleep" })).unwrap();
        assert_eq!(spawned["id"], 7);

        let killed = call(&plugin, "process:kill", json!({ "id": 7 })).unwrap();
        assert_eq!(killed["ok"], true);
        assert!(call(&plugin, "process:kill", json!({ "id": 99 })).is_err());
    }

    #[test]
    fn payload_validation() {
        let plugin = plugin();
        assert!(call(&plugin, "process:run", json!({})).is_err());
        assert!(call(&plugin, "process:run", json!({ "program": 3 })).is_err());
        assert!(call(
            &plugin,
            "process:run",
            json!({ "program": "echo", "args": "hi" })
        )
        .is_err());
        assert!(call(
            &plugin,
            "process:run",
            json!({ "program": "echo", "args": [1] })
        )
        .is_err());
        assert!(call(&plugin, "process:kill", json!({})).is_err());
        assert!(call(&plugin, "process:kill", json!({ "id": "x" })).is_err());
    }

    #[test]
    fn name_and_permissions() {
        let plugin = plugin();
        assert_eq!(plugin.name(), "process");
        assert_eq!(
            plugin.required_permissions(),
            &["process:run", "process:spawn", "process:kill"]
        );
    }

    /// The real system backend: allowlisted `echo` runs, anything else is
    /// denied by the plugin policy before any process is spawned.
    #[cfg(unix)]
    #[test]
    fn system_backend_enforces_allowlist() {
        let plugin = ProcessPlugin::with_allowed_programs(["echo"]);
        let out = call(
            &plugin,
            "process:run",
            json!({ "program": "echo", "args": ["hello"] }),
        )
        .unwrap();
        assert_eq!(out["exitCode"], 0);
        assert_eq!(out["stdout"].as_str().unwrap().trim(), "hello");

        let err = call(
            &plugin,
            "process:run",
            json!({ "program": "definitely-not-allowed-binary-xyz" }),
        )
        .unwrap_err();
        assert!(err.to_string().contains("is not permitted"), "{err}");
    }

    /// Default construction (no allowlist) denies everything.
    #[test]
    fn default_plugin_denies_all_programs() {
        let plugin = ProcessPlugin::new();
        let err = call(
            &plugin,
            "process:run",
            json!({ "program": "echo", "args": ["hi"] }),
        )
        .unwrap_err();
        assert!(err.to_string().contains("is not permitted"), "{err}");
    }
}
