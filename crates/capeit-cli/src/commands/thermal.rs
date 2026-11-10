use clap::Subcommand;
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde_json::json;

use crate::client::CapeitClient;
use crate::error::CliError;
use capeit_proto::messages::{Command, CommandOutput};

#[derive(Subcommand, Debug, Clone)]
pub enum ThermalCommand {
    /// Thermal zones, platform profile, and fan RPM
    Status,
    /// Set ACPI platform profile (e.g. quiet, balanced, performance)
    Profile {
        /// Platform profile identifier
        name: String,
    },
    /// List detected fans and controllability
    Fans,
    /// Set manual fan speed percentage
    FanSet {
        /// Fan device index (1-based)
        #[arg(long)]
        fan: usize,
        /// Fan speed percentage (0-100)
        #[arg(long)]
        speed: u8,
    },
    /// Restore firmware/auto control for a fan
    FanAuto {
        /// Fan device index (1-based)
        #[arg(long)]
        fan: usize,
    },
}

pub async fn run(
    client: &CapeitClient,
    cmd: ThermalCommand,
    json: bool,
) -> Result<String, CliError> {
    match cmd {
        ThermalCommand::Status => thermal_status(client, json).await,
        ThermalCommand::Profile { name } => set_platform_profile(client, &name, json).await,
        ThermalCommand::Fans => list_fans(client, json).await,
        ThermalCommand::FanSet { fan, speed } => set_fan_speed(client, fan, speed, json).await,
        ThermalCommand::FanAuto { fan } => set_fan_auto(client, fan, json).await,
    }
}

async fn thermal_status(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetTelemetry).await?;
    let s = match output {
        CommandOutput::Telemetry(s) => s,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetTelemetry: {other:?}"
            )))
        }
    };

    if json {
        let thermal_data = json!({
            "platform_profile": s.platform_profile,
            "cpu_temp_c": s.cpu_package_temp_c,
            "gpu_temp_c": s.gpu_temp_c,
            "fans": s.fan_speeds_rpm.iter().map(|(label, rpm)| {
                json!({
                    "label": label,
                    "rpm": rpm
                })
            }).collect::<Vec<_>>(),
        });
        return Ok(serde_json::to_string_pretty(&thermal_data)?);
    }

    let mut table = Table::new();
    table.load_preset(UTF8_FULL).set_header(vec![
        Cell::new("Thermal Zone / Device")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
        Cell::new("Telemetry")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
    ]);

    table.add_row(vec![
        Cell::new("ACPI Platform Profile"),
        Cell::new(if s.platform_profile.is_empty() {
            "Unknown"
        } else {
            &s.platform_profile
        }),
    ]);
    table.add_row(vec![
        Cell::new("CPU Package Sensor"),
        Cell::new(format!("{:.1} °C", s.cpu_package_temp_c)),
    ]);
    table.add_row(vec![
        Cell::new("GPU Core Sensor"),
        Cell::new(format!("{:.1} °C", s.gpu_temp_c)),
    ]);

    if s.fan_speeds_rpm.is_empty() {
        table.add_row(vec![
            Cell::new("Fans"),
            Cell::new("No tachometer RPM readings detected"),
        ]);
    } else {
        for (label, rpm) in &s.fan_speeds_rpm {
            table.add_row(vec![
                Cell::new(format!("Fan ({label})")),
                Cell::new(format!("{rpm} RPM")),
            ]);
        }
    }

    Ok(table.to_string())
}

async fn set_platform_profile(
    client: &CapeitClient,
    profile: &str,
    json: bool,
) -> Result<String, CliError> {
    client
        .send_command(Command::SetPlatformProfile {
            profile: profile.to_string(),
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "platform_profile": profile
        }))?)
    } else {
        Ok(format!("ACPI platform profile set to '{profile}'."))
    }
}

async fn list_fans(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetFans).await?;
    let fans = match output {
        CommandOutput::Fans(f) => f,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetFans: {other:?}"
            )))
        }
    };

    if json {
        return Ok(serde_json::to_string_pretty(&fans)?);
    }

    let mut table = Table::new();
    table.load_preset(UTF8_FULL).set_header(vec![
        Cell::new("Index").add_attribute(Attribute::Bold).fg(Color::Cyan),
        Cell::new("Label").add_attribute(Attribute::Bold).fg(Color::Cyan),
        Cell::new("RPM").add_attribute(Attribute::Bold).fg(Color::Cyan),
        Cell::new("Controllable").add_attribute(Attribute::Bold).fg(Color::Cyan),
        Cell::new("Speed %").add_attribute(Attribute::Bold).fg(Color::Cyan),
        Cell::new("Mode").add_attribute(Attribute::Bold).fg(Color::Cyan),
    ]);

    if fans.is_empty() {
        table.add_row(vec![
            Cell::new("-"),
            Cell::new("No cooling fans detected"),
            Cell::new("-"),
            Cell::new("-"),
            Cell::new("-"),
            Cell::new("-"),
        ]);
    } else {
        for fan in &fans {
            let speed_str = fan
                .current_speed_pct
                .map(|s| format!("{s}%"))
                .unwrap_or_else(|| "-".to_string());
            let mode_str = match fan.mode {
                capeit_core::telemetry::FanMode::Auto => "Auto".to_string(),
                capeit_core::telemetry::FanMode::Fixed(s) => format!("Fixed ({s}%)"),
                capeit_core::telemetry::FanMode::Curve => "Curve".to_string(),
            };

            table.add_row(vec![
                Cell::new(fan.index.to_string()),
                Cell::new(&fan.label),
                Cell::new(format!("{} RPM", fan.current_rpm)),
                Cell::new(if fan.is_controllable { "Yes" } else { "No" }),
                Cell::new(speed_str),
                Cell::new(mode_str),
            ]);
        }
    }

    Ok(table.to_string())
}

async fn set_fan_speed(
    client: &CapeitClient,
    fan: usize,
    speed: u8,
    json: bool,
) -> Result<String, CliError> {
    if speed > 100 {
        return Err(CliError::ValidationError(format!(
            "Fan speed must be between 0 and 100%, got {speed}%"
        )));
    }

    client
        .send_command(Command::SetFanSpeed {
            fan_index: fan,
            speed_pct: speed,
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "fan": fan,
            "speed_pct": speed
        }))?)
    } else {
        Ok(format!("Fan {fan} speed set to {speed}%."))
    }
}

async fn set_fan_auto(
    client: &CapeitClient,
    fan: usize,
    json: bool,
) -> Result<String, CliError> {
    client
        .send_command(Command::SetFanAuto { fan_index: fan })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "fan": fan,
            "mode": "auto"
        }))?)
    } else {
        Ok(format!("Fan {fan} restored to auto/firmware control."))
    }
}
