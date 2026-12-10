use std::path::{Path, PathBuf};
use std::process::Command;

use clap::{Parser, Subcommand};
use petrel_runtime_core::DetectedHardware;

#[derive(Parser)]
#[command(
    name = "petrel",
    version,
    about = "Petrel — lightweight Rust desktop framework CLI"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Create a new Petrel project from a template
    Create {
        /// Project name (also used for the crate name)
        name: String,
        /// Template: vanilla | react | vue | svelte
        #[arg(long, default_value = "vanilla")]
        template: String,
    },
    /// Run the current project in development mode
    Dev {
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Build the current project in release mode
    Build {
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Inspect the development environment
    Doctor,
    /// Remove build artifacts
    Clean {
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Run the framework benchmark suite
    Bench {
        #[arg(long, default_value = "true")]
        release: bool,
    },
    /// Manage plugins
    Plugin {
        #[command(subcommand)]
        action: PluginAction,
    },
    /// Package the current project into a portable bundle (Phase 6)
    Package {
        /// Package format: portable | deb
        #[arg(long, default_value = "portable")]
        format: String,
        /// Path to the binary to package (default: `target/release/<crate>`)
        #[arg(long)]
        binary: Option<PathBuf>,
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Optimize the current project (Phase 5): report, and with --apply
    /// write, recommended Cargo release-profile settings for its profile
    Optimize {
        /// Write the recommended settings to Cargo.toml
        #[arg(long)]
        apply: bool,
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Apply a hardware profile to the current project
    Profile {
        profile: String,
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Check an update feed for a newer release (Phase 6)
    Update {
        /// Path to a JSON update feed (`{"releases": [...]}`)
        #[arg(long)]
        feed: Option<PathBuf>,
        /// Attempt to install this downloaded artifact for the newest
        /// release (requires a configured signature verifier; the CLI
        /// has none and will refuse — see petrel-updater library API)
        #[arg(long)]
        install: Option<PathBuf>,
    },
    /// Install framework tooling (Phase 6)
    Install,
}

#[derive(Subcommand)]
enum PluginAction {
    /// List registered plugins
    List,
    /// Add a plugin dependency
    Add { name: String },
}

fn main() {
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Create { name, template } => cmd_create(&name, &template),
        Commands::Dev { project } => cmd_run(&project, &["run"]),
        Commands::Build { project } => cmd_run(&project, &["build", "--release"]),
        Commands::Doctor => cmd_doctor(),
        Commands::Clean { project } => cmd_clean(&project),
        Commands::Bench { release } => cmd_bench(release),
        Commands::Plugin { action } => match action {
            PluginAction::List => cmd_plugin_list(),
            PluginAction::Add { name } => stub(&format!("plugin add {name}"), 4),
        },
        Commands::Package {
            format,
            binary,
            project,
        } => cmd_package(&project, &format, binary.as_deref()),
        Commands::Optimize { apply, project } => cmd_optimize(&project, apply),
        Commands::Profile { profile, project } => cmd_profile(&profile, &project),
        Commands::Update { feed, install } => cmd_update(feed.as_deref(), install.as_deref()),
        Commands::Install => stub("install", 6),
    };
    if let Err(e) = result {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn cmd_create(name: &str, template: &str) -> Result<(), String> {
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err("project name must contain only ASCII letters, digits, '-' or '_'".into());
    }
    let template_dir = match template {
        "vanilla" => repo_path("packages/templates/vanilla"),
        "react" => repo_path("packages/templates/react"),
        "vue" => repo_path("packages/templates/vue"),
        "svelte" => repo_path("packages/templates/svelte"),
        other => {
            return Err(format!(
                "unknown template `{other}` (available: vanilla, react, vue, svelte)"
            ))
        }
    };
    let target = PathBuf::from(name);
    if target.exists() {
        return Err(format!("destination `{}` already exists", target.display()));
    }
    copy_tree(&template_dir, &target)?;
    let identifier = format!(
        "app.{}.{}",
        name.to_lowercase().replace([' ', '_', '-'], "."),
        name.to_lowercase().replace([' ', '_', '-'], "")
    );
    // Point generated projects at the local framework checkout. The
    // path is canonicalized and escaped so it can be embedded in a
    // TOML basic string regardless of the filesystem layout.
    let repo_root = std::fs::canonicalize(repo_path(""))
        .map_err(|e| format!("failed to locate framework checkout: {e}"))?;
    let petrel_root = toml_string_escape(&repo_root.to_string_lossy());
    let crate_name = name.replace('-', "_");
    let replacements = [
        ("__PROJECT_NAME__", name),
        ("__IDENTIFIER__", &identifier),
        ("__CRATE__", &crate_name),
        ("__PETREL_ROOT__", &petrel_root),
    ];
    substitute(&target.join("petrel.toml"), &replacements)?;
    substitute(&target.join("Cargo.toml"), &replacements)?;
    substitute(&target.join("src/main.rs"), &replacements)?;
    let ui_index = target.join("ui/index.html");
    if ui_index.exists() {
        substitute(&ui_index, &replacements)?;
    }
    println!("created project `{name}` at {}", target.display());
    println!("  next: cd {name} && petrel dev");
    Ok(())
}

fn substitute(file: &Path, replacements: &[(&str, &str)]) -> Result<(), String> {
    let raw = std::fs::read_to_string(file).map_err(|e| e.to_string())?;
    let mut out = raw;
    for (from, to) in replacements {
        out = out.replace(from, to);
    }
    std::fs::write(file, out).map_err(|e| e.to_string())
}

/// Escape a string for embedding inside a TOML basic string
/// (double-quoted). Backslashes and double quotes are escaped, and
/// control characters become `\uXXXX` escapes.
fn toml_string_escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn cmd_run(project: &Path, args: &[&str]) -> Result<(), String> {
    let project = resolve_project(project)?;
    println!("running cargo {args:?} in {}", project.display());
    let status = Command::new("cargo")
        .args(args)
        .current_dir(&project)
        .status()
        .map_err(|e| format!("failed to spawn cargo: {e}"))?;
    if !status.success() {
        return Err("cargo exited with a non-zero status".into());
    }
    Ok(())
}

fn cmd_doctor() -> Result<(), String> {
    let hw = DetectedHardware::detect();
    println!("Petrel doctor");
    println!("  rustc      : {}", version_of("rustc", &["--version"]));
    println!("  cargo      : {}", version_of("cargo", &["--version"]));
    println!("  OS         : {}", std::env::consts::OS);
    println!("  arch       : {}", std::env::consts::ARCH);
    println!("  logical CPU: {}", hw.logical_cpus);
    println!("  total RAM  : {} MiB", hw.total_ram_bytes / (1024 * 1024));
    println!(
        "  avail RAM  : {} MiB",
        hw.available_ram_bytes / (1024 * 1024)
    );
    println!("  profile    : auto-detect; explicit user settings always win");
    println!(
        "  WebKitGTK : {}",
        if webkit_present() {
            "OK (webkit2gtk-4.1)"
        } else {
            "missing"
        }
    );
    println!(
        "  display    : {}",
        if std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok() {
            "available"
        } else {
            "none (headless)"
        }
    );
    Ok(())
}

fn webkit_present() -> bool {
    Command::new("pkg-config")
        .args(["--exists", "webkit2gtk-4.1"])
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn version_of(bin: &str, args: &[&str]) -> String {
    Command::new(bin)
        .args(args)
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|| "not found".into())
}

fn cmd_clean(project: &Path) -> Result<(), String> {
    let project = resolve_project(project)?;
    let target = project.join("target");
    if target.exists() {
        std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        println!("removed {}", target.display());
    } else {
        println!("no target directory to clean");
    }
    Ok(())
}

fn cmd_bench(release: bool) -> Result<(), String> {
    let mut args = vec!["run", "-p", "petrel-benchmarks"];
    if release {
        args.push("--release");
    }
    let root = repo_path("");
    let status = Command::new("cargo")
        .args(&args)
        .current_dir(&root)
        .status()
        .map_err(|e| format!("failed to spawn cargo: {e}"))?;
    if !status.success() {
        return Err("benchmarks exited with a non-zero status".into());
    }
    Ok(())
}

fn cmd_profile(profile: &str, project: &Path) -> Result<(), String> {
    if !matches!(profile, "ultralite" | "balanced" | "performance") {
        return Err("profile must be one of: ultralite, balanced, performance".into());
    }
    let project = resolve_project(project)?;
    let config = project.join("petrel.toml");
    if !config.exists() {
        return Err("no petrel.toml found in project".into());
    }
    let raw = std::fs::read_to_string(&config).map_err(|e| e.to_string())?;
    let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let mut replaced = false;
    for line in lines.iter_mut() {
        if line.trim_start().starts_with("profile = ") {
            *line = format!("profile = \"{profile}\"");
            replaced = true;
        }
    }
    if !replaced {
        // Insert at the top level: before the first table header so the
        // key does not land inside a section like [permissions].
        let insert_at = lines
            .iter()
            .position(|line| line.trim_start().starts_with('['))
            .unwrap_or(lines.len());
        lines.insert(insert_at, format!("profile = \"{profile}\""));
    }
    let mut out = lines.join("\n");
    out.push('\n');
    std::fs::write(&config, out).map_err(|e| e.to_string())?;
    println!("set profile `{profile}` in {}", config.display());
    Ok(())
}

fn cmd_plugin_list() -> Result<(), String> {
    let root = repo_path("");
    let plugins_dir = root.join("plugins");
    if plugins_dir.exists() {
        for entry in std::fs::read_dir(plugins_dir).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if entry.path().join("Cargo.toml").exists() {
                println!("{}", entry.file_name().to_string_lossy());
            }
        }
    }
    Ok(())
}

/// Read a top-level `key = "value"` string from a TOML document
/// (stops at the first table header).
fn toml_top_level_value(raw: &str, key: &str) -> Option<String> {
    for line in raw.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            break;
        }
        if let Some((k, v)) = line.split_once('=') {
            if k.trim() == key {
                return Some(v.trim().trim_matches('"').to_string());
            }
        }
    }
    None
}

/// Read `key = "value"` from a named TOML table section.
fn toml_section_value(raw: &str, section: &str, key: &str) -> Option<String> {
    let header = format!("[{section}]");
    let mut in_section = false;
    for line in raw.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == header;
            continue;
        }
        if in_section {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == key {
                    return Some(v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    None
}

/// `(key, value)` pairs set in `[profile.release]`, in file order.
fn release_section_settings(raw: &str) -> Vec<(String, String)> {
    let mut settings = Vec::new();
    let mut in_section = false;
    for line in raw.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_section = line == "[profile.release]";
            continue;
        }
        if in_section {
            if let Some((k, v)) = line.split_once('=') {
                settings.push((k.trim().to_string(), v.trim().to_string()));
            }
        }
    }
    settings
}

fn profile_name(profile: petrel_runtime_core::HardwareProfile) -> &'static str {
    use petrel_runtime_core::HardwareProfile;
    match profile {
        HardwareProfile::Ultralite => "ultralite",
        HardwareProfile::Balanced => "balanced",
        HardwareProfile::Performance => "performance",
    }
}

/// Recommended `[profile.release]` settings (TOML literals) per profile.
fn recommended_release_settings(profile: &str) -> Vec<(&'static str, &'static str)> {
    let opt_level = if profile == "ultralite" { "\"s\"" } else { "3" };
    vec![
        ("opt-level", opt_level),
        ("lto", "\"thin\""),
        ("strip", "true"),
    ]
}

/// Insert any missing recommended keys into `[profile.release]`,
/// creating the section at the end of the file when absent.
/// Existing values are never overwritten.
fn apply_release_settings(raw: &str, recommended: &[(&str, &str)]) -> String {
    let existing = release_section_settings(raw);
    let missing: Vec<(&str, &str)> = recommended
        .iter()
        .copied()
        .filter(|(key, _)| !existing.iter().any(|(k, _)| k == key))
        .collect();
    if missing.is_empty() {
        return raw.to_string();
    }
    let mut lines: Vec<String> = raw.lines().map(str::to_string).collect();
    let section_at = lines.iter().position(|l| l.trim() == "[profile.release]");
    match section_at {
        None => {
            lines.push(String::new());
            lines.push("[profile.release]".to_string());
            for (key, value) in missing {
                lines.push(format!("{key} = {value}"));
            }
        }
        Some(start) => {
            // Insert at the end of the section (before the next table).
            let insert_at = lines[start + 1..]
                .iter()
                .position(|l| l.trim().starts_with('['))
                .map(|offset| start + 1 + offset)
                .unwrap_or(lines.len());
            let new_lines: Vec<String> = missing
                .iter()
                .map(|(key, value)| format!("{key} = {value}"))
                .collect();
            for (offset, line) in new_lines.into_iter().enumerate() {
                lines.insert(insert_at + offset, line);
            }
        }
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

fn cmd_optimize(project: &Path, apply: bool) -> Result<(), String> {
    let project = resolve_project(project)?;
    let config_path = project.join("petrel.toml");
    if !config_path.exists() {
        return Err("no petrel.toml found in project".into());
    }
    let config_raw = std::fs::read_to_string(&config_path).map_err(|e| e.to_string())?;
    let profile = toml_top_level_value(&config_raw, "profile");

    let hardware = DetectedHardware::detect();
    let detected = profile_name(hardware.default_profile());
    // Explicit user settings always win over auto-detection.
    let effective = profile.clone().unwrap_or_else(|| detected.to_string());

    let cargo_path = project.join("Cargo.toml");
    let cargo_raw = std::fs::read_to_string(&cargo_path).map_err(|e| e.to_string())?;
    let release = release_section_settings(&cargo_raw);
    let recommended = recommended_release_settings(&effective);

    println!("Petrel optimize: {}", project.display());
    println!(
        "  profile (petrel.toml): {}",
        profile.as_deref().unwrap_or("auto (hardware-detected)")
    );
    println!("  detected profile     : {detected}");
    println!(
        "  effective profile    : {effective} ({} logical CPUs, {} MiB RAM)",
        hardware.logical_cpus,
        hardware.total_ram_bytes / (1024 * 1024)
    );
    if release.is_empty() {
        println!("  [profile.release]    : not set");
    } else {
        println!("  [profile.release]    :");
        for (key, value) in &release {
            println!("    {key} = {value}");
        }
    }

    let mut missing = 0;
    for (key, value) in &recommended {
        if !release.iter().any(|(k, _)| k == key) {
            println!("  recommend: {key} = {value}");
            missing += 1;
        }
    }
    if missing == 0 {
        println!("  Cargo.toml release profile already matches the recommendations.");
        return Ok(());
    }
    if !apply {
        println!("Run `petrel optimize --apply` to write the recommended settings.");
        return Ok(());
    }
    let updated = apply_release_settings(&cargo_raw, &recommended);
    std::fs::write(&cargo_path, updated).map_err(|e| e.to_string())?;
    println!(
        "Wrote [profile.release] settings to {}",
        cargo_path.display()
    );
    Ok(())
}

fn cmd_package(project: &Path, format: &str, binary: Option<&Path>) -> Result<(), String> {
    let package_format = match format {
        "portable" => petrel_bundler::PackageFormat::Portable,
        "deb" => petrel_bundler::PackageFormat::Deb,
        other => {
            return Err(format!(
                "unsupported package format `{other}` (supported: portable, deb)"
            ))
        }
    };
    let project = resolve_project(project)?;
    let cargo_raw =
        std::fs::read_to_string(project.join("Cargo.toml")).map_err(|e| e.to_string())?;
    let package_name = toml_section_value(&cargo_raw, "package", "name")
        .ok_or_else(|| "no [package] name found in Cargo.toml".to_string())?;

    let binary_path = match binary {
        Some(path) => path.to_path_buf(),
        None => {
            let exe = if cfg!(windows) {
                format!("{package_name}.exe")
            } else {
                package_name.clone()
            };
            project.join("target/release").join(exe)
        }
    };
    if !binary_path.is_file() {
        return Err(format!(
            "binary not found: {} (run `petrel build` first, or pass --binary <path>)",
            binary_path.display()
        ));
    }

    let config_path = project.join("petrel.toml");
    let config_raw = if config_path.exists() {
        std::fs::read_to_string(&config_path).map_err(|e| e.to_string())?
    } else {
        String::new()
    };
    let identifier = toml_top_level_value(&config_raw, "identifier")
        .unwrap_or_else(|| format!("app.{}", package_name.replace('-', "_")));
    let version =
        toml_top_level_value(&config_raw, "version").unwrap_or_else(|| "0.1.0".to_string());

    let mut extra_files = Vec::new();
    if config_path.is_file() {
        extra_files.push(config_path);
    }
    let request = petrel_bundler::PackageRequest {
        binary: binary_path.display().to_string(),
        identifier,
        version,
        icon: None,
        formats: vec![package_format],
        sign: false,
        extra_files,
    };
    let created = petrel_bundler::create_package(&request, &project.join("dist"))
        .map_err(|e| e.to_string())?;
    match package_format {
        petrel_bundler::PackageFormat::Deb => {
            println!("created deb package: {}", created.display())
        }
        _ => println!("created portable bundle: {}", created.display()),
    }
    Ok(())
}

fn cmd_update(feed: Option<&Path>, install: Option<&Path>) -> Result<(), String> {
    let current = env!("CARGO_PKG_VERSION");
    let Some(feed_path) = feed else {
        if install.is_some() {
            return Err("petrel update --install requires --feed <feed.json>".into());
        }
        println!(
            "petrel update: no update feed configured (current version {current}); \
             pass --feed <feed.json> to check for updates"
        );
        return Ok(());
    };
    let raw = std::fs::read_to_string(feed_path)
        .map_err(|e| format!("failed to read update feed {}: {e}", feed_path.display()))?;
    match petrel_updater::select_update_from_feed(current, &raw).map_err(|e| e.to_string())? {
        Some(release) => {
            println!("update available: {} (current {current})", release.version);
            if let Some(notes) = &release.notes {
                println!("  notes: {notes}");
            }
            println!(
                "  signature: {} (verify before installing any update)",
                if release.signature.is_empty() {
                    "none"
                } else {
                    "present, not verified by this check"
                }
            );
            if install.is_some() {
                return Err(
                    "installing updates from the CLI is not supported: no signature \
                     verifier is configured; use the petrel-updater library \
                     install_update API with your verifier"
                        .into(),
                );
            }
        }
        None => println!("up to date (current {current})"),
    }
    Ok(())
}

fn stub(what: &str, phase: u32) -> Result<(), String> {
    println!(
        "`{what}` is planned for Phase {phase} of the roadmap (see documentation/architecture.md)"
    );
    Ok(())
}

fn resolve_project(start: &Path) -> Result<PathBuf, String> {
    let start = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(start)
    };
    let mut dir = Some(start.as_path());
    while let Some(d) = dir {
        if d.join("petrel.toml").exists() || d.join("Cargo.toml").exists() {
            return Ok(d.to_path_buf());
        }
        dir = d.parent();
    }
    Err("no petrel project found (looked for petrel.toml or Cargo.toml)".into())
}

fn repo_path(relative: &str) -> PathBuf {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest_dir.join("../../").join(relative)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
        std::fs::create_dir_all(to).map_err(|e| e.to_string())?;
        for entry in std::fs::read_dir(from).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let src = entry.path();
            let dst = to.join(entry.file_name());
            if src.is_dir() {
                copy_dir(&src, &dst)?;
            } else {
                std::fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    }
    copy_dir(from, to)
}
