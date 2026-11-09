use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use futures::{SinkExt, StreamExt};
use nix::unistd::{Group, Uid};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, RwLock};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use capeit_core::profile::ProfileSet;
use capeit_core::provider::{AccessMode, Capability, CapabilityKind};
use capeit_core::safety::{SafeCpuClock, SafeWatts};
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_proto::codec::CapeitCodec;
use capeit_proto::messages::{
    ClientMessage, Command, CommandOutput, DaemonMessage, RequestEnvelope,
};

use crate::security::{authenticate_peer, PeerIdentity};
use crate::telemetry_loop::TelemetryLoop;

/// Primary Unix socket location managed by systemd RuntimeDirectory=capeit.
pub const DEFAULT_SOCKET_PATH: &str = "/run/capeit/capeit.sock";

/// Configuration settings for the CapeIt daemon server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub socket_path: PathBuf,
    pub socket_permissions: u32,
    pub authorized_group: String,
    pub telemetry_interval: Duration,
    pub broadcast_capacity: usize,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            socket_path: PathBuf::from(DEFAULT_SOCKET_PATH),
            socket_permissions: 0o660,
            authorized_group: "capeit".to_string(),
            telemetry_interval: Duration::from_millis(1000),
            broadcast_capacity: 128,
        }
    }
}

impl ServerConfig {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
            ..Default::default()
        }
    }

    pub fn with_telemetry_interval(mut self, interval: Duration) -> Self {
        self.telemetry_interval = interval;
        self
    }

    pub fn with_authorized_group(mut self, group: impl Into<String>) -> Self {
        self.authorized_group = group.into();
        self
    }
}

/// Shared state maintained across client connections.
pub struct DaemonState {
    pub active_profile: Arc<RwLock<String>>,
    pub profiles: Arc<RwLock<ProfileSet>>,
    pub latest_telemetry: Arc<RwLock<TelemetrySnapshot>>,
    pub broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
    pub authorized_group: String,
}

/// Core CapeIt background daemon server.
pub struct DaemonServer {
    pub config: ServerConfig,
    pub state: Arc<DaemonState>,
    pub cancellation_token: CancellationToken,
}

impl DaemonServer {
    /// Constructs a new `DaemonServer` instance from configuration.
    pub fn new(config: ServerConfig) -> Self {
        let (broadcast_tx, _) = broadcast::channel(config.broadcast_capacity);
        let active_profile = Arc::new(RwLock::new("balanced".to_string()));
        let profiles = Arc::new(RwLock::new(ProfileSet::standard_profiles()));
        let initial_snapshot = TelemetryLoop::sample_snapshot("balanced");
        let latest_telemetry = Arc::new(RwLock::new(initial_snapshot));

        let state = Arc::new(DaemonState {
            active_profile,
            profiles,
            latest_telemetry,
            broadcast_tx,
            authorized_group: config.authorized_group.clone(),
        });

        Self {
            config,
            state,
            cancellation_token: CancellationToken::new(),
        }
    }

    /// Access the server cancellation token.
    pub fn cancellation_token(&self) -> CancellationToken {
        self.cancellation_token.clone()
    }

    /// Access the shared daemon state.
    pub fn state(&self) -> Arc<DaemonState> {
        self.state.clone()
    }

    /// Configures filesystem parent directory and removes stale socket if present.
    fn prepare_socket_path(path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        if path.exists() {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }

    /// Applies socket file permissions and group ownership.
    fn secure_socket(path: &Path, permissions: u32, authorized_group: &str) {
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(permissions));

        // If running as root, attempt to chown socket to the authorized group
        if nix::unistd::getuid().is_root() {
            if let Ok(Some(group)) = Group::from_name(authorized_group) {
                let _ = nix::unistd::chown(path, Some(Uid::from_raw(0)), Some(group.gid));
            }
        }
    }

