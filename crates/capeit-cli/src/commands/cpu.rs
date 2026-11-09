use clap::{Args, Subcommand};
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde_json::json;

use crate::client::CapeitClient;
use crate::error::CliError;
use capeit_core::safety::{SafeCpuClock, SafeWatts};
use capeit_proto::messages::{Command, CommandOutput};

#[derive(Subcommand, Debug, Clone)]
pub enum CpuCommand {
    /// Detailed CPU policies, governors, EPP, and limits
    Status,
    /// Clamp maximum frequency ceiling across all policies
    Frequency(CpuFrequencyArgs),
    /// Set scaling governor (e.g. powersave, performance, schedutil)
    Governor {
        /// Governor name
        governor: String,
    },
    /// Set Energy-Performance Preference (e.g. performance, balance_performance, power)
    Epp {
        /// EPP hint value
        hint: String,
    },
    /// Toggle hardware turbo / boost
    Turbo {
        /// 'on' or 'off'
        state: String,
    },
    /// Set package power limits PL1 and PL2
    Power(CpuPowerArgs),
    /// Toggle Intel Hybrid E-cores online/offline
    #[command(name = "e-cores")]
    ECores {
        /// 'on' or 'off'
        state: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct CpuFrequencyArgs {
    /// Frequency cap in MHz (800-5000)
    #[arg(long)]
    pub max: u32,
}

#[derive(Args, Debug, Clone)]
pub struct CpuPowerArgs {
    /// PL1 sustained power limit in Watts (10-150)
    #[arg(long)]
    pub pl1: u32,
    /// PL2 burst power limit in Watts (10-150)
    #[arg(long)]
    pub pl2: u32,
}

fn parse_toggle(s: &str) -> Result<bool, CliError> {
    match s.trim().to_lowercase().as_str() {
        "on" | "true" | "1" | "enable" | "enabled" => Ok(true),
        "off" | "false" | "0" | "disable" | "disabled" => Ok(false),
        _ => Err(CliError::ValidationError(format!(
            "Invalid toggle state '{s}'. Expected 'on' or 'off'."
        ))),
    }
}

pub async fn run(client: &CapeitClient, cmd: CpuCommand, json: bool) -> Result<String, CliError> {
    match cmd {
        CpuCommand::Status => cpu_status(client, json).await,
        CpuCommand::Frequency(args) => set_frequency(client, args.max, json).await,
        CpuCommand::Governor { governor } => set_governor(client, &governor, json).await,
        CpuCommand::Epp { hint } => set_epp(client, &hint, json).await,
        CpuCommand::Turbo { state } => set_turbo(client, &state, json).await,
        CpuCommand::Power(args) => set_power(client, args.pl1, args.pl2, json).await,
        CpuCommand::ECores { state } => toggle_e_cores(client, &state, json).await,
    }
}

async fn cpu_status(client: &CapeitClient, json: bool) -> Result<String, CliError> {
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
        let cpu_data = json!({
            "name": s.cpu_name,
            "usage_pct": s.cpu_usage_pct,
            "package_temp_c": s.cpu_package_temp_c,
            "package_power_w": s.cpu_package_power_w,
            "epp": s.cpu_epp,
            "turbo_enabled": s.cpu_turbo_enabled,
            "frequencies_mhz": s.cpu_frequencies_mhz,
        });
        return Ok(serde_json::to_string_pretty(&cpu_data)?);
    }

    let avg_freq = if s.cpu_frequencies_mhz.is_empty() {
        0
    } else {
        s.cpu_frequencies_mhz.iter().sum::<u32>() / s.cpu_frequencies_mhz.len() as u32
    };

    let min_freq = s.cpu_frequencies_mhz.iter().min().copied().unwrap_or(0);
    let max_freq = s.cpu_frequencies_mhz.iter().max().copied().unwrap_or(0);

    let mut table = Table::new();
    table.load_preset(UTF8_FULL).set_header(vec![
        Cell::new("CPU Metric")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
        Cell::new("Value")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
    ]);

    table.add_row(vec![
        Cell::new("Model Name"),
        Cell::new(if s.cpu_name.is_empty() {
            "Unknown CPU"
        } else {
            &s.cpu_name
        }),
    ]);
    table.add_row(vec![
        Cell::new("Package Temperature"),
        Cell::new(format!("{:.1} °C", s.cpu_package_temp_c)),
    ]);
    table.add_row(vec![
        Cell::new("Package Power"),
        Cell::new(format!("{:.1} W", s.cpu_package_power_w)),
    ]);
    table.add_row(vec![
        Cell::new("Total Usage"),
        Cell::new(format!("{:.1} %", s.cpu_usage_pct)),
    ]);
    table.add_row(vec![
        Cell::new("Energy Performance Preference"),
        Cell::new(if s.cpu_epp.is_empty() {
            "default"
        } else {
            &s.cpu_epp
        }),
    ]);
    table.add_row(vec![
        Cell::new("Turbo Boost"),
        Cell::new(if s.cpu_turbo_enabled {
            "Enabled"
        } else {
            "Disabled"
        }),
    ]);
    table.add_row(vec![
        Cell::new("Core Frequencies"),
        Cell::new(format!(
            "Avg: {avg_freq} MHz (Min: {min_freq} MHz, Max: {max_freq} MHz across {} threads)",
            s.cpu_frequencies_mhz.len()
        )),
    ]);

    Ok(table.to_string())
}

async fn set_frequency(client: &CapeitClient, mhz: u32, json: bool) -> Result<String, CliError> {
    SafeCpuClock::validate(mhz, SafeCpuClock::ABSOLUTE_MAX_MHZ)?;
    client.send_command(Command::SetCpuMaxClock { mhz }).await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "cpu_max_mhz": mhz
        }))?)
    } else {
        Ok(format!("CPU maximum frequency set to {mhz} MHz."))
    }
}

