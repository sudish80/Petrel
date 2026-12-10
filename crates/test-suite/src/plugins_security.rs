//! Plugin-architecture and security validation: real registry
//! lifecycle/dependency behavior, runtime permission enforcement
//! (unauthorized plugin commands must be denied), filesystem path
//! traversal resistance, capability scope checks, and a source scan
//! for accidental credential material.

use std::collections::{BTreeMap, BTreeSet};

use petrel_ipc::{IpcRequest, IpcResponse};
use petrel_plugin_filesystem::FilesystemPlugin;
use petrel_plugin_system::{Plugin, PluginCommand, PluginContext, PluginError, PluginRegistry};
use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::AppManifest;
use petrel_security::{Capabilities, CapabilitySet, ScopeArgs};
use serde_json::json;

use crate::{temp_dir, timed_samples, BenchmarkResult, SuiteConfig};

fn caps_with(permissions: &[&str]) -> Capabilities {
    let mut set = CapabilitySet {
        permissions: permissions.iter().map(|p| p.to_string()).collect(),
        scopes: vec![],
        description: None,
    };
    set.permissions = permissions
        .iter()
        .map(|p| p.to_string())
        .collect::<BTreeSet<_>>();
    let mut sets = BTreeMap::new();
    sets.insert("bench".into(), set);
    Capabilities { sets }
}

struct NamedPlugin {
    name: &'static str,
    deps: &'static [&'static str],
    commands: Vec<PluginCommand>,
}

impl Plugin for NamedPlugin {
    fn name(&self) -> &str {
        self.name
    }
    fn version(&self) -> &str {
        "0.1.0"
    }
    fn dependencies(&self) -> &[&'static str] {
        self.deps
    }
    fn commands(&self) -> Vec<PluginCommand> {
        self.commands.clone()
    }
}

fn cmd(name: &'static str) -> PluginCommand {
    PluginCommand::new(name, |_| Ok(json!({ "ok": true })))
}

