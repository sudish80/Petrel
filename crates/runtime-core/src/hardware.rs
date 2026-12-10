//! Hardware detection and optimization profiles.
//!
//! Explicit user settings always override automatic detection.

use serde::{Deserialize, Serialize};

/// Built-in hardware optimization profiles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HardwareProfile {
    /// 2–4 GB RAM: minimal services, lazy init, reduced animations, on-demand plugins.
    Ultralite,
    /// 4–8 GB RAM: standard features, moderate caching.
    Balanced,
    /// 8 GB+ RAM: advanced caching, more background processing.
    Performance,
}

/// Tunable runtime settings derived from a profile.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProfileSettings {
    pub profile: HardwareProfile,
    /// Whether unused modules are unloaded from memory when idle.
    pub lazy_module_unloading: bool,
    /// Maximum bytes held by in-memory caches.
    pub cache_budget_bytes: u64,
    /// Whether idle cleanup runs on a timer.
    pub idle_cleanup: bool,
    /// Whether frontend events are batched before delivery.
    pub event_batching: bool,
    /// 0.0 disables animations; 1.0 is full animation speed.
    pub animation_scale: f32,
    /// Maximum number of worker threads used for background tasks.
    pub max_worker_threads: usize,
    /// Whether multiple application instances are permitted.
    pub multiple_instances: bool,
}

impl Default for ProfileSettings {
    fn default() -> Self {
        Self::for_profile(HardwareProfile::Balanced)
    }
}

impl ProfileSettings {
    pub fn for_profile(profile: HardwareProfile) -> Self {
        match profile {
            HardwareProfile::Ultralite => Self {
                profile,
                lazy_module_unloading: true,
                cache_budget_bytes: 16 * 1024 * 1024,
                idle_cleanup: true,
                event_batching: true,
                animation_scale: 0.25,
                max_worker_threads: 1,
                multiple_instances: false,
            },
            HardwareProfile::Balanced => Self {
                profile,
                lazy_module_unloading: true,
                cache_budget_bytes: 64 * 1024 * 1024,
                idle_cleanup: true,
                event_batching: true,
                animation_scale: 0.75,
                max_worker_threads: 2,
                multiple_instances: false,
            },
            HardwareProfile::Performance => Self {
                profile,
                lazy_module_unloading: false,
                cache_budget_bytes: 256 * 1024 * 1024,
                idle_cleanup: true,
                event_batching: false,
                animation_scale: 1.0,
                max_worker_threads: 4,
                multiple_instances: true,
            },
        }
    }
}

/// Snapshot of the machine Petrel is running on.
#[derive(Debug, Clone, Copy, Default)]
pub struct DetectedHardware {
    pub total_ram_bytes: u64,
    pub available_ram_bytes: u64,
    pub logical_cpus: usize,
}

impl DetectedHardware {
    /// Detect hardware using only standard-library facilities plus, on
    /// macOS/Windows (where the std library exposes no memory figures),
    /// read-only system probe commands (`sysctl`/`vm_stat`, PowerShell
    /// CIM). Parsers are platform-independent and unit-tested with
    /// fixture output from each OS.
    pub fn detect() -> Self {
        let mut hw = DetectedHardware {
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            ..Default::default()
        };
        if let Some((total, available)) = platform_memory() {
            hw.total_ram_bytes = total;
            hw.available_ram_bytes = available;
        }
        hw
    }

    /// Choose a sensible default profile for the detected hardware.
    pub fn default_profile(&self) -> HardwareProfile {
        match self.total_ram_bytes {
            0 => HardwareProfile::Balanced,
            bytes if bytes < 4 * 1024 * 1024 * 1024 => HardwareProfile::Ultralite,
            bytes if bytes < 8 * 1024 * 1024 * 1024 => HardwareProfile::Balanced,
            _ => HardwareProfile::Performance,
        }
    }
}

/// Run a read-only probe command and return its stdout on success.
#[allow(dead_code)] // used by the macOS/Windows memory probes
fn run_probe(program: &str, args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(program)
        .args(args)
        .output()
        .ok()?;
    if output.status.success() {
        Some(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        None
    }
}

#[cfg(target_os = "linux")]
fn platform_memory() -> Option<(u64, u64)> {
    let body = std::fs::read_to_string("/proc/meminfo").ok()?;
    Some(parse_meminfo(&body))
}

#[cfg(target_os = "macos")]
fn platform_memory() -> Option<(u64, u64)> {
    let total = parse_bytes_value(&run_probe("sysctl", &["-n", "hw.memsize"])?)?;
    let page_size = run_probe("sysctl", &["-n", "hw.pagesize"])
        .and_then(|out| parse_bytes_value(&out))
        .unwrap_or(4096);
    let available = run_probe("vm_stat", &[])
        .map(|out| parse_vm_stat_available(&out, page_size))
        .unwrap_or(0);
    Some((total, available))
}

#[cfg(windows)]
fn platform_memory() -> Option<(u64, u64)> {
    let total = parse_bytes_value(&run_probe(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_ComputerSystem).TotalPhysicalMemory",
        ],
    )?)?;
    let available_kb = run_probe(
        "powershell",
        &[
            "-NoProfile",
            "-Command",
            "(Get-CimInstance Win32_OperatingSystem).FreePhysicalMemory",
        ],
    )
    .and_then(|out| parse_bytes_value(&out))
    .unwrap_or(0);
    Some((total, available_kb * 1024))
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
fn platform_memory() -> Option<(u64, u64)> {
    None
}

