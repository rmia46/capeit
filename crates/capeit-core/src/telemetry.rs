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

/// Single control point on a temperature-to-speed fan curve.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CurvePoint {
    pub temp_c: f32,
    pub speed_pct: u8,
}

impl CurvePoint {
    pub fn new(temp_c: f32, speed_pct: u8) -> Self {
        Self { temp_c, speed_pct }
    }
}

/// Dynamic temperature-driven fan curve definition.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FanCurve {
    pub fan_id: String,
    pub sensor_source: String, // e.g. "cpu_package", "gpu_core", "max"
    pub points: Vec<CurvePoint>,
    pub hysteresis_c: f32,
}

impl FanCurve {
    pub fn new(
        fan_id: impl Into<String>,
        sensor_source: impl Into<String>,
        points: Vec<CurvePoint>,
        hysteresis_c: f32,
    ) -> Self {
        Self {
            fan_id: fan_id.into(),
            sensor_source: sensor_source.into(),
            points,
            hysteresis_c,
        }
    }

    /// Piecewise linear interpolation of fan speed % for a given temperature.
    pub fn interpolate_speed(&self, temp_c: f32) -> u8 {
        if self.points.is_empty() {
            return 0;
        }
        let mut sorted = self.points.clone();
        sorted.sort_by(|a, b| a.temp_c.partial_cmp(&b.temp_c).unwrap_or(std::cmp::Ordering::Equal));

        if temp_c <= sorted[0].temp_c {
            return sorted[0].speed_pct.min(100);
        }
        if temp_c >= sorted[sorted.len() - 1].temp_c {
            return sorted[sorted.len() - 1].speed_pct.min(100);
        }

        for i in 0..(sorted.len() - 1) {
            let p1 = &sorted[i];
            let p2 = &sorted[i + 1];
            if temp_c >= p1.temp_c && temp_c <= p2.temp_c {
                let range = p2.temp_c - p1.temp_c;
                if range <= 0.001 {
                    return p1.speed_pct.min(100);
                }
                let ratio = (temp_c - p1.temp_c) / range;
                let speed = p1.speed_pct as f32 + ratio * (p2.speed_pct as f32 - p1.speed_pct as f32);
                return (speed.round() as u8).min(100);
            }
        }

        sorted[0].speed_pct.min(100)
    }

    /// Validates the fan curve constraints:
    /// - Temperature values within supported sensor range (30°C - 100°C).
    /// - Fan speed within 0% - 100%.
    /// - Temperature points strictly increasing.
    /// - Curves must contain >= 2 points.
    pub fn validate(&self) -> Result<(), String> {
        Self::validate_points(&self.points)
    }

    /// Validates a list of curve points against fan curve constraints.
    pub fn validate_points(points: &[CurvePoint]) -> Result<(), String> {
        if points.len() < 2 {
            return Err("Fan curve must contain at least 2 control points.".to_string());
        }
        if points.len() > 10 {
            return Err("Fan curve cannot contain more than 10 control points.".to_string());
        }

        for (idx, pt) in points.iter().enumerate() {
            if pt.temp_c < 30.0 || pt.temp_c > 100.0 {
                return Err(format!(
                    "Point {} temperature ({:.1}°C) must be within sensor range 30°C - 100°C.",
                    idx + 1,
                    pt.temp_c
                ));
            }
            if pt.speed_pct > 100 {
                return Err(format!(
                    "Point {} fan speed ({}%) must be between 0% and 100%.",
                    idx + 1,
                    pt.speed_pct
                ));
            }
        }

        for i in 0..(points.len() - 1) {
            let p1 = &points[i];
            let p2 = &points[i + 1];
            if p2.temp_c <= p1.temp_c {
                return Err(format!(
                    "Curve temperatures must be strictly increasing: point {} ({:.1}°C) <= point {} ({:.1}°C).",
                    i + 2,
                    p2.temp_c,
                    i + 1,
                    p1.temp_c
                ));
            }
        }

        Ok(())
    }
}

/// Hardware fan operating mode.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum FanMode {
    #[default]
    Auto,
    Fixed(u8),
    Curve,
}

/// Hardware fan device telemetry.
#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct FanDevice {
    pub index: usize,
    pub label: String,
    pub current_rpm: u32,
    pub is_controllable: bool,
    #[serde(default)]
    pub pwm_path: Option<String>,
    #[serde(default)]
    pub pwm_enable_path: Option<String>,
    #[serde(default)]
    pub current_speed_pct: Option<u8>,
    #[serde(default)]
    pub mode: FanMode,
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
    #[serde(default)]
    pub available_platform_profiles: Vec<String>,
    pub fan_speeds_rpm: Vec<(String, u32)>,

    // Battery
    pub battery_capacity_pct: u8,
    pub battery_power_w: f32,
    pub battery_health_pct: f32,
    pub battery_cycle_count: u32,
    pub battery_charge_threshold: Option<u8>,
}
