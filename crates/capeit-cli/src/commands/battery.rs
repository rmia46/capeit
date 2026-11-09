use clap::{Args, Subcommand};
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde_json::json;

use crate::client::CapeitClient;
use crate::error::CliError;
use capeit_proto::messages::{Command, CommandOutput};

#[derive(Subcommand, Debug, Clone)]
pub enum BatteryCommand {
    /// Battery health, charge rate, capacity, and cycle count
    Status,
    /// Set maximum charge ceiling threshold (e.g. 80%)
    Threshold(BatteryThresholdArgs),
}

#[derive(Args, Debug, Clone)]
pub struct BatteryThresholdArgs {
    /// Maximum charge limit percentage (50-100)
    pub percent: u8,
}

pub async fn run(
    client: &CapeitClient,
    cmd: BatteryCommand,
    json: bool,
) -> Result<String, CliError> {
    match cmd {
        BatteryCommand::Status => battery_status(client, json).await,
        BatteryCommand::Threshold(args) => set_threshold(client, args.percent, json).await,
    }
}

async fn battery_status(client: &CapeitClient, json: bool) -> Result<String, CliError> {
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
        let bat_data = json!({
            "ac_connected": s.ac_connected,
            "capacity_pct": s.battery_capacity_pct,
            "power_w": s.battery_power_w,
            "health_pct": s.battery_health_pct,
        });
        return Ok(serde_json::to_string_pretty(&bat_data)?);
    }

    let mut table = Table::new();
    table.load_preset(UTF8_FULL).set_header(vec![
        Cell::new("Battery Metric")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
        Cell::new("Status")
            .add_attribute(Attribute::Bold)
            .fg(Color::Cyan),
    ]);

    table.add_row(vec![
        Cell::new("Power Source"),
        Cell::new(if s.ac_connected {
            "AC Mains (Connected)"
        } else {
            "Battery Discharge"
        }),
    ]);
    table.add_row(vec![
        Cell::new("Current Charge"),
        Cell::new(format!("{} %", s.battery_capacity_pct)),
    ]);
    table.add_row(vec![
        Cell::new("Charge / Discharge Rate"),
        Cell::new(format!("{:.1} W", s.battery_power_w)),
    ]);
    table.add_row(vec![
        Cell::new("Battery Health"),
        Cell::new(format!("{:.1} %", s.battery_health_pct)),
    ]);

    Ok(table.to_string())
}

async fn set_threshold(client: &CapeitClient, percent: u8, json: bool) -> Result<String, CliError> {
    if !(50..=100).contains(&percent) {
        return Err(CliError::ValidationError(format!(
            "Charge threshold must be between 50% and 100%, got {percent}%"
        )));
    }

    client
        .send_command(Command::SetBatteryChargeThreshold { stop_pct: percent })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "charge_threshold_pct": percent
        }))?)
    } else {
        Ok(format!(
            "Battery charge ceiling threshold set to {percent}%."
        ))
    }
}
