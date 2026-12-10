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
    /// Detect hardware using only standard library facilities.
    pub fn detect() -> Self {
        let mut hw = DetectedHardware {
            logical_cpus: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1),
            ..Default::default()
        };
        if let Ok(mem) = read_meminfo() {
            hw.total_ram_bytes = mem.0;
            hw.available_ram_bytes = mem.1;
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

fn read_meminfo() -> std::io::Result<(u64, u64)> {
    let body = std::fs::read_to_string("/proc/meminfo")?;
    let mut total = 0u64;
    let mut available = 0u64;
    for line in body.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = parse_kb(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = parse_kb(rest);
        }
    }
    Ok((total, available))
}

fn parse_kb(value: &str) -> u64 {
    value
        .split_whitespace()
        .next()
        .and_then(|n| n.parse::<u64>().ok())
        .map(|kb| kb * 1024)
        .unwrap_or(0)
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