async fn set_governor(
    client: &CapeitClient,
    governor: &str,
    json: bool,
) -> Result<String, CliError> {
    client
        .send_command(Command::SetCpuGovernor {
            governor: governor.to_string(),
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "governor": governor
        }))?)
    } else {
        Ok(format!("CPU scaling governor set to '{governor}'."))
    }
}

async fn set_epp(client: &CapeitClient, hint: &str, json: bool) -> Result<String, CliError> {
    client
        .send_command(Command::SetCpuEpp {
            epp: hint.to_string(),
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "epp": hint
        }))?)
    } else {
        Ok(format!(
            "CPU Energy-Performance Preference set to '{hint}'."
        ))
    }
}

async fn set_turbo(client: &CapeitClient, state: &str, json: bool) -> Result<String, CliError> {
    let enabled = parse_toggle(state)?;
    client
        .send_command(Command::SetCpuTurbo { enabled })
        .await?;

    let state_str = if enabled { "enabled" } else { "disabled" };
    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "turbo_enabled": enabled
        }))?)
    } else {
        Ok(format!("CPU turbo boost {state_str}."))
    }
}

async fn set_power(
    client: &CapeitClient,
    pl1: u32,
    pl2: u32,
    json: bool,
) -> Result<String, CliError> {
    SafeWatts::validate(pl1)?;
    SafeWatts::validate(pl2)?;
    client
        .send_command(Command::SetCpuPowerLimits {
            pl1_watts: pl1,
            pl2_watts: pl2,
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "pl1_watts": pl1,
            "pl2_watts": pl2
        }))?)
    } else {
        Ok(format!(
            "CPU power limits configured: PL1 = {pl1}W, PL2 = {pl2}W."
        ))
    }
}

async fn toggle_e_cores(
    client: &CapeitClient,
    state: &str,
    json: bool,
) -> Result<String, CliError> {
    let enable = parse_toggle(state)?;
    client
        .send_command(Command::ToggleECores { enable })
        .await?;

    let state_str = if enable { "enabled" } else { "disabled" };
    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "e_cores_enabled": enable
        }))?)
    } else {
        Ok(format!("Intel Hybrid E-cores {state_str}."))
    }
}