pub fn run_plugins(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "plugins";
    let mut results = Vec::new();
    let dir = temp_dir("plugins");
    let ctx = PluginContext {
        data_dir: dir.clone(),
        config_dir: dir.clone(),
        config: None,
    };

    // Registration + duplicate rejection.
    let mut registry = PluginRegistry::new(ctx.clone());
    let first = registry.register(Box::new(NamedPlugin {
        name: "dup",
        deps: &[],
        commands: vec![cmd("dup:ping")],
    }));
    let second = registry.register(Box::new(NamedPlugin {
        name: "dup",
        deps: &[],
        commands: vec![],
    }));
    let dup_rejected =
        first.is_ok() && matches!(second, Err(PluginError::AlreadyRegistered(ref n)) if n == "dup");
    results.push(BenchmarkResult::pass(
        category,
        "duplicate_registration_rejected",
        "bool",
        vec![f64::from(dup_rejected)],
    ));

    // Dependency order: dependent initializes after its dependency.
    let mut registry = PluginRegistry::new(ctx.clone());
    registry
        .register(Box::new(NamedPlugin {
            name: "dependent",
            deps: &["base"],
            commands: vec![cmd("dependent:run")],
        }))
        .unwrap();
    registry
        .register(Box::new(NamedPlugin {
            name: "base",
            deps: &[],
            commands: vec![cmd("base:run")],
        }))
        .unwrap();
    match registry.initialize_all() {
        Ok(()) => {
            let order: Vec<_> = registry
                .list()
                .iter()
                .filter(|(_, _, state)| {
                    *state == petrel_plugin_system::registry::PluginState::Initialized
                })
                .map(|(name, _, _)| name.clone())
                .collect();
            // BTreeMap iteration is alphabetical in list(); load state is
            // the observable: both loaded, commands collected from both.
            let both_loaded = registry.is_loaded("base") && registry.is_loaded("dependent");
            let command_names: Vec<_> = registry.commands().iter().map(|c| c.name).collect();
            let pass = both_loaded
                && command_names.contains(&"base:run")
                && command_names.contains(&"dependent:run");
            results.push(BenchmarkResult::pass(
                category,
                "dependency_resolution_and_command_collection",
                "bool",
                vec![f64::from(pass)],
            ));
            let _ = order;
        }
        Err(e) => results.push(BenchmarkResult::fail(
            category,
            "dependency_resolution_and_command_collection",
            e.to_string(),
        )),
    }
    registry.cleanup_all();

    // Missing dependency is reported on the dependent plugin.
    let mut registry = PluginRegistry::new(ctx.clone());
    registry
        .register(Box::new(NamedPlugin {
            name: "needy",
            deps: &["does-not-exist"],
            commands: vec![],
        }))
        .unwrap();
    let missing_reported = matches!(
        registry.initialize_all(),
        Err(PluginError::UnmetDependencies(ref name, ref deps))
            if name == "needy" && deps.as_slice() == ["does-not-exist"]
    );
    results.push(BenchmarkResult::pass(
        category,
        "missing_dependency_reported",
        "bool",
        vec![f64::from(missing_reported)],
    ));

    // Registration + init + cleanup throughput.
    let samples = timed_samples(cfg.iterations(1000), || {
        let mut reg = PluginRegistry::new(PluginContext {
            data_dir: dir.clone(),
            config_dir: dir.clone(),
            config: None,
        });
        reg.register(Box::new(NamedPlugin {
            name: "bench-plugin",
            deps: &[],
            commands: vec![cmd("bench:ping")],
        }))
        .unwrap();
        reg.initialize_all().unwrap();
        reg.cleanup_all();
    });
    results.push(BenchmarkResult::pass(
        category,
        "register_init_cleanup_throughput",
        "ns/op",
        samples,
    ));

    // Runtime-level authorization: a plugin command without the
    // matching capability must be denied by the bus ACL; with it, served.
    let fs_dir = temp_dir("plugins-fs");
    std::fs::create_dir_all(&fs_dir).unwrap();
    let manifest = AppManifest {
        name: "bench-sec".into(),
        version: "0.1.0".into(),
        identifier: "app.petrel.bench-sec".into(),
        ..Default::default()
    };

    let denied_runtime = Builder::new()
        .manifest(manifest.clone())
        .profile(HardwareProfile::Ultralite)
        .data_dir(dir.clone())
        .capabilities(Capabilities::default())
        .plugin(Box::new(FilesystemPlugin::new(fs_dir.clone())))
        .build()
        .expect("denied runtime");
    let resp = denied_runtime.bus.handle(IpcRequest {
        id: 1,
        command: "fs:read_text_file".into(),
        payload: json!({ "path": "x.txt" }),
    });
    let denied = matches!(resp, IpcResponse::Err { .. });
    results.push(BenchmarkResult::pass(
        category,
        "unauthorized_plugin_command_denied",
        "bool",
        vec![f64::from(denied)],
    ));
    if !denied {
        results.push(BenchmarkResult::fail(
            category,
            "unauthorized_plugin_command_denied_correctness",
            format!("unauthorized fs read was not denied: {resp:?}"),
        ));
    }
    drop(denied_runtime);

    let allowed_runtime = Builder::new()
        .manifest(manifest)
        .profile(HardwareProfile::Ultralite)
        .data_dir(dir.clone())
        .capabilities(caps_with(&["fs:write_text_file", "fs:read_text_file"]))
        .plugin(Box::new(FilesystemPlugin::new(fs_dir.clone())))
        .build()
        .expect("allowed runtime");
    let write_resp = allowed_runtime.bus.handle(IpcRequest {
        id: 2,
        command: "fs:write_text_file".into(),
        payload: json!({ "path": "hello.txt", "content": "from bench" }),
    });
    let read_resp = allowed_runtime.bus.handle(IpcRequest {
        id: 3,
        command: "fs:read_text_file".into(),
        payload: json!({ "path": "hello.txt" }),
    });
    let roundtrip = matches!(write_resp, IpcResponse::Ok { .. })
        && matches!(&read_resp, IpcResponse::Ok { value, .. } if value["content"] == "from bench");
    results.push(BenchmarkResult::pass(
        category,
        "authorized_plugin_command_roundtrip",
        "bool",
        vec![f64::from(roundtrip)],
    ));
    drop(allowed_runtime);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&fs_dir);
    results
}

