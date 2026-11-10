use serde::{Deserialize, Serialize};

/// Discrete sensor temperature reading from hwmon or thermal_zone.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SensorReading {
    pub label: String,
    pub temp_c: f32,
    pub is_critical: bool,
}

impl SensorReading {
    pub fn new(label: impl Into<String>, temp_c: f32, is_critical: bool) -> Self {
        Self {
            label: label.into(),
            temp_c,
            is_critical,
        }
    }
}

/// Information on ACPI platform profile states.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct PlatformProfileInfo {
    pub current: String,
    pub available: Vec<String>,
    pub supported: bool,
}

/// Hardware fan device telemetry.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct FanDevice {
    pub index: usize,
    pub label: String,
    pub current_rpm: u32,
    pub is_controllable: bool,
}

/// Telemetry metrics for discrete or integrated GPU.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct GpuTelemetry {
    pub vendor: String,
    pub name: String,
    pub is_active: bool,
    pub is_suspended: bool,
    pub core_temp_c: f32,
    pub clock_mhz: u32,
    pub usage_pct: f32,
    pub power_w: f32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
}

/// Telemetry metrics for laptop battery and charging status.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct BatteryTelemetry {
    pub present: bool,
    pub status: String,
    pub capacity_pct: u8,
    pub power_w: f32,
    pub health_pct: f32,
    pub cycle_count: u32,
    pub charge_threshold_end: Option<u8>,
    pub supports_charge_control: bool,
}

/// Comprehensive point-in-time system telemetry snapshot broadcasted over IPC.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct TelemetrySnapshot {
    pub timestamp_epoch_ms: u64,
    pub uptime_secs: u64,
    pub ac_connected: bool,
    pub active_profile: String,
    pub is_throttled: bool,

    // CPU Metrics
    pub cpu_name: String,
    pub cpu_usage_pct: f32,
    pub cpu_package_temp_c: f32,
    pub cpu_package_power_w: f32,
    pub cpu_frequencies_mhz: Vec<u32>,
    pub cpu_epp: String,
    pub cpu_turbo_enabled: bool,

    // GPU Metrics
    pub gpu_name: String,
    pub gpu_is_active: bool,
    pub gpu_is_suspended: bool,
    pub gpu_temp_c: f32,
    pub gpu_clock_mhz: u32,
    pub gpu_usage_pct: f32,
    pub gpu_power_w: f32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,

    // System Memory
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,

    // Fans & Platform
    pub platform_profile: String,
    pub fan_speeds_rpm: Vec<(String, u32)>,

    // Battery
    pub battery_capacity_pct: u8,
    pub battery_power_w: f32,
    pub battery_health_pct: f32,
    pub battery_cycle_count: u32,
    pub battery_charge_threshold: Option<u8>,
}
