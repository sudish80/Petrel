//! OpenCode-style chat UI built with Petrel.
//!
//! A single native window rendering an OpenCode-like TUI (chat stream,
//! tool-call lines, composer, status bar, context/MCP sidebar). The
//! composer round-trips through the Petrel IPC bridge to the `chat`
//! command below, proving frontend↔Rust messaging in the look-alike.

use petrel_runtime::Builder;
use petrel_runtime_core::hardware::HardwareProfile;
use petrel_runtime_core::AppManifest;
use petrel_window_manager::WindowOptions;
use serde_json::json;
use tao::event_loop::EventLoop;

fn main() {
    let html = include_str!("../ui/index.html");

    let runtime = Builder::new()
        .manifest(AppManifest {
            name: "petrel-code".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.code".into(),
            ..Default::default()
        })
        .profile(HardwareProfile::Balanced)
        .build()
        .expect("failed to build Petrel runtime");

    runtime.on("chat", |payload| {
        let message = payload
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let lower = message.to_lowercase();
        let reply = if lower.contains("summary") || lower.contains("summarize") {
            "Petrel is a Rust desktop framework on native WebViews (wry/tao): \
             Builder/Runtime facade, JSON IPC bridge, capability-gated plugins, \
             hardware profiles (ultralite/balanced/performance), and a petrel CLI \
             with create/dev/build/optimize/package. 94 tests pass."
                .to_string()
        } else if lower.contains("status") {
            "All plugin scaffolds implemented, window:create queued to the event \
             loop, portable + .deb packaging working. Remaining: installer \
             formats beyond .deb, code signing, and a remote for CI."
                .to_string()
        } else {
            format!("Echoed from Rust via Petrel IPC: {message}")
        };
        Ok(json!({ "reply": reply }))
    });

    let event_loop = EventLoop::new();
    runtime
        .create_window(
            &event_loop,
            "main",
            WindowOptions {
                title: "Petrel Code".into(),
                width: 1280.0,
                height: 800.0,
                ..Default::default()
            },
            html.to_string(),
        )
        .expect("failed to create window");

    runtime.run(event_loop);
}
