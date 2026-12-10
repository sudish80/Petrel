//! Native OS integration probing + cross-platform compatibility matrix.
//!
//! Everything here is an actual probe of this machine: tool presence
//! on `PATH`, clipboard backend behavior on a round-trip, system info
//! from the runtime-core/native-integration helpers. Features with no
//! implementation in the workspace (tray, menus, deep links, …) are
//! reported as Unsupported with that exact reason — the matrix is the
//! deliverable, generated from live probes, not hardcoded claims.

use std::path::Path;
use std::sync::Arc;

use petrel_plugin_system::Plugin;
use serde_json::json;

use crate::{BenchmarkResult, SuiteConfig};

/// Is `program` resolvable on PATH (or an absolute path that exists)?
pub fn tool_available(program: &str) -> bool {
    if Path::new(program).is_absolute() {
        return Path::new(program).exists();
    }
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path_var).any(|dir| dir.join(program).exists())
}

pub fn run(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let _ = cfg;
    let category = "native";
    let mut results = Vec::new();

    // System info from petrel-native-integration helpers.
    let info = petrel_native_integration::SystemInfo::detect();
    results.push(BenchmarkResult::pass(
        category,
        "system_info_collect",
        "bool",
        vec![f64::from(!info.os.is_empty())],
    ));

    // Clipboard: full round-trip through the real plugin backend when a
    // platform tool exists; otherwise an honest Unsupported.
    let clipboard = petrel_plugin_clipboard::ClipboardPlugin::new();
    let commands = clipboard.commands();
    let write = commands
        .iter()
        .find(|c| c.name == "clipboard:write_text")
        .unwrap();
    let read = commands
        .iter()
        .find(|c| c.name == "clipboard:read_text")
        .unwrap();
    match (write.handler)(&json!({ "text": "petrel-bench-probe" })) {
        Ok(_) => match (read.handler)(&json!({})) {
            Ok(value) => {
                let roundtrip = value["text"] == "petrel-bench-probe";
                results.push(BenchmarkResult::pass(
                    category,
                    "clipboard_roundtrip",
                    "bool",
                    vec![f64::from(roundtrip)],
                ));
            }
            Err(e) => results.push(BenchmarkResult::fail(
                category,
                "clipboard_roundtrip",
                format!("read failed after successful write: {e}"),
            )),
        },
        Err(e) => results.push(BenchmarkResult::unsupported(
            category,
            "clipboard_roundtrip",
            format!("no working clipboard tool in this environment: {e}"),
        )),
    }

    // Dialog/notification tool probes (presence is the measurement;
    // actually popping dialogs would block a headless suite).
    for (name, tools) in [
        (
            "native_dialog_tools",
            &["zenity", "kdialog", "osascript"][..],
        ),
        ("notification_tools", &["notify-send", "osascript"][..]),
    ] {
        let found: Vec<&str> = tools
            .iter()
            .copied()
            .filter(|t| tool_available(t))
            .collect();
        results.push(
            BenchmarkResult::pass(category, name, "tools_found", vec![found.len() as f64])
                .with_note(format!("present: {}", found.join(", "))),
        );
    }

    // Notification delivery (non-interactive, unlike dialogs).
    let notification = petrel_plugin_notification::NotificationPlugin::new();
    let send = notification
        .commands()
        .iter()
        .find(|c| c.name == "notification:send")
        .unwrap()
        .clone();
    match (send.handler)(&json!({ "title": "Petrel Bench", "body": "probe" })) {
        Ok(_) => results.push(BenchmarkResult::pass(
            category,
            "notification_send",
            "bool",
            vec![1.0],
        )),
        Err(e) => results.push(BenchmarkResult::unsupported(
            category,
            "notification_send",
            format!("no working notification tool here: {e}"),
        )),
    }

    // Features with no implementation anywhere in the workspace.
    for (name, reason) in [
        (
            "system_tray",
            "no tray implementation in petrel-native-integration or elsewhere in the workspace",
        ),
        (
            "native_menus",
            "no native menu API in the workspace (windows are tao-only)",
        ),
        (
            "drag_and_drop",
            "no drag-and-drop handling in the runtime/rendering crates",
        ),
        ("deep_links", "no deep-link URL handling in the runtime"),
        (
            "custom_url_protocols",
            "no custom protocol registration in the workspace",
        ),
        (
            "file_associations",
            "no file-association registration (packages are portable/.deb data only)",
        ),
        (
            "monitor_detection",
            "no monitor enumeration API; only hardware RAM/CPU detection exists (runtime-core)",
        ),
        (
            "high_dpi_support",
            "no explicit DPI handling beyond tao's logical sizing; untested",
        ),
    ] {
        results.push(BenchmarkResult::unsupported(category, name, reason));
    }

    // Display/server environment (informational, measured live).
    let has_display =
        std::env::var_os("DISPLAY").is_some() || std::env::var_os("WAYLAND_DISPLAY").is_some();
    results.push(
        BenchmarkResult::pass(
            category,
            "display_environment_present",
            "bool",
            vec![f64::from(has_display)],
        )
        .with_note(if has_display {
            "DISPLAY/WAYLAND_DISPLAY set"
        } else {
            "headless environment"
        }),
    );

    let _ = Arc::clone(&Arc::new(()));
    results
}

