use std::path::PathBuf;
use clap::{Parser, Subcommand};

pub mod client;
pub mod commands;
pub mod error;

pub use client::CapeitClient;
pub use error::CliError;

#[derive(Parser, Debug, Clone)]
#[command(
    name = "capeit",
    about = "CapeIt Linux hardware & thermal management suite",
    version,
    author
)]
pub struct Cli {
    /// Socket path to capeitd daemon (defaults to /run/capeit/capeit.sock)
    #[arg(
        global = true,
        long,
        env = "CAPEIT_SOCKET_PATH",
        default_value = "/run/capeit/capeit.sock"
    )]
    pub socket_path: PathBuf,

    /// Format output as machine-readable JSON
    #[arg(global = true, long)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Subcommand, Debug, Clone)]
pub enum Commands {
    /// Live system snapshot (CPU, GPU, thermal, battery)
    Status,

    /// Real-time terminal dashboard subscribing to live telemetry stream
    Monitor {
        /// Polling / broadcast interval in milliseconds
        #[arg(long, default_value = "1000")]
        interval_ms: u32,

        /// Number of updates to stream before exiting
        #[arg(long)]
        count: Option<usize>,
    },

    /// Physical hardware detection & DMI specifications
    Hardware,

    /// Verified capability matrix (Read-Write vs Read-Only vs Unsupported)
    Capabilities,

    /// Manage operating power and thermal profiles
    #[command(subcommand)]
    Profile(commands::profile::ProfileCommand),

    /// CPU frequency limits, governors, EPP, turbo, and power caps
    #[command(subcommand)]
    Cpu(commands::cpu::CpuCommand),

    /// GPU clocks, power limits, and RTD3 sleep state
    #[command(subcommand)]
    Gpu(commands::gpu::GpuCommand),

    /// Thermal zones, platform profile, and fan speeds
    #[command(subcommand)]
    Thermal(commands::thermal::ThermalCommand),

    /// Battery health, charge rate, and charge threshold limits
    #[command(subcommand)]
    Battery(commands::battery::BatteryCommand),

    /// Inspect systemd service conflicts, socket accessibility, and sysfs health
    Doctor,
}

pub async fn execute(cli: Cli) -> Result<String, CliError> {
    let client = CapeitClient::new(&cli.socket_path);
    let json = cli.json;

    match cli.command {
        Commands::Status => commands::status::run(&client, json).await,
        Commands::Monitor { interval_ms, count } => {
            commands::monitor::run(&client, interval_ms, count, json).await
        }
        Commands::Hardware => commands::hardware::run(&client, json).await,
        Commands::Capabilities => commands::capabilities::run(&client, json).await,
        Commands::Profile(cmd) => commands::profile::run(&client, cmd, json).await,
        Commands::Cpu(cmd) => commands::cpu::run(&client, cmd, json).await,
        Commands::Gpu(cmd) => commands::gpu::run(&client, cmd, json).await,
        Commands::Thermal(cmd) => commands::thermal::run(&client, cmd, json).await,
        Commands::Battery(cmd) => commands::battery::run(&client, cmd, json).await,
        Commands::Doctor => commands::doctor::run(&client, json).await,
    }
}