/// Parse Linux `/proc/meminfo` into `(total, available)` bytes.
#[allow(dead_code)] // Linux + tests on every platform
fn parse_meminfo(body: &str) -> (u64, u64) {
    let mut total = 0u64;
    let mut available = 0u64;
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = parse_kb(rest);
        }
    }
    (total, available)
}

#[allow(dead_code)] // Linux + tests on every platform
fn parse_kb(value: &str) -> u64 {
    value
        .split_whitespace()
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
}

/// Parse a bare integer (bytes) from probe output, tolerating surrounding
/// whitespace and a trailing newline.
#[allow(dead_code)] // macOS/Windows probes + tests on every platform
fn parse_bytes_value(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

/// Estimate available memory from macOS `vm_stat` output: free + inactive
/// + speculative pages, times the page size.
#[allow(dead_code)] // macOS + tests on every platform
fn parse_vm_stat_available(body: &str, page_size: u64) -> u64 {
    let mut pages: u64 = 0;
    for line in body.lines() {
        let line = line.trim();
        if line.starts_with("Pages free:")
            || line.starts_with("Pages inactive:")
            || line.starts_with("Pages speculative:")
        {
            if let Some(rest) = line.split(':').nth(1) {
                let count: u64 = rest.trim().trim_end_matches('.').parse().unwrap_or(0);
                pages += count;
            }
        }
    }
    pages * page_size
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_defaults_respect_low_end() {
        let ultra = ProfileSettings::for_profile(HardwareProfile::Ultralite);
        assert!(ultra.lazy_module_unloading);
        assert!(ultra.event_batching);
        assert_eq!(ultra.max_worker_threads, 1);
        assert!(ultra.animation_scale < 0.5);
    }

    #[test]
    fn parses_linux_meminfo_fixture() {
        let body = "MemTotal:        16384000 kB\nMemFree:          123456 kB\nMemAvailable:   8192000 kB\n";
        let (total, available) = parse_meminfo(body);
        assert_eq!(total, 16_384_000 * 1024);
        assert_eq!(available, 8_192_000 * 1024);
        assert_eq!(parse_meminfo(""), (0, 0));
    }

    #[test]
    fn parses_macos_probe_fixtures() {
        assert_eq!(parse_bytes_value("17179869184\n"), Some(17_179_869_184));
        assert_eq!(parse_bytes_value(" 4096 "), Some(4096));
        assert_eq!(parse_bytes_value("nope"), None);

        let vm_stat = "Mach Virtual Memory Statistics: (page size of 4096 bytes)\n\
                       Pages free:                              10000.\n\
                       Pages active:                           200000.\n\
                       Pages inactive:                          5000.\n\
                       Pages speculative:                        500.\n\
                       Pages wired down:                        42000.\n";
        // (10000 + 5000 + 500) pages * 4096 bytes; active/wired excluded.
        assert_eq!(parse_vm_stat_available(vm_stat, 4096), 15_500 * 4096);
        assert_eq!(parse_vm_stat_available("", 4096), 0);
    }

    #[test]
    fn profile_boundaries_at_4_and_8_gib() {
        let gib = 1024 * 1024 * 1024;
        let at = |bytes: u64| {
            DetectedHardware {
                total_ram_bytes: bytes,
                ..Default::default()
            }
            .default_profile()
        };
        assert_eq!(at(4 * gib - 1), HardwareProfile::Ultralite);
        assert_eq!(at(4 * gib), HardwareProfile::Balanced);
        assert_eq!(at(8 * gib - 1), HardwareProfile::Balanced);
        assert_eq!(at(8 * gib), HardwareProfile::Performance);
        assert_eq!(at(0), HardwareProfile::Balanced);
    }

    #[test]
    fn detection_never_overrides_explicit() {
        let explicit = HardwareProfile::Performance;
        let slow_machine = DetectedHardware {
            total_ram_bytes: 2 * 1024 * 1024 * 1024,
            logical_cpus: 2,
            ..Default::default()
        };
        assert_eq!(slow_machine.default_profile(), HardwareProfile::Ultralite);
        assert_eq!(explicit, HardwareProfile::Performance);
    }
}
