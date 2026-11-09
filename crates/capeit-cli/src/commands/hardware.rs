use std::fs;
use std::path::Path;
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde::{Deserialize, Serialize};

use capeit_proto::messages::{Command, CommandOutput};
use crate::client::CapeitClient;
use crate::error::CliError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareReport {
    pub system_vendor: String,
    pub product_name: String,
    pub product_version: String,
    pub bios_version: String,
    pub cpu_model: String,
    pub cpu_threads: usize,
    pub gpu_model: String,
    pub gpu_vendor: String,
    pub ram_total_gb: f32,
    pub battery_present: bool,
}

fn read_dmi_field(field: &str) -> String {
    let path = Path::new("/sys/class/dmi/id").join(field);
    fs::read_to_string(path)
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "Unknown".to_string())
}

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

    let report = HardwareReport {
        system_vendor: read_dmi_field("sys_vendor"),
        product_name: read_dmi_field("product_name"),
        product_version: read_dmi_field("product_version"),
        bios_version: read_dmi_field("bios_version"),
        cpu_model: if snapshot.cpu_name.is_empty() {
            "Unknown CPU".to_string()
        } else {
            snapshot.cpu_name.clone()
        },
        cpu_threads: snapshot.cpu_frequencies_mhz.len(),
        gpu_model: if snapshot.gpu_name.is_empty() {
            "Unknown GPU".to_string()
        } else {
            snapshot.gpu_name.clone()
        },
        gpu_vendor: "Detected".to_string(),
        ram_total_gb: snapshot.ram_total_gb,
        battery_present: snapshot.battery_capacity_pct > 0 || snapshot.battery_health_pct > 0.0,
    };

    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_header(vec![
            Cell::new("Subsystem")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Component / Property")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Specification")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
        ]);

    table.add_row(vec![
        Cell::new("System (DMI)"),
        Cell::new("Manufacturer"),
        Cell::new(&report.system_vendor),
    ]);
    table.add_row(vec![
        Cell::new("System (DMI)"),
        Cell::new("Product Model"),
        Cell::new(&report.product_name),
    ]);
    table.add_row(vec![
        Cell::new("System (DMI)"),
        Cell::new("BIOS Version"),
        Cell::new(&report.bios_version),
    ]);
    table.add_row(vec![
        Cell::new("Processor"),
        Cell::new("CPU Model"),
        Cell::new(&report.cpu_model),
    ]);
    table.add_row(vec![
        Cell::new("Processor"),
        Cell::new("Logical Threads"),
        Cell::new(report.cpu_threads.to_string()),
    ]);
    table.add_row(vec![
        Cell::new("Graphics"),
        Cell::new("GPU Adapter"),
        Cell::new(&report.gpu_model),
    ]);
    table.add_row(vec![
        Cell::new("Memory"),
        Cell::new("Total RAM"),
        Cell::new(format!("{:.1} GB", report.ram_total_gb)),
    ]);
    table.add_row(vec![
        Cell::new("Power"),
        Cell::new("Battery Present"),
        Cell::new(if report.battery_present { "Yes" } else { "No" }),
    ]);

    Ok(table.to_string())
}
