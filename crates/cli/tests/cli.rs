//! End-to-end tests for the `petrel` CLI.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cli() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_petrel"))
}

fn run(args: &[&str], cwd: &std::path::Path) -> Output {
    Command::new(cli())
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("run petrel CLI")
}

/// Canonicalized framework checkout root, matching what the CLI embeds.
fn repo_root() -> PathBuf {
    std::fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

fn temp_dir(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!("petrel-cli-test-{}-{tag}", std::process::id()))
}

#[test]
fn doctor_reports_toolchain() {
    let out = run(&["doctor"], std::path::Path::new("."));
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Petrel doctor"));
    assert!(text.contains("rustc"));
}

#[test]
fn create_and_clean_project() {
    let root = temp_dir("clean");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let out = run(&["create", "demo", "--template", "vanilla"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.join("demo");
    assert!(project.join("petrel.toml").exists());
    assert!(project.join("Cargo.toml").exists());
    assert!(project.join("src/main.rs").exists());

    // The generated Cargo.toml must have every direct dependency the
    // template source uses, with __PETREL_ROOT__ replaced by the
    // canonicalized checkout path.
    let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(
        !cargo.contains("__PETREL_ROOT__"),
        "placeholder not replaced"
    );
    assert!(cargo.contains("petrel-runtime"));
    assert!(cargo.contains("petrel-window-manager"));
    assert!(cargo.contains("serde_json"));
    assert!(cargo.contains("tao"));
    assert!(cargo.contains(&format!("path = \"{}", repo_root().display())));
    assert!(cargo.contains(&format!("{}/crates/runtime", repo_root().display())));

    // petrel.toml gets project name and identifier; main.rs must
    // bootstrap from the config instead of a hardcoded profile.
    let config = std::fs::read_to_string(project.join("petrel.toml")).unwrap();
    assert!(config.contains("name = \"demo\""));
    assert!(config.contains("identifier = \"app.demo.demo\""));
    assert!(config.contains("profile = \"balanced\""));
    let main = std::fs::read_to_string(project.join("src/main.rs")).unwrap();
    assert!(main.contains("RuntimeConfig::from_file"));
    assert!(main.contains(".config("));
    assert!(
        !main.contains("HardwareProfile"),
        "hardcoded profile remains"
    );

    let out = run(&["profile", "ultralite", "."], &project);
    assert!(out.status.success());
    let config = std::fs::read_to_string(project.join("petrel.toml")).unwrap();
    assert!(config.contains("profile = \"ultralite\""));
    // `profile` must stay at the top level, before [permissions].
    let profile_pos = config.find("profile = \"ultralite\"").unwrap();
    let permissions_pos = config.find("[permissions]").unwrap();
    assert!(profile_pos < permissions_pos, "profile not at top level");

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn create_react_template_substitutes_deps() {
    let root = temp_dir("react");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let out = run(&["create", "my-app", "--template", "react"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.join("my-app");
    assert!(project.join("ui/index.html").exists());

    let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
    assert!(cargo.contains("name = \"my_app\""));
    assert!(!cargo.contains("__PETREL_ROOT__"));
    assert!(cargo.contains(&format!("{}/crates/runtime", repo_root().display())));

    let config = std::fs::read_to_string(project.join("petrel.toml")).unwrap();
    assert!(config.contains("name = \"my-app\""));
    assert!(config.contains("identifier = \"app.my.app.myapp\""));

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn create_vue_and_svelte_templates_substitute() {
    for (template, marker) in [("vue", "vue.global.prod.js"), ("svelte", "svelte/compiler")] {
        let root = temp_dir(template);
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let name = format!("{template}-app");
        let out = run(&["create", &name, "--template", template], &root);
        assert!(
            out.status.success(),
            "{template}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let project = root.join(&name);

        let cargo = std::fs::read_to_string(project.join("Cargo.toml")).unwrap();
        assert!(!cargo.contains("__PETREL_ROOT__"), "{template}: {cargo}");
        assert!(
            cargo.contains(&format!("{}/crates/runtime", repo_root().display())),
            "{template}"
        );

        let config = std::fs::read_to_string(project.join("petrel.toml")).unwrap();
        assert!(
            config.contains(&format!("name = \"{name}\"")),
            "{template}: {config}"
        );

        let html = std::fs::read_to_string(project.join("ui/index.html")).unwrap();
        assert!(
            !html.contains("__PROJECT_NAME__"),
            "{template}: placeholders remain"
        );
        assert!(
            html.contains(marker),
            "{template}: missing framework marker"
        );

        std::fs::remove_dir_all(&root).unwrap();
    }
}

#[test]
fn optimize_reports_recommendations_and_apply_is_idempotent() {
    let root = temp_dir("optimize");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let out = run(&["create", "demo", "--template", "vanilla"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.join("demo");
    let cargo_path = project.join("Cargo.toml");
    let cargo_before = std::fs::read_to_string(&cargo_path).unwrap();

    // Report-only run: recommends settings, changes nothing.
    let out = run(&["optimize", "."], &project);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("recommend: opt-level = 3"), "{text}");
    assert!(text.contains("[profile.release]"), "{text}");
    assert_eq!(std::fs::read_to_string(&cargo_path).unwrap(), cargo_before);

    // Apply run: writes the section.
    let out = run(&["optimize", "--apply", "."], &project);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cargo = std::fs::read_to_string(&cargo_path).unwrap();
    assert!(cargo.contains("[profile.release]"), "{cargo}");
    assert!(cargo.contains("opt-level = 3"), "{cargo}");
    assert!(cargo.contains("lto = \"thin\""), "{cargo}");
    assert!(cargo.contains("strip = true"), "{cargo}");

    // Idempotent: a second apply changes nothing.
    let out = run(&["optimize", "--apply", "."], &project);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("already matches"), "{text}");
    let cargo = std::fs::read_to_string(&cargo_path).unwrap();
    assert_eq!(cargo.matches("[profile.release]").count(), 1, "{cargo}");
    assert_eq!(cargo.matches("lto =").count(), 1, "{cargo}");

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn package_creates_portable_bundle() {
    let root = temp_dir("package");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let out = run(&["create", "demo", "--template", "vanilla"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.join("demo");

    // Unsupported formats fail loudly instead of faking success.
    let out = run(&["package", "--format", "msi", "."], &project);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("unsupported package format"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Pretend `petrel build` produced a release binary.
    let release_dir = project.join("target/release");
    std::fs::create_dir_all(&release_dir).unwrap();
    std::fs::write(release_dir.join("demo"), b"fake-release-binary").unwrap();

    let out = run(&["package", "."], &project);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("created portable bundle"), "{text}");

    let bundle = project.join("dist/app.demo.demo-0.1.0");
    assert_eq!(
        std::fs::read(bundle.join("demo")).unwrap(),
        b"fake-release-binary"
    );
    let manifest = std::fs::read_to_string(bundle.join("petrel-package.json")).unwrap();
    assert!(
        manifest.contains("\"identifier\": \"app.demo.demo\""),
        "{manifest}"
    );

    // Debian format goes through dpkg-deb when available.
    #[cfg(target_os = "linux")]
    {
        let out = run(&["package", "--format", "deb", "."], &project);
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("created deb package"), "{text}");
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        let deb = project.join(format!("dist/app.demo.demo_0.1.0_{arch}.deb"));
        assert!(deb.is_file(), "deb missing: {}", deb.display());
    }

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn update_checks_feed() {
    let root = temp_dir("update");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    // No feed configured: guidance, not an error.
    let out = run(&["update"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("no update feed configured"), "{text}");

    std::fs::write(
        root.join("feed.json"),
        r#"{"releases":[{"version":"0.0.1"},{"version":"9.9.9","notes":"new stuff","signature":[1]}]}"#,
    )
    .unwrap();
    let out = run(&["update", "--feed", "feed.json"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("update available: 9.9.9"), "{text}");
    assert!(text.contains("new stuff"), "{text}");

    std::fs::write(
        root.join("feed.json"),
        r#"{"releases":[{"version":"0.0.1"}]}"#,
    )
    .unwrap();
    let out = run(&["update", "--feed", "feed.json"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("up to date"), "{text}");

    // --install refuses: the CLI has no signature verifier configured.
    std::fs::write(root.join("artifact.bin"), b"fake").unwrap();
    std::fs::write(
        root.join("feed.json"),
        r#"{"releases":[{"version":"9.9.9","signature":[1]}]}"#,
    )
    .unwrap();
    let out = run(
        &["update", "--feed", "feed.json", "--install", "artifact.bin"],
        &root,
    );
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no signature verifier"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    std::fs::remove_dir_all(&root).unwrap();
}

/// A freshly generated project must actually compile, not just have the
/// right placeholder substitutions. This is the slowest test in the suite
/// (it type-checks the whole petrel runtime stack in the generated
/// project's own target directory).
#[test]
fn generated_project_compiles_with_cargo_check() {
    let root = temp_dir("generated-check");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let out = run(&["create", "demo-check", "--template", "vanilla"], &root);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let project = root.join("demo-check");

    let out = Command::new("cargo")
        .args(["check", "--offline"])
        .current_dir(&project)
        // Own target dir: sharing the workspace target would contend for
        // Cargo's build lock with the outer `cargo test` invocation.
        .env("CARGO_TARGET_DIR", root.join("target"))
        .env("CARGO_TERM_COLOR", "never")
        .output()
        .expect("run cargo check on generated project");
    assert!(
        out.status.success(),
        "generated project failed `cargo check`:\nstdout:\n{}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn create_rejects_unknown_template() {
    let root = temp_dir("unknown");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let out = run(&["create", "x", "--template", "nope"], &root);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("unknown template"));

    std::fs::remove_dir_all(&root).unwrap();
}

#[test]
fn create_rejects_invalid_name() {
    let root = temp_dir("badname");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();

    let out = run(&["create", "bad name!"], &root);
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(text.contains("project name"));

    std::fs::remove_dir_all(&root).unwrap();
}