    /// Runs the daemon server listener and background telemetry sampler.
    pub async fn run(self) -> anyhow::Result<()> {
        Self::prepare_socket_path(&self.config.socket_path)?;

        let listener = UnixListener::bind(&self.config.socket_path)?;
        Self::secure_socket(&self.config.socket_path, self.config.socket_permissions, &self.config.authorized_group);
        info!("CapeIt daemon server listening on {:?}", self.config.socket_path);

        // Spawn periodic background telemetry sampler loop
        let telemetry_loop = TelemetryLoop::new(
            self.config.telemetry_interval,
            self.state.broadcast_tx.clone(),
            self.state.latest_telemetry.clone(),
            self.state.active_profile.clone(),
            self.cancellation_token.clone(),
        );
        let telemetry_task = telemetry_loop.spawn();

        let socket_cleanup_path = self.config.socket_path.clone();

        loop {
            tokio::select! {
                _ = self.cancellation_token.cancelled() => {
                    info!("Daemon server shutting down cleanly...");
                    break;
                }
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _)) => {
                            let state = self.state.clone();
                            let cancel = self.cancellation_token.clone();
                            tokio::spawn(async move {
                                if let Err(e) = handle_connection(stream, state, cancel).await {
                                    debug!("Connection finished: {e}");
                                }
                            });
                        }
                        Err(e) => {
                            error!("Error accepting Unix domain socket connection: {e}");
                        }
                    }
                }
            }
        }

        let _ = telemetry_task.await;
        let _ = std::fs::remove_file(socket_cleanup_path);
        info!("CapeIt daemon listener terminated");
        Ok(())
    }
}

