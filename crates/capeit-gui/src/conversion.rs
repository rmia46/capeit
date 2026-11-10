use capeit_core::profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ThermalProfileConfig,
};

/// Human-readable formatting for system uptime in seconds.
pub fn format_uptime(secs: u64) -> String {
    let days = secs / 86400;
    let hours = (secs % 86400) / 3600;
    let mins = (secs % 3600) / 60;
    if days > 0 {
        format!("{days}d {hours}h {mins}m")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    }
}

/// Computes the arithmetic mean CPU operating frequency across all cores.
pub fn calculate_average_frequency(freqs: &[u32]) -> u32 {
    if freqs.is_empty() {
        return 0;
    }
    let sum: u64 = freqs.iter().map(|&f| f as u64).sum();
    (sum / freqs.len() as u64) as u32
}

/// Extracts primary CPU and GPU fan RPM speeds from hardware tachometer readings.
pub fn extract_fan_rpms(fan_speeds: &[(String, u32)]) -> (u32, u32) {
    let mut cpu_rpm = 0;
    let mut gpu_rpm = 0;

    for (name, rpm) in fan_speeds {
        let lower = name.to_lowercase();
        if lower.contains("cpu") && cpu_rpm == 0 {
            cpu_rpm = *rpm;
        } else if lower.contains("gpu") && gpu_rpm == 0 {
            gpu_rpm = *rpm;
        }
    }

    // Fallback: if not named explicitly CPU/GPU, assign first available tachometers
    if cpu_rpm == 0 && !fan_speeds.is_empty() {
        cpu_rpm = fan_speeds[0].1;
    }
    if gpu_rpm == 0 && fan_speeds.len() > 1 {
        gpu_rpm = fan_speeds[1].1;
    }

    (cpu_rpm, gpu_rpm)
}

/// Converts UI profile fields back into a validated CapeIt domain `PowerProfile`.
#[allow(clippy::too_many_arguments)]
pub fn build_power_profile(
    name: &str,
    description: &str,
    cpu_mhz: i32,
    gpu_mhz: i32,
    pl1_w: i32,
    pl2_w: i32,
    epp: &str,
    platform_profile: &str,
    fan_mode: &str,
) -> PowerProfile {
    let mut fan_speeds = std::collections::HashMap::new();
    let trimmed_mode = fan_mode.trim();
    if trimmed_mode.contains("50") {
        fan_speeds.insert("0".to_string(), 50);
        fan_speeds.insert("1".to_string(), 50);
    } else if trimmed_mode.contains("75") {
        fan_speeds.insert("0".to_string(), 75);
        fan_speeds.insert("1".to_string(), 75);
    } else if trimmed_mode.contains("100") || trimmed_mode.to_lowercase().contains("max") {
        fan_speeds.insert("0".to_string(), 100);
        fan_speeds.insert("1".to_string(), 100);
    }

    PowerProfile {
        name: name.to_string(),
        description: description.to_string(),
        is_system_default: false,
        cpu: CpuProfileConfig {
            max_frequency_mhz: if cpu_mhz > 0 {
                Some(cpu_mhz as u32)
            } else {
                None
            },
            governor: Some("powersave".to_string()),
            epp: if !epp.trim().is_empty() {
                Some(epp.trim().to_string())
            } else {
                None
            },
            turbo_enabled: Some(true),
            pl1_watts: if pl1_w > 0 { Some(pl1_w as u32) } else { None },
            pl2_watts: if pl2_w > 0 { Some(pl2_w as u32) } else { None },
            e_cores_enabled: Some(true),
        },
        gpu: GpuProfileConfig {
            locked_clock_mhz: if gpu_mhz > 0 {
                Some(gpu_mhz as u32)
            } else {
                None
            },
            power_limit_watts: None,
        },
        thermal: ThermalProfileConfig {
            platform_profile: if !platform_profile.trim().is_empty() {
                Some(platform_profile.trim().to_string())
            } else {
                None
            },
            fan_speeds,
            ..Default::default()
        },
    }
}
