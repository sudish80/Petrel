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
            name: "petrel-hello".into(),
            version: "0.1.0".into(),
            identifier: "app.petrel.hello".into(),
            ..Default::default()
        })
        .profile(HardwareProfile::Ultralite)
        .build()
        .expect("failed to build Petrel runtime");

    runtime.on("greet", |payload| {
        let name = payload
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("world");
        Ok(json!({ "reply": format!("Hello, {name}!") }))
    });

    runtime.on("resource:stats", |_| {
        let (rss, virt) = petrel_resource_manager::memory_usage().unwrap_or((0, 0));
        Ok(json!({
            "rssMiB": rss as f64 / (1024.0 * 1024.0),
            "virtualMiB": virt as f64 / (1024.0 * 1024.0),
        }))
    });

    let event_loop = EventLoop::new();
    runtime
        .create_window(
            &event_loop,
            "main",
            WindowOptions {
                title: "Petrel Hello".into(),
                width: 720.0,
                height: 480.0,
                ..Default::default()
            },
            html.to_string(),
        )
        .expect("failed to create window");

    runtime.run(event_loop);
}