/// Handles a single authenticated client connection over length-delimited framing.
async fn handle_connection(
    stream: UnixStream,
    state: Arc<DaemonState>,
    cancellation_token: CancellationToken,
) -> anyhow::Result<()> {
    let peer = match authenticate_peer(&stream) {
        Ok(p) => p,
        Err(e) => {
            warn!("Peer authentication failed: {e}");
            return Ok(());
        }
    };
    debug!("Peer connected: PID={}, UID={}, GID={}", peer.pid, peer.uid, peer.gid);

    let mut framed = Framed::new(stream, CapeitCodec::new());
    let mut telemetry_sub = state.broadcast_tx.subscribe();
    let mut is_subscribed = false;

    loop {
        tokio::select! {
            _ = cancellation_token.cancelled() => {
                break;
            }
            incoming = framed.next() => {
                match incoming {
                    Some(Ok(ClientMessage::Request(req))) => {
                        let response = handle_request(req, peer, &state, &mut is_subscribed).await;
                        if let Err(e) = framed.send(response).await {
                            debug!("Failed to write response frame to peer: {e}");
                            break;
                        }
                    }
                    Some(Err(e)) => {
                        warn!("Frame decoding error from client PID {}: {e}", peer.pid);
                        break;
                    }
                    None => {
                        debug!("Client PID {} disconnected", peer.pid);
                        break;
                    }
                }
            }
            broadcast_msg = telemetry_sub.recv(), if is_subscribed => {
                match broadcast_msg {
                    Ok(snapshot) => {
                        if let Err(e) = framed.send(DaemonMessage::TelemetryBroadcast(snapshot)).await {
                            debug!("Failed to stream telemetry broadcast to client PID {}: {e}", peer.pid);
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        warn!("Client PID {} lagged behind telemetry broadcast by {missed} frames", peer.pid);
                    }
                    Err(broadcast::error::RecvError::Closed) => {
                        break;
                    }
                }
            }
        }
    }

    Ok(())
}

/// Dispatches client commands with two-tier authorization and parameter boundary validation.
async fn handle_request(
    req: RequestEnvelope,
    peer: PeerIdentity,
    state: &DaemonState,
    is_subscribed: &mut bool,
) -> DaemonMessage {
    match req.command {
        Command::Ping => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            DaemonMessage::success(req.request_id, CommandOutput::Pong)
        }
        Command::GetCapabilities => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let caps = vec![
                Capability::new(CapabilityKind::CpuMaxFrequency, AccessMode::ReadWrite, "CPU maximum clock speed limit"),
                Capability::new(CapabilityKind::CpuGovernor, AccessMode::ReadWrite, "CPU cpufreq scaling governor"),
                Capability::new(CapabilityKind::CpuEnergyPerformancePreference, AccessMode::ReadWrite, "Energy Performance Preference"),
                Capability::new(CapabilityKind::CpuTurboBoost, AccessMode::ReadWrite, "CPU turbo boost toggle"),
                Capability::new(CapabilityKind::CpuPackagePowerPl1, AccessMode::ReadWrite, "CPU package power PL1 limit"),
                Capability::new(CapabilityKind::CpuPackagePowerPl2, AccessMode::ReadWrite, "CPU package power PL2 limit"),
                Capability::new(CapabilityKind::CpuCoreOnlineOffline, AccessMode::ReadWrite, "CPU E-core toggle"),
                Capability::new(CapabilityKind::GpuCoreClockLock, AccessMode::ReadWrite, "GPU locked core clocks"),
                Capability::new(CapabilityKind::GpuPowerLimit, AccessMode::ReadWrite, "GPU total board power limit"),
                Capability::new(CapabilityKind::PlatformProfile, AccessMode::ReadWrite, "ACPI platform profile"),
                Capability::new(CapabilityKind::FanSpeedMonitoring, AccessMode::ReadOnly, "Fan speed monitoring"),
                Capability::new(CapabilityKind::BatteryChargeThreshold, AccessMode::ReadWrite, "Battery charge limit"),
            ];
            DaemonMessage::success(req.request_id, CommandOutput::Capabilities(caps))
        }
        Command::GetTelemetry => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let snapshot = state.latest_telemetry.read().await.clone();
            DaemonMessage::success(req.request_id, CommandOutput::Telemetry(snapshot))
        }
        Command::SubscribeTelemetry { interval_ms: _ } => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            *is_subscribed = true;
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::UnsubscribeTelemetry => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            *is_subscribed = false;
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::GetProfiles => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let profiles = state.profiles.read().await.clone();
            DaemonMessage::success(req.request_id, CommandOutput::Profiles(profiles))
        }
        Command::ApplyProfile { name } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let profiles = state.profiles.read().await;
            if profiles.get(&name).is_some() {
                drop(profiles);
                let mut active = state.active_profile.write().await;
                *active = name.clone();
                DaemonMessage::success(req.request_id, CommandOutput::ProfileApplied { name })
            } else {
                DaemonMessage::error(req.request_id, format!("Profile '{name}' not found"))
            }
        }
        Command::SaveProfile(profile) => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let mut profiles = state.profiles.write().await;
            profiles.insert(profile);
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::DeleteProfile { name } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let mut profiles = state.profiles.write().await;
            if profiles.remove(&name).is_some() {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Profile '{name}' not found"))
            }
        }
        Command::SetCpuMaxClock { mhz } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            match SafeCpuClock::validate(mhz, 6200) {
                Ok(_) => DaemonMessage::success(req.request_id, CommandOutput::Empty),
                Err(e) => DaemonMessage::error(req.request_id, format!("CPU clock validation error: {e}")),
            }
        }
        Command::SetCpuGovernor { governor } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = ["powersave", "performance", "schedutil", "ondemand", "conservative"];
            if valid.contains(&governor.as_str()) {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Unsupported governor: {governor}"))
            }
        }
        Command::SetCpuEpp { epp } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = ["power", "balance_power", "balance_performance", "performance", "default"];
            if valid.contains(&epp.as_str()) {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Unsupported EPP hint: {epp}"))
            }
        }
        Command::SetCpuTurbo { enabled: _ } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetCpuPowerLimits { pl1_watts, pl2_watts } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Err(e) = SafeWatts::validate(pl1_watts) {
                return DaemonMessage::error(req.request_id, format!("PL1 validation error: {e}"));
            }
            if let Err(e) = SafeWatts::validate(pl2_watts) {
                return DaemonMessage::error(req.request_id, format!("PL2 validation error: {e}"));
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::ToggleECores { enable: _ } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetGpuLockedClocks { min_mhz, max_mhz } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if min_mhz > max_mhz {
                return DaemonMessage::error(req.request_id, format!("min_mhz ({min_mhz}) cannot exceed max_mhz ({max_mhz})"));
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::ResetGpuClocks => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetGpuPowerLimit { watts } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Err(e) = SafeWatts::validate(watts) {
                return DaemonMessage::error(req.request_id, format!("GPU power validation error: {e}"));
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetPlatformProfile { profile } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = ["quiet", "low-power", "balanced", "balanced-performance", "performance"];
            if valid.contains(&profile.as_str()) {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Unsupported platform profile: {profile}"))
            }
        }
        Command::SetBatteryChargeThreshold { stop_pct } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if (50..=100).contains(&stop_pct) {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Charge threshold must be between 50 and 100%, got {stop_pct}%"))
            }
        }
    }
}
