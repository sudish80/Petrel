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
        /// Template: vanilla | react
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
    /// Package the current project (Phase 6)
    Package {
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Optimize the current project (Phase 5)
    Optimize {
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Apply a hardware profile to the current project
    Profile {
        profile: String,
        #[arg(default_value = ".")]
        project: PathBuf,
    },
    /// Check for framework updates (Phase 6)
    Update,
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
        Commands::Package { project } => {
            stub(&format!("package (project: {})", project.display()), 6)
        }
        Commands::Optimize { project } => {
            stub(&format!("optimize (project: {})", project.display()), 5)
        }
        Commands::Profile { profile, project } => cmd_profile(&profile, &project),
        Commands::Update => stub("update", 6),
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
        other => {
            return Err(format!(
                "unknown template `{other}` (available: vanilla, react)"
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
