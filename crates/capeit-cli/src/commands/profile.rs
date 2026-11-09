use clap::{Args, Subcommand};
use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use serde_json::json;

use capeit_core::profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ProfileSet, ThermalProfileConfig,
};
use capeit_core::safety::{SafeCpuClock, SafeWatts};
use capeit_proto::messages::{Command, CommandOutput};
use crate::client::CapeitClient;
use crate::error::CliError;

#[derive(Subcommand, Debug, Clone)]
pub enum ProfileCommand {
    /// List all configured profiles
    List,
    /// Apply a profile immediately
    Apply {
        /// Profile identifier (e.g. powersave, balanced, performance)
        name: String,
    },
    /// Inspect parameters of a specific profile
    Show {
        /// Profile identifier
        name: String,
    },
    /// Create or update a profile
    Create(ProfileCreateArgs),
    /// Delete a custom profile
    Delete {
        /// Profile identifier
        name: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct ProfileCreateArgs {
    /// Name of the profile
    pub name: String,

    /// Profile description
    #[arg(long, default_value = "Custom user profile")]
    pub description: String,

    /// CPU frequency ceiling in MHz (800-5000)
    #[arg(long)]
    pub cpu_max_mhz: Option<u32>,

    /// CPU cpufreq scaling governor (e.g. powersave, performance, schedutil)
    #[arg(long)]
    pub governor: Option<String>,

    /// Energy-Performance Preference hint (e.g. balance_performance, performance, power)
    #[arg(long)]
    pub epp: Option<String>,

    /// Hardware turbo boost state (on or off)
    #[arg(long)]
    pub turbo: Option<String>,

    /// CPU sustained power limit PL1 in Watts (10-150)
    #[arg(long)]
    pub pl1: Option<u32>,

    /// CPU burst power limit PL2 in Watts (10-150)
    #[arg(long)]
    pub pl2: Option<u32>,

    /// Toggle Intel hybrid E-cores (on or off)
    #[arg(long)]
    pub e_cores: Option<String>,

    /// GPU locked core frequency in MHz (200-3500)
    #[arg(long)]
    pub gpu_clock: Option<u32>,

    /// GPU total board power limit in Watts
    #[arg(long)]
    pub gpu_power_limit: Option<u32>,

    /// ACPI platform profile (e.g. quiet, balanced, performance)
    #[arg(long)]
    pub platform_profile: Option<String>,
}

fn parse_toggle(val: Option<&str>) -> Result<Option<bool>, CliError> {
    match val {
        Some(s) => {
            let s_lower = s.trim().to_lowercase();
            match s_lower.as_str() {
                "on" | "true" | "1" | "enable" | "enabled" => Ok(Some(true)),
                "off" | "false" | "0" | "disable" | "disabled" => Ok(Some(false)),
                _ => Err(CliError::ValidationError(format!(
                    "Invalid toggle value '{s}'. Expected 'on' or 'off'."
                ))),
            }
        }
        None => Ok(None),
    }
}

pub async fn run(
    client: &CapeitClient,
    cmd: ProfileCommand,
    json: bool,
) -> Result<String, CliError> {
    match cmd {
        ProfileCommand::List => list_profiles(client, json).await,
        ProfileCommand::Apply { name } => apply_profile(client, &name, json).await,
        ProfileCommand::Show { name } => show_profile(client, &name, json).await,
        ProfileCommand::Create(args) => create_profile(client, args, json).await,
        ProfileCommand::Delete { name } => delete_profile(client, &name, json).await,
    }
}

async fn list_profiles(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let profiles_output = client.send_command(Command::GetProfiles).await?;
    let profiles_set: ProfileSet = match profiles_output {
        CommandOutput::Profiles(p) => p,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetProfiles: {other:?}"
            )))
        }
    };

    let active_profile = match client.send_command(Command::GetTelemetry).await {
        Ok(CommandOutput::Telemetry(s)) => s.active_profile,
        _ => String::new(),
    };

    if json {
        return Ok(serde_json::to_string_pretty(&profiles_set)?);
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_header(vec![
            Cell::new("Profile")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Active")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Governor")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("EPP")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Turbo")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("CPU Max")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("PL1 / PL2")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("GPU Clock")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Platform")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
        ]);

    let mut names: Vec<_> = profiles_set.profiles.keys().cloned().collect();
    names.sort();

    for name in names {
        if let Some(prof) = profiles_set.profiles.get(&name) {
            let is_active = name == active_profile;
            let active_cell = if is_active {
                Cell::new("● Active").fg(Color::Green).add_attribute(Attribute::Bold)
            } else {
                Cell::new("")
            };

            let gov = prof.cpu.governor.as_deref().unwrap_or("-");
            let epp = prof.cpu.epp.as_deref().unwrap_or("-");
            let turbo = match prof.cpu.turbo_enabled {
                Some(true) => "On",
                Some(false) => "Off",
                None => "-",
            };
            let cpu_max = prof
                .cpu
                .max_frequency_mhz
                .map(|m| format!("{m} MHz"))
                .unwrap_or_else(|| "-".to_string());
            let pl = match (prof.cpu.pl1_watts, prof.cpu.pl2_watts) {
                (Some(p1), Some(p2)) => format!("{p1}W / {p2}W"),
                (Some(p1), None) => format!("{p1}W / -"),
                (None, Some(p2)) => format!("- / {p2}W"),
                (None, None) => "-".to_string(),
            };
            let gpu_clock = prof
                .gpu
                .locked_clock_mhz
                .map(|c| format!("{c} MHz"))
                .unwrap_or_else(|| "-".to_string());
            let platform = prof.thermal.platform_profile.as_deref().unwrap_or("-");

            table.add_row(vec![
                Cell::new(&name).add_attribute(Attribute::Bold),
                active_cell,
                Cell::new(gov),
                Cell::new(epp),
                Cell::new(turbo),
                Cell::new(cpu_max),
                Cell::new(pl),
                Cell::new(gpu_clock),
                Cell::new(platform),
            ]);
        }
    }

    Ok(table.to_string())
}

