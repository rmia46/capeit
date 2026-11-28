use clap::{Args, Subcommand};
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde_json::json;

use crate::client::CapeitClient;
use crate::error::CliError;
use capeit_proto::messages::{Command, CommandOutput};

#[derive(Subcommand, Debug, Clone)]
pub enum GpuCommand {
    /// Detailed GPU clocks, power draw, temperature, and sleep state
    Status,
    /// Adjust or lock GPU core clocks
    Clock(GpuClockArgs),
    /// Set GPU total board power cap
    Power(GpuPowerArgs),
}

#[derive(Args, Debug, Clone)]
pub struct GpuClockArgs {
    /// Lock GPU core clock to a single frequency (MHz)
    #[arg(long, conflicts_with_all = ["range", "reset"])]
    pub lock: Option<u32>,

    /// Set locked frequency window [MIN, MAX] (MHz)
    #[arg(long, num_args = 2, value_names = ["MIN", "MAX"], conflicts_with_all = ["lock", "reset"])]
    pub range: Option<Vec<u32>>,

    /// Reset locked clocks and restore dynamic driver boosting
    #[arg(long, conflicts_with_all = ["lock", "range"])]
    pub reset: bool,
}

#[derive(Args, Debug, Clone)]
pub struct GpuPowerArgs {
    /// GPU board power limit in Watts
    #[arg(long)]
    pub limit: u32,
}

pub async fn run(client: &CapeitClient, cmd: GpuCommand, json: bool) -> Result<String, CliError> {
    match cmd {
        GpuCommand::Status => gpu_status(client, json).await,
        GpuCommand::Clock(args) => set_clock(client, args, json).await,
        GpuCommand::Power(args) => set_power(client, args.limit, json).await,
    }
}

async fn gpu_status(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetTelemetry).await?;
    let s = match output {
        CommandOutput::Telemetry(s) => s,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetTelemetry: {other:?}"
            )))
        }
    };

    let vram_pct = if s.vram_total_mb > 0 {
        (s.vram_used_mb as f32 / s.vram_total_mb as f32) * 100.0
    } else {
        0.0
    };

    if json {
        let gpu_data = json!({
            "name": s.gpu_name,
            "is_active": s.gpu_is_active,
            "is_suspended": s.gpu_is_suspended,
            "temp_c": s.gpu_temp_c,
            "clock_mhz": s.gpu_clock_mhz,
            "usage_pct": s.gpu_usage_pct,
            "power_w": s.gpu_power_w,
            "vram_used_mb": s.vram_used_mb,
            "vram_total_mb": s.vram_total_mb,
            "vram_used_pct": vram_pct,
        });
        return Ok(serde_json::to_string_pretty(&gpu_data)?);
    }

    let status_str = if s.gpu_is_suspended {
        "SUSPENDED (D3cold - RTD3 Power Gated)"
    } else if s.gpu_is_active {
        "ACTIVE (D0)"
    } else {
        "IDLE"
    };

    let mut table = Table::new();
    table.load_preset(UTF8_FULL).set_header(vec![
        Cell::new("GPU Metric")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
        Cell::new("Value")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
    ]);

    table.add_row(vec![
        Cell::new("Device Name"),
        Cell::new(if s.gpu_name.is_empty() {
            "Generic GPU"
        } else {
            &s.gpu_name
        }),
    ]);
    table.add_row(vec![Cell::new("Power State"), Cell::new(status_str)]);
    table.add_row(vec![
        Cell::new("Core Temperature"),
        Cell::new(format!("{:.1} °C", s.gpu_temp_c)),
    ]);
    table.add_row(vec![
        Cell::new("Core Clock"),
        Cell::new(format!("{} MHz", s.gpu_clock_mhz)),
    ]);
    table.add_row(vec![
        Cell::new("Core Utilization"),
        Cell::new(format!("{:.1} %", s.gpu_usage_pct)),
    ]);
    table.add_row(vec![
        Cell::new("Board Power Draw"),
        Cell::new(format!("{:.1} W", s.gpu_power_w)),
    ]);
    table.add_row(vec![
        Cell::new("VRAM Allocation"),
        Cell::new(format!(
            "{} MB / {} MB ({:.1} %)",
            s.vram_used_mb, s.vram_total_mb, vram_pct
        )),
    ]);

    Ok(table.to_string())
}

async fn set_clock(
    client: &CapeitClient,
    args: GpuClockArgs,
    json: bool,
) -> Result<String, CliError> {
    if let Some(mhz) = args.lock {
        client
            .send_command(Command::SetGpuLockedClocks {
                min_mhz: mhz,
                max_mhz: mhz,
            })
            .await?;

        if json {
            Ok(serde_json::to_string_pretty(&json!({
                "status": "success",
                "locked_clock_mhz": mhz
            }))?)
        } else {
            Ok(format!("GPU core clock locked to {mhz} MHz."))
        }
    } else if let Some(range) = args.range {
        if range.len() != 2 {
            return Err(CliError::ValidationError(
                "--range requires exactly two values: MIN and MAX (e.g. --range 800 1905)"
                    .to_string(),
            ));
        }
        let min_mhz = range[0];
        let max_mhz = range[1];
        if min_mhz > max_mhz {
            return Err(CliError::ValidationError(format!(
                "MIN ({min_mhz}) cannot be greater than MAX ({max_mhz})"
            )));
        }

        client
            .send_command(Command::SetGpuLockedClocks { min_mhz, max_mhz })
            .await?;

        if json {
            Ok(serde_json::to_string_pretty(&json!({
                "status": "success",
                "min_clock_mhz": min_mhz,
                "max_clock_mhz": max_mhz
            }))?)
        } else {
            Ok(format!(
                "GPU core clock range locked to {min_mhz} - {max_mhz} MHz."
            ))
        }
    } else if args.reset {
        client.send_command(Command::ResetGpuClocks).await?;

        if json {
            Ok(serde_json::to_string_pretty(&json!({
                "status": "success",
                "reset_clocks": true
            }))?)
        } else {
            Ok("GPU clocks reset to driver dynamic boosting.".to_string())
        }
    } else {
        Err(CliError::ValidationError(
            "Please specify one of: --lock <MHZ>, --range <MIN> <MAX>, or --reset".to_string(),
        ))
    }
}

async fn set_power(client: &CapeitClient, limit: u32, json: bool) -> Result<String, CliError> {
    client
        .send_command(Command::SetGpuPowerLimit { watts: limit })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "gpu_power_limit_watts": limit
        }))?)
    } else {
        Ok(format!("GPU power limit set to {limit} W."))
    }
}
