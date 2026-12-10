use petrel_runtime::{Builder, RuntimeConfig};
use petrel_window_manager::WindowOptions;
use serde_json::json;
use tao::event_loop::EventLoop;

fn main() {
    let html = include_str!("../ui/index.html");

    // Load `petrel.toml` from the crate root (next to Cargo.toml).
    let config_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("petrel.toml");
    let config = RuntimeConfig::from_file(&config_path).expect("failed to read petrel.toml");

    let runtime = Builder::new()
        .config(config)
        .build()
        .expect("failed to build Petrel runtime");

    runtime.on("greet", |payload| {
        let name = payload.get("name").and_then(|v| v.as_str()).unwrap_or("world");
        Ok(json!({ "reply": format!("Hello, {name}!") }))
    });

    let event_loop = EventLoop::new();
    runtime
        .create_window(
            &event_loop,
            "main",
            WindowOptions {
                title: "__PROJECT_NAME__".into(),
                ..Default::default()
            },
            html.to_string(),
        )
        .expect("failed to create window");

    runtime.run(event_loop);
}