async fn apply_profile(client: &CapeitClient, name: &str, json: bool) -> Result<String, CliError> {
    let output = client
        .send_command(Command::ApplyProfile {
            name: name.to_string(),
        })
        .await?;

    match output {
        CommandOutput::ProfileApplied { name } => {
            if json {
                Ok(serde_json::to_string_pretty(&json!({
                    "status": "success",
                    "applied_profile": name
                }))?)
            } else {
                Ok(format!("Profile '{name}' applied successfully."))
            }
        }
        CommandOutput::Empty => {
            if json {
                Ok(serde_json::to_string_pretty(&json!({
                    "status": "success",
                    "applied_profile": name
                }))?)
            } else {
                Ok(format!("Profile '{name}' applied successfully."))
            }
        }
        other => Err(CliError::General(format!(
            "Unexpected response when applying profile: {other:?}"
        ))),
    }
}

async fn show_profile(client: &CapeitClient, name: &str, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetProfiles).await?;
    let profiles_set = match output {
        CommandOutput::Profiles(p) => p,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetProfiles: {other:?}"
            )))
        }
    };

    let profile = profiles_set.profiles.get(name).ok_or_else(|| {
        CliError::General(format!("Profile '{name}' does not exist."))
    })?;

    if json {
        return Ok(serde_json::to_string_pretty(profile)?);
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_header(vec![
            Cell::new("Parameter")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Value")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
        ]);

    table.add_row(vec![Cell::new("Profile Name"), Cell::new(&profile.name)]);
    table.add_row(vec![
        Cell::new("Description"),
        Cell::new(&profile.description),
    ]);
    table.add_row(vec![
        Cell::new("System Default"),
        Cell::new(if profile.is_system_default { "Yes" } else { "No" }),
    ]);

    table.add_row(vec![
        Cell::new("CPU Governor"),
        Cell::new(profile.cpu.governor.as_deref().unwrap_or("Unconfigured")),
    ]);
    table.add_row(vec![
        Cell::new("CPU EPP"),
        Cell::new(profile.cpu.epp.as_deref().unwrap_or("Unconfigured")),
    ]);
    table.add_row(vec![
        Cell::new("CPU Turbo Boost"),
        Cell::new(match profile.cpu.turbo_enabled {
            Some(true) => "Enabled",
            Some(false) => "Disabled",
            None => "Unconfigured",
        }),
    ]);
    table.add_row(vec![
        Cell::new("CPU Max Frequency"),
        Cell::new(
            profile
                .cpu
                .max_frequency_mhz
                .map(|m| format!("{m} MHz"))
                .unwrap_or_else(|| "Unconfigured".to_string()),
        ),
    ]);
    table.add_row(vec![
        Cell::new("CPU PL1 Limit"),
        Cell::new(
            profile
                .cpu
                .pl1_watts
                .map(|w| format!("{w} W"))
                .unwrap_or_else(|| "Unconfigured".to_string()),
        ),
    ]);
    table.add_row(vec![
        Cell::new("CPU PL2 Limit"),
        Cell::new(
            profile
                .cpu
                .pl2_watts
                .map(|w| format!("{w} W"))
                .unwrap_or_else(|| "Unconfigured".to_string()),
        ),
    ]);
    table.add_row(vec![
        Cell::new("CPU E-Cores"),
        Cell::new(match profile.cpu.e_cores_enabled {
            Some(true) => "Enabled",
            Some(false) => "Disabled",
            None => "Unconfigured",
        }),
    ]);
    table.add_row(vec![
        Cell::new("GPU Locked Clock"),
        Cell::new(
            profile
                .gpu
                .locked_clock_mhz
                .map(|c| format!("{c} MHz"))
                .unwrap_or_else(|| "Unconfigured".to_string()),
        ),
    ]);
    table.add_row(vec![
        Cell::new("GPU Power Limit"),
        Cell::new(
            profile
                .gpu
                .power_limit_watts
                .map(|w| format!("{w} W"))
                .unwrap_or_else(|| "Unconfigured".to_string()),
        ),
    ]);
    table.add_row(vec![
        Cell::new("ACPI Platform Profile"),
        Cell::new(
            profile
                .thermal
                .platform_profile
                .as_deref()
                .unwrap_or("Unconfigured"),
        ),
    ]);

    Ok(table.to_string())
}

