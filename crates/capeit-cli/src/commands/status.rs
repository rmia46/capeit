use crate::client::CapeitClient;
use crate::error::CliError;
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_proto::messages::{Command, CommandOutput};

pub async fn run(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetTelemetry).await?;

    let snapshot = match output {
        CommandOutput::Telemetry(s) => s,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetTelemetry: {other:?}"
            )))
        }
    };

    if json {
        return Ok(serde_json::to_string_pretty(&snapshot)?);
    }

    Ok(format_status_snapshot(&snapshot))
}

pub fn format_status_snapshot(s: &TelemetrySnapshot) -> String {
    let power_status = if s.ac_connected {
        "AC POWER CONNECTED"
    } else {
        "ON BATTERY POWER"
    };

    let health_status = if s.is_throttled {
        "THROTTLED"
    } else {
        "OPTIMAL"
    };

    let turbo_str = if s.cpu_turbo_enabled {
        "Enabled"
    } else {
        "Disabled"
    };

    let avg_freq = if s.cpu_frequencies_mhz.is_empty() {
        0
    } else {
        s.cpu_frequencies_mhz.iter().sum::<u32>() / s.cpu_frequencies_mhz.len() as u32
    };

    let gpu_state = if s.gpu_is_suspended {
        "SUSPENDED (D3cold)"
    } else if s.gpu_is_active {
        "ACTIVE"
    } else {
        "IDLE"
    };

    let vram_pct = if s.vram_total_mb > 0 {
        (s.vram_used_mb as f32 / s.vram_total_mb as f32) * 100.0
    } else {
        0.0
    };

    let mut fans_str = String::new();
    if s.fan_speeds_rpm.is_empty() {
        fans_str.push_str("  No fan sensors detected");
    } else {
        for (label, rpm) in &s.fan_speeds_rpm {
            fans_str.push_str(&format!("  {label}: {rpm} RPM\n"));
        }
        if fans_str.ends_with('\n') {
            fans_str.pop();
        }
    }

    format!(
        r#"CAPEIT HARDWARE STATUS [{power_status}]
Active Profile: {active_prof} | Platform Mode: {plat_prof} | System Health: {health_status}

CPU: {cpu_name}
  Package Power: {cpu_pwr:.1} W
  Temperature:   {cpu_temp:.1}°C | Usage: {cpu_usage:.1}%
  EPP Bias:      {cpu_epp} | Turbo: {turbo_str}
  Avg Frequency: {avg_freq} MHz ({core_count} threads active)

GPU: {gpu_name} [{gpu_state}]
  Power Draw:    {gpu_pwr:.1} W
  Temperature:   {gpu_temp:.1}°C | Core Clock: {gpu_clock} MHz
  VRAM Usage:    {vram_used} MB / {vram_total} MB ({vram_pct:.1}%)

THERMAL & ACOUSTICS:
{fans_str}

BATTERY:
  Charge Level:  {bat_cap}%
  Power Draw:    {bat_pwr:.1} W
  Health:        {bat_health:.1}%"#,
        power_status = power_status,
        active_prof = if s.active_profile.is_empty() {
            "default"
        } else {
            &s.active_profile
        },
        plat_prof = if s.platform_profile.is_empty() {
            "unknown"
        } else {
            &s.platform_profile
        },
        health_status = health_status,
        cpu_name = if s.cpu_name.is_empty() {
            "Unknown CPU"
        } else {
            &s.cpu_name
        },
        cpu_pwr = s.cpu_package_power_w,
        cpu_temp = s.cpu_package_temp_c,
        cpu_usage = s.cpu_usage_pct,
        cpu_epp = if s.cpu_epp.is_empty() {
            "default"
        } else {
            &s.cpu_epp
        },
        turbo_str = turbo_str,
        avg_freq = avg_freq,
        core_count = s.cpu_frequencies_mhz.len(),
        gpu_name = if s.gpu_name.is_empty() {
            "Generic GPU"
        } else {
            &s.gpu_name
        },
        gpu_state = gpu_state,
        gpu_pwr = s.gpu_power_w,
        gpu_temp = s.gpu_temp_c,
        gpu_clock = s.gpu_clock_mhz,
        vram_used = s.vram_used_mb,
        vram_total = s.vram_total_mb,
        vram_pct = vram_pct,
        fans_str = fans_str,
        bat_cap = s.battery_capacity_pct,
        bat_pwr = s.battery_power_w,
        bat_health = s.battery_health_pct,
    )
}