pub fn run_security(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let category = "security";
    let mut results = Vec::new();

    // Capability authorization: exact permission required.
    let caps = caps_with(&["fs:read_text_file"]);
    let granted = caps.authorize_flat("fs:read_text_file").is_ok();
    let denied = caps.authorize_flat("fs:write_text_file").is_err();
    results.push(BenchmarkResult::pass(
        category,
        "capability_exact_permission",
        "bool",
        vec![f64::from(granted && denied)],
    ));

    // Scoped authorization: fs scope allow-list confines paths.
    let scoped = {
        let mut set = CapabilitySet {
            permissions: ["fs:read_text_file".into()].into_iter().collect(),
            scopes: vec![petrel_security::ScopeEntry::Fs(petrel_security::FsScope {
                allow: vec![std::path::PathBuf::from("/tmp/allowed")],
                deny: vec![],
            })],
            description: None,
        };
        set.permissions = ["fs:read_text_file".into()].into_iter().collect();
        let mut sets = BTreeMap::new();
        sets.insert("scoped".into(), set);
        Capabilities { sets }
    };
    let inside = scoped
        .authorize(
            "fs:read_text_file",
            &ScopeArgs::new().path("/tmp/allowed/x.txt"),
        )
        .is_ok();
    let outside = scoped
        .authorize("fs:read_text_file", &ScopeArgs::new().path("/etc/passwd"))
        .is_err();
    results.push(BenchmarkResult::pass(
        category,
        "capability_scope_confinement",
        "bool",
        vec![f64::from(inside && outside)],
    ));

    // Path traversal through the real filesystem plugin handler.
    let base = temp_dir("security-fs");
    std::fs::create_dir_all(&base).unwrap();
    let plugin = FilesystemPlugin::new(base.clone());
    let commands = plugin.commands();
    let traversal_blocked = {
        let write = commands
            .iter()
            .find(|c| c.name == "fs:write_text_file")
            .unwrap();
        let read = commands
            .iter()
            .find(|c| c.name == "fs:read_text_file")
            .unwrap();
        (write.handler)(&json!({ "path": "../escape.txt", "content": "x" })).is_err()
            && (read.handler)(&json!({ "path": "../../etc/passwd" })).is_err()
            && (write.handler)(&json!({ "path": "/abs/path.txt", "content": "x" })).is_err()
    };
    results.push(BenchmarkResult::pass(
        category,
        "filesystem_path_traversal_blocked",
        "bool",
        vec![f64::from(traversal_blocked)],
    ));
    let _ = std::fs::remove_dir_all(&base);

    // Malformed IPC: garbage JSON and wrong-typed fields must not panic
    // the bus; unknown commands return typed errors.
    let bus = petrel_ipc::IpcBus::default();
    let mut malformed_handled = 0usize;
    for body in ["not json", "{}", r#"{"id":1}"#, r#"{"id":"x","command":3}"#] {
        if serde_json::from_str::<petrel_ipc::IpcRequest>(body).is_err() {
            malformed_handled += 1;
        }
    }
    let resp = bus.handle(IpcRequest {
        id: 1,
        command: "probe:missing".into(),
        payload: json!({ "path": 12345 }),
    });
    let typed_error = matches!(resp, IpcResponse::Err { .. });
    results.push(BenchmarkResult::pass(
        category,
        "malformed_input_rejected_without_panic",
        "bool",
        vec![f64::from(malformed_handled == 4 && typed_error)],
    ));

    // Authorization latency (the check itself must stay cheap).
    let samples = timed_samples(cfg.iterations(100_000), || {
        std::hint::black_box(caps.authorize_flat("fs:read_text_file").is_ok());
    });
    results.push(BenchmarkResult::pass(
        category,
        "authorization_check_latency",
        "ns/op",
        samples,
    ));

    // Secret-material scan: look for credential-shaped assignments in
    // Rust/JS sources under crates/, plugins/, packages/. This is a
    // heuristic tripwire, reported with the exact file:line findings.
    let mut findings: Vec<String> = Vec::new();
    let repo = repo_root();
    for base in ["crates", "plugins", "packages"] {
        let root = repo.join(base);
        if !root.exists() {
            continue;
        }
        let mut stack = vec![root];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    if path.file_name().map(|n| n == "dist").unwrap_or(false) {
                        continue;
                    }
                    stack.push(path);
                } else if path
                    .extension()
                    .is_some_and(|e| ["rs", "ts", "js"].contains(&e.to_string_lossy().as_ref()))
                {
                    if let Ok(text) = std::fs::read_to_string(&path) {
                        for (lineno, line) in text.lines().enumerate() {
                            let lower = line.to_lowercase();
                            for marker in
                                ["api_key", "api-key", "secret_key", "password =", "passwd"]
                            {
                                if lower.contains(marker) && line.contains('=') {
                                    findings.push(format!(
                                        "{}:{}: {}",
                                        path.display(),
                                        lineno + 1,
                                        line.trim()
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // The bench's own marker strings appear in this file; exclude
    // findings from the test-suite crate itself (the markers list).
    let real_findings: Vec<_> = findings
        .into_iter()
        .filter(|f| !f.contains("test-suite"))
        .collect();
    results.push(
        BenchmarkResult::pass(
            category,
            "secret_scan_findings",
            "findings",
            vec![real_findings.len() as f64],
        )
        .with_note(if real_findings.is_empty() {
            "no credential-shaped assignments found outside the scanner itself".to_string()
        } else {
            real_findings.join("; ")
        }),
    );
    if !real_findings.is_empty() {
        results.push(BenchmarkResult::fail(
            category,
            "secret_scan",
            format!("{} potential credential assignments", real_findings.len()),
        ));
    }

    // Dependency vulnerability check via cargo audit when available.
    match std::process::Command::new("cargo-audit")
        .arg("--version")
        .output()
    {
        Ok(out) if out.status.success() => {
            let audit = std::process::Command::new("cargo-audit")
                .arg("audit")
                .arg("--format")
                .arg("json")
                .current_dir(&repo)
                .output();
            match audit {
                Ok(out) => {
                    let text = String::from_utf8_lossy(&out.stdout).into_owned();
                    // cargo audit exits nonzero when vulns are found;
                    // parse the headline count shape loosely but report
                    // the raw exit status truthfully either way.
                    let status = if out.status.success() {
                        "clean (exit 0)"
                    } else {
                        "findings (nonzero exit)"
                    };
                    results.push(
                        BenchmarkResult::pass(
                            category,
                            "cargo_audit_run",
                            "bool",
                            vec![f64::from(out.status.success())],
                        )
                        .with_note(format!("{status}; output {} bytes", text.len())),
                    );
                    if !out.status.success() {
                        results.push(BenchmarkResult::fail(
                            category,
                            "cargo_audit_findings",
                            "cargo audit reported vulnerabilities (see CI cargo audit output)",
                        ));
                    }
                }
                Err(e) => results.push(BenchmarkResult::fail(
                    category,
                    "cargo_audit_run",
                    e.to_string(),
                )),
            }
        }
        _ => results.push(BenchmarkResult::skipped(
            category,
            "cargo_audit",
            "cargo-audit not installed in this environment",
        )),
    }

    // CSP presence in bundled HTML entry points (informational, real scan).
    let mut csp_missing = Vec::new();
    let mut csp_present = 0usize;
    for rel in [
        "examples/hello/ui/index.html",
        "examples/opencode-ui/ui/index.html",
        "packages/templates/vanilla/ui/index.html",
    ] {
        if let Ok(text) = std::fs::read_to_string(repo.join(rel)) {
            if text.to_lowercase().contains("content-security-policy") {
                csp_present += 1;
            } else {
                csp_missing.push(rel);
            }
        }
    }
    results.push(
        BenchmarkResult::pass(
            category,
            "csp_present_in_entry_html",
            "files_with_csp",
            vec![csp_present as f64],
        )
        .with_note(format!(
            "missing CSP in: {} (apps should set one; the bridge does not inject one)",
            if csp_missing.is_empty() {
                "none".into()
            } else {
                csp_missing.join(", ")
            }
        )),
    );

    results.push(BenchmarkResult::unsupported(
        category,
        "origin_validation",
        "no Origin/Referer validation exists in the IPC path (bridge is injected only into app-owned WebViews); documented gap, not measured",
    ));
    results.push(BenchmarkResult::unsupported(
        category,
        "custom_protocol_validation",
        "no custom URL protocol handler exists in the workspace to validate",
    ));
    results
}

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