async fn create_profile(
    client: &CapeitClient,
    args: ProfileCreateArgs,
    json: bool,
) -> Result<String, CliError> {
    if let Some(mhz) = args.cpu_max_mhz {
        SafeCpuClock::validate(mhz, SafeCpuClock::ABSOLUTE_MAX_MHZ)?;
    }
    if let Some(pl1) = args.pl1 {
        SafeWatts::validate(pl1)?;
    }
    if let Some(pl2) = args.pl2 {
        SafeWatts::validate(pl2)?;
    }

    let turbo_enabled = parse_toggle(args.turbo.as_deref())?;
    let e_cores_enabled = parse_toggle(args.e_cores.as_deref())?;

    let profile = PowerProfile {
        name: args.name.clone(),
        description: args.description,
        is_system_default: false,
        cpu: CpuProfileConfig {
            max_frequency_mhz: args.cpu_max_mhz,
            governor: args.governor,
            epp: args.epp,
            turbo_enabled,
            pl1_watts: args.pl1,
            pl2_watts: args.pl2,
            e_cores_enabled,
        },
        gpu: GpuProfileConfig {
            locked_clock_mhz: args.gpu_clock,
            power_limit_watts: args.gpu_power_limit,
        },
        thermal: ThermalProfileConfig {
            platform_profile: args.platform_profile,
        },
    };

    client.send_command(Command::SaveProfile(profile)).await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "created_profile": args.name
        }))?)
    } else {
        Ok(format!("Profile '{}' saved successfully.", args.name))
    }
}

async fn delete_profile(
    client: &CapeitClient,
    name: &str,
    json: bool,
) -> Result<String, CliError> {
    client
        .send_command(Command::DeleteProfile {
            name: name.to_string(),
        })
        .await?;

    if json {
        Ok(serde_json::to_string_pretty(&json!({
            "status": "success",
            "deleted_profile": name
        }))?)
    } else {
        Ok(format!("Profile '{name}' deleted successfully."))
    }
}