/// Cross-platform compatibility matrix for the *current* platform,
/// generated from live probes + compile-time target facts.
pub fn run_compat(cfg: &SuiteConfig) -> Vec<BenchmarkResult> {
    let _ = cfg;
    let category = "cross-platform";
    let mut results = Vec::new();

    // cfg!-based platform facts (compile-time truth for this binary).
    let os = std::env::consts::OS;
    results.push(
        BenchmarkResult::pass(category, "platform_identity", "bool", vec![1.0]).with_note(format!(
            "target_os={os} arch={} (compiled for this platform)",
            std::env::consts::ARCH
        )),
    );

    // WebView backend per OS (the mapping the rendering crate relies on).
    let backend = match os {
        "windows" => "WebView2 (via wry)",
        "macos" => "WKWebView (via wry)",
        "linux" => "WebKitGTK (via wry)",
        other => other,
    };
    let backend_supported = matches!(os, "windows" | "macos" | "linux");
    if backend_supported {
        results.push(
            BenchmarkResult::pass(category, "webview_backend", "bool", vec![1.0])
                .with_note(backend),
        );
    } else {
        results.push(BenchmarkResult::unsupported(
            category,
            "webview_backend",
            format!("no wry backend mapping for target_os={os}"),
        ));
    }

    // Clipboard/dialog/notification tool availability on this platform.
    let clipboard_tools: &[&str] = match os {
        "windows" => &["clip", "powershell"],
        "macos" => &["pbcopy", "pbpaste"],
        _ => &["wl-copy", "wl-paste", "xclip", "xsel"],
    };
    let found: Vec<&&str> = clipboard_tools
        .iter()
        .filter(|t| tool_available(t))
        .collect();
    results.push(
        BenchmarkResult::pass(
            category,
            "clipboard_tools_present",
            "tools",
            vec![found.len() as f64],
        )
        .with_note(format!(
            "platform clipboard tools found: {}",
            found.iter().map(|s| **s).collect::<Vec<_>>().join(", ")
        )),
    );

    // Packaging mechanisms actually exercisable here.
    match os {
        "linux" => {
            let has_dpkg = tool_available("dpkg-deb");
            results.push(
                BenchmarkResult::pass(
                    category,
                    "deb_packaging_tool",
                    "bool",
                    vec![f64::from(has_dpkg)],
                )
                .with_note(if has_dpkg {
                    "dpkg-deb present: .deb packaging available"
                } else {
                    "dpkg-deb missing"
                }),
            );
            results.push(BenchmarkResult::unsupported(
                category,
                "msi_nsis_packaging_on_linux",
                "installer formats for Windows are not implemented (see bundler)",
            ));
        }
        "windows" | "macos" => {
            results.push(BenchmarkResult::unsupported(
                category,
                "deb_packaging_on_non_linux",
                "the .deb builder targets Linux/dpkg-deb",
            ));
        }
        _ => {}
    }

    // Filesystem + hardware detection sanity on this platform.
    let hw = petrel_runtime_core::DetectedHardware::detect();
    results.push(BenchmarkResult::pass(
        category,
        "hardware_detection_on_platform",
        "bool",
        vec![f64::from(hw.total_ram_bytes > 0)],
    ));

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_probe_works() {
        // `true`/`false` style coreutils exist on POSIX CI; on Windows
        // `where` differs — only assert the PATH search itself doesn't
        // panic and absolute-path logic is right.
        assert!(!tool_available("/definitely/not/here/petrel-bench-probe"));
        let _ = tool_available("sh");
    }
}
