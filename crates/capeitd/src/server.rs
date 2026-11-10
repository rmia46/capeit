use futures::{SinkExt, StreamExt};
use nix::unistd::{Group, Uid};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{broadcast, RwLock};
use tokio_util::codec::Framed;
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use capeit_core::profile::ProfileSet;
use capeit_core::provider::{
    AccessMode, BatteryProvider, Capability, CapabilityKind, CpuProvider, GpuProvider,
    HardwareProvider, ThermalProvider,
};
use capeit_core::registry::ProviderRegistry;
use capeit_core::safety::{SafeCpuClock, SafeWatts};
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_hw::{
    CompositeGpuProvider, LinuxBatteryProvider, LinuxCpuProvider, LinuxThermalProvider,
};
use capeit_proto::codec::CapeitCodec;
use capeit_proto::messages::{
    ClientMessage, Command, CommandOutput, DaemonMessage, RequestEnvelope,
};

use crate::engine::{
    PowerSupplyMonitor, PowerSupplyNotifier, ProfileExecutor, ProfileStore, DEFAULT_PROFILES_PATH,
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
    pub profiles_path: PathBuf,
    pub boot_profile: Option<String>,
    pub registry: Option<Arc<ProviderRegistry>>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        let env_profiles = std::env::var("CAPEIT_PROFILES_PATH")
            .unwrap_or_else(|_| DEFAULT_PROFILES_PATH.to_string());

        Self {
            socket_path: PathBuf::from(DEFAULT_SOCKET_PATH),
            socket_permissions: 0o666,
            authorized_group: "capeit".to_string(),
            telemetry_interval: Duration::from_millis(1000),
            broadcast_capacity: 128,
            profiles_path: PathBuf::from(env_profiles),
            boot_profile: None,
            registry: None,
        }
    }
}

impl ServerConfig {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        let socket_path = socket_path.into();
        let profiles_path = if let Ok(env_path) = std::env::var("CAPEIT_PROFILES_PATH") {
            PathBuf::from(env_path)
        } else if let Some(parent) = socket_path.parent() {
            if parent.starts_with("/run/capeit") || parent == Path::new("/run") {
                PathBuf::from(DEFAULT_PROFILES_PATH)
            } else {
                parent.join("profiles.toml")
            }
        } else {
            PathBuf::from(DEFAULT_PROFILES_PATH)
        };

        Self {
            socket_path,
            profiles_path,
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

    pub fn with_profiles_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.profiles_path = path.into();
        self
    }

    pub fn with_boot_profile(mut self, profile: impl Into<String>) -> Self {
        self.boot_profile = Some(profile.into());
        self
    }

    pub fn with_registry(mut self, registry: Arc<ProviderRegistry>) -> Self {
        self.registry = Some(registry);
        self
    }
}

/// Shared state maintained across client connections.
pub struct DaemonState {
    pub active_profile: Arc<RwLock<String>>,
    pub profiles: Arc<RwLock<ProfileSet>>,
    pub latest_telemetry: Arc<RwLock<TelemetrySnapshot>>,
    pub broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
    pub alert_tx: broadcast::Sender<DaemonMessage>,
    pub authorized_group: String,
    pub profile_store: ProfileStore,
    pub executor: ProfileExecutor,
    pub registry: Arc<ProviderRegistry>,
    pub power_notifier: Arc<RwLock<Option<PowerSupplyNotifier>>>,
}

/// Core CapeIt background daemon server.
pub struct DaemonServer {
    pub config: ServerConfig,
    pub state: Arc<DaemonState>,
    pub cancellation_token: CancellationToken,
}

impl DaemonServer {
    /// Discovers and initializes native host hardware providers.
    pub fn discover_hardware_providers() -> ProviderRegistry {
        let cpu: Option<Arc<dyn CpuProvider>> = match LinuxCpuProvider::probe() {
            Ok(p) => {
                info!("Discovered CPU provider: {}", p.descriptor().name);
                Some(Arc::new(p))
            }
            Err(e) => {
                info!("No native CPU provider available: {e}");
                None
            }
        };

        let gpu: Option<Arc<dyn GpuProvider>> = match CompositeGpuProvider::probe() {
            Ok(p) => {
                info!("Discovered GPU provider");
                Some(Arc::new(p))
            }
            Err(e) => {
                info!("No compatible GPU provider available: {e}");
                None
            }
        };

        let thermal: Option<Arc<dyn ThermalProvider>> = match LinuxThermalProvider::probe() {
            Ok(p) => {
                info!("Discovered Thermal provider: {}", p.descriptor().name);
                Some(Arc::new(p))
            }
            Err(e) => {
                info!("No native Thermal provider available: {e}");
                None
            }
        };

        let battery: Option<Arc<dyn BatteryProvider>> = match LinuxBatteryProvider::probe() {
            Ok(p) => {
                info!("Discovered Battery provider: {}", p.descriptor().name);
                Some(Arc::new(p))
            }
            Err(e) => {
                info!("No native Battery provider available: {e}");
                None
            }
        };

        ProviderRegistry {
            cpu,
            gpu,
            thermal,
            battery,
        }
    }

    /// Constructs a new `DaemonServer` instance from configuration.
    pub fn new(config: ServerConfig) -> Self {
        let (broadcast_tx, _) = broadcast::channel(config.broadcast_capacity);
        let (alert_tx, _) = broadcast::channel(config.broadcast_capacity);

        let initial_profile_name = config
            .boot_profile
            .clone()
            .unwrap_or_else(|| "balanced".to_string());
        let active_profile = Arc::new(RwLock::new(initial_profile_name.clone()));
        let profiles = Arc::new(RwLock::new(ProfileSet::standard_profiles()));
        let initial_snapshot = TelemetryLoop::sample_snapshot(&initial_profile_name);
        let latest_telemetry = Arc::new(RwLock::new(initial_snapshot));

        let registry = config
            .registry
            .clone()
            .unwrap_or_else(|| Arc::new(Self::discover_hardware_providers()));
        let executor = ProfileExecutor::new(registry.clone());
        let profile_store = ProfileStore::new(config.profiles_path.clone());

        let state = Arc::new(DaemonState {
            active_profile,
            profiles,
            latest_telemetry,
            broadcast_tx,
            alert_tx,
            authorized_group: config.authorized_group.clone(),
            profile_store,
            executor,
            registry,
            power_notifier: Arc::new(RwLock::new(None)),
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

    /// Runs the daemon server listener, background telemetry sampler, and power monitor.
    pub async fn run(self) -> anyhow::Result<()> {
        Self::prepare_socket_path(&self.config.socket_path)?;

        let listener = UnixListener::bind(&self.config.socket_path)?;
        Self::secure_socket(
            &self.config.socket_path,
            self.config.socket_permissions,
            &self.config.authorized_group,
        );
        info!(
            "CapeIt daemon server listening on {:?}",
            self.config.socket_path
        );

        // 1. Load profiles from persistent store
        let profile_set = match self.state.profile_store.load_or_create() {
            Ok(ps) => {
                let mut lock = self.state.profiles.write().await;
                *lock = ps.clone();
                ps
            }
            Err(e) => {
                warn!("Failed loading profile store ({e}); using baseline profiles");
                let lock = self.state.profiles.read().await;
                lock.clone()
            }
        };

        // 2. Detect AC connection status and apply boot profile automatically
        let ac_connected = if let Some(battery) = &self.state.registry.battery {
            battery.is_ac_connected().await.unwrap_or(true)
        } else {
            true
        };

        let boot_profile_name = if let Some(ref p) = self.config.boot_profile {
            p.clone()
        } else if ac_connected {
            profile_set.default_ac_profile.clone()
        } else {
            profile_set.default_battery_profile.clone()
        };

        info!(
            "Boot profile enforcement: detected AC={}, applying profile '{}'",
            ac_connected, boot_profile_name
        );
        if let Err(e) = self
            .state
            .executor
            .apply_profile(&boot_profile_name, &profile_set)
            .await
        {
            warn!("Failed applying boot profile '{boot_profile_name}': {e}");
        } else {
            let mut active = self.state.active_profile.write().await;
            *active = boot_profile_name.clone();
        }

        // 3. Spawn periodic background telemetry sampler loop
        let telemetry_loop = TelemetryLoop::new(
            self.config.telemetry_interval,
            self.state.registry.clone(),
            self.state.broadcast_tx.clone(),
            self.state.latest_telemetry.clone(),
            self.state.active_profile.clone(),
            self.cancellation_token.clone(),
        )
        .with_profiles(self.state.profiles.clone());
        let telemetry_task = telemetry_loop.spawn();

        // 4. Spawn asynchronous Netlink uevent power supply monitor
        let (power_monitor, notifier) = PowerSupplyMonitor::new(
            self.state.executor.clone(),
            self.state.profiles.clone(),
            self.state.active_profile.clone(),
            self.state.alert_tx.clone(),
            self.cancellation_token.clone(),
        );
        {
            let mut notif_lock = self.state.power_notifier.write().await;
            *notif_lock = Some(notifier);
        }
        let monitor_task = power_monitor.spawn();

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
        let _ = monitor_task.await;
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
    debug!(
        "Peer connected: PID={}, UID={}, GID={}",
        peer.pid, peer.uid, peer.gid
    );

    let mut framed = Framed::new(stream, CapeitCodec::new());
    let mut telemetry_sub = state.broadcast_tx.subscribe();
    let mut alert_sub = state.alert_tx.subscribe();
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
            alert_msg = alert_sub.recv() => {
                match alert_msg {
                    Ok(alert) => {
                        if let Err(e) = framed.send(alert).await {
                            debug!("Failed to stream alert frame to client PID {}: {e}", peer.pid);
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(missed)) => {
                        warn!("Client PID {} lagged behind alert broadcast by {missed} frames", peer.pid);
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

/// Handles hardware operation result, permitting non-root simulation when running unprivileged in tests.
fn handle_actuation_result(res: capeit_core::error::HardwareResult<()>) -> Result<(), String> {
    match res {
        Ok(()) => Ok(()),
        Err(capeit_core::error::HardwareError::Io(ref e))
            if e.kind() == std::io::ErrorKind::PermissionDenied
                && !nix::unistd::getuid().is_root() =>
        {
            warn!("Unprivileged development mode: sysfs write skipped ({e})");
            Ok(())
        }
        Err(capeit_core::error::HardwareError::PermissionDenied(ref msg))
            if !nix::unistd::getuid().is_root() =>
        {
            warn!("Unprivileged development mode: permission denied ({msg})");
            Ok(())
        }
        Err(capeit_core::error::HardwareError::DriverError(ref msg))
            if msg.to_lowercase().contains("permission") && !nix::unistd::getuid().is_root() =>
        {
            warn!("Unprivileged development mode: driver permission denied ({msg})");
            Ok(())
        }
        Err(e) => Err(e.to_string()),
    }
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
            let mut caps = vec![
                Capability::new(
                    CapabilityKind::CpuMaxFrequency,
                    AccessMode::ReadWrite,
                    "CPU maximum clock speed limit",
                ),
                Capability::new(
                    CapabilityKind::CpuGovernor,
                    AccessMode::ReadWrite,
                    "CPU cpufreq scaling governor",
                ),
                Capability::new(
                    CapabilityKind::CpuEnergyPerformancePreference,
                    AccessMode::ReadWrite,
                    "Energy Performance Preference",
                ),
                Capability::new(
                    CapabilityKind::CpuTurboBoost,
                    AccessMode::ReadWrite,
                    "CPU turbo boost toggle",
                ),
                Capability::new(
                    CapabilityKind::CpuPackagePowerPl1,
                    AccessMode::ReadWrite,
                    "CPU package power PL1 limit",
                ),
                Capability::new(
                    CapabilityKind::CpuPackagePowerPl2,
                    AccessMode::ReadWrite,
                    "CPU package power PL2 limit",
                ),
                Capability::new(
                    CapabilityKind::CpuCoreOnlineOffline,
                    AccessMode::ReadWrite,
                    "CPU E-core toggle",
                ),
                Capability::new(
                    CapabilityKind::GpuCoreClockLock,
                    AccessMode::ReadWrite,
                    "GPU locked core clocks",
                ),
                Capability::new(
                    CapabilityKind::GpuPowerLimit,
                    AccessMode::ReadWrite,
                    "GPU total board power limit",
                ),
                Capability::new(
                    CapabilityKind::PlatformProfile,
                    AccessMode::ReadWrite,
                    "ACPI platform profile",
                ),
                Capability::new(
                    CapabilityKind::FanSpeedMonitoring,
                    AccessMode::ReadOnly,
                    "Fan speed monitoring",
                ),
                Capability::new(
                    CapabilityKind::BatteryChargeThreshold,
                    AccessMode::ReadWrite,
                    "Battery charge limit",
                ),
            ];

            if let Some(thermal) = &state.registry.thermal {
                let desc = thermal.descriptor();
                if desc
                    .capabilities
                    .iter()
                    .any(|c| c.kind == CapabilityKind::FanSpeedControl)
                {
                    caps.push(Capability::new(
                        CapabilityKind::FanSpeedControl,
                        AccessMode::ReadWrite,
                        "Hardware fan speed control",
                    ));
                }
                if desc
                    .capabilities
                    .iter()
                    .any(|c| c.kind == CapabilityKind::FanCurveControl)
                {
                    caps.push(Capability::new(
                        CapabilityKind::FanCurveControl,
                        AccessMode::ReadWrite,
                        "Generalized fan curve interpolation and management",
                    ));
                }
            }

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
            let profile = {
                let profiles = state.profiles.read().await;
                profiles.get(&name).cloned()
            };

            if let Some(p) = profile {
                match state.executor.apply_profile_transactional(&p).await {
                    Ok(()) => {
                        let mut active = state.active_profile.write().await;
                        *active = name.clone();
                        DaemonMessage::success(
                            req.request_id,
                            CommandOutput::ProfileApplied { name },
                        )
                    }
                    Err(e) => DaemonMessage::error(
                        req.request_id,
                        format!("Failed to apply profile '{name}': {e}"),
                    ),
                }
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
            if let Err(e) = state.profile_store.save(&profiles) {
                DaemonMessage::error(
                    req.request_id,
                    format!("Failed to persist profile store: {e}"),
                )
            } else {
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            }
        }
        Command::DeleteProfile { name } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let mut profiles = state.profiles.write().await;
            if profiles.remove(&name).is_some() {
                if let Err(e) = state.profile_store.save(&profiles) {
                    DaemonMessage::error(
                        req.request_id,
                        format!("Failed to persist profile store: {e}"),
                    )
                } else {
                    DaemonMessage::success(req.request_id, CommandOutput::Empty)
                }
            } else {
                DaemonMessage::error(req.request_id, format!("Profile '{name}' not found"))
            }
        }
        Command::SetCpuMaxClock { mhz } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            match SafeCpuClock::validate(mhz, 6200) {
                Ok(clock) => {
                    if let Some(cpu) = &state.registry.cpu {
                        if let Err(e) =
                            handle_actuation_result(cpu.set_max_frequency(clock.as_mhz()).await)
                        {
                            return DaemonMessage::error(
                                req.request_id,
                                format!("Failed setting CPU clock: {e}"),
                            );
                        }
                    }
                    DaemonMessage::success(req.request_id, CommandOutput::Empty)
                }
                Err(e) => {
                    DaemonMessage::error(req.request_id, format!("CPU clock validation error: {e}"))
                }
            }
        }
        Command::SetCpuGovernor { governor } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = [
                "powersave",
                "performance",
                "schedutil",
                "ondemand",
                "conservative",
            ];
            if valid.contains(&governor.as_str()) {
                if let Some(cpu) = &state.registry.cpu {
                    if let Err(e) = handle_actuation_result(cpu.set_governor(&governor).await) {
                        return DaemonMessage::error(
                            req.request_id,
                            format!("Failed setting governor: {e}"),
                        );
                    }
                }
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Unsupported governor: {governor}"))
            }
        }
        Command::SetCpuEpp { epp } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = [
                "power",
                "balance_power",
                "balance_performance",
                "performance",
                "default",
            ];
            if valid.contains(&epp.as_str()) {
                if let Some(cpu) = &state.registry.cpu {
                    if let Err(e) =
                        handle_actuation_result(cpu.set_energy_performance_preference(&epp).await)
                    {
                        return DaemonMessage::error(
                            req.request_id,
                            format!("Failed setting EPP: {e}"),
                        );
                    }
                }
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(req.request_id, format!("Unsupported EPP hint: {epp}"))
            }
        }
        Command::SetCpuTurbo { enabled } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Some(cpu) = &state.registry.cpu {
                if let Err(e) = handle_actuation_result(cpu.set_turbo_enabled(enabled).await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed setting turbo boost: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetCpuPowerLimits {
            pl1_watts,
            pl2_watts,
        } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Err(e) = SafeWatts::validate(pl1_watts) {
                return DaemonMessage::error(req.request_id, format!("PL1 validation error: {e}"));
            }
            if let Err(e) = SafeWatts::validate(pl2_watts) {
                return DaemonMessage::error(req.request_id, format!("PL2 validation error: {e}"));
            }
            if let Some(cpu) = &state.registry.cpu {
                if let Err(e) =
                    handle_actuation_result(cpu.set_power_limits_watts(pl1_watts, pl2_watts).await)
                {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed setting RAPL limits: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::ToggleECores { enable } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Some(cpu) = &state.registry.cpu {
                if let Err(e) = handle_actuation_result(cpu.set_e_cores_online(enable).await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed toggling E-cores: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetGpuLockedClocks { min_mhz, max_mhz } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if min_mhz > max_mhz {
                return DaemonMessage::error(
                    req.request_id,
                    format!("min_mhz ({min_mhz}) cannot exceed max_mhz ({max_mhz})"),
                );
            }
            if let Some(gpu) = &state.registry.gpu {
                if let Err(e) =
                    handle_actuation_result(gpu.lock_core_clocks(min_mhz, max_mhz).await)
                {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed locking GPU clocks: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::ResetGpuClocks => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Some(gpu) = &state.registry.gpu {
                if let Err(e) = handle_actuation_result(gpu.reset_clocks().await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed resetting GPU clocks: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetGpuPowerLimit { watts } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Err(e) = SafeWatts::validate(watts) {
                return DaemonMessage::error(
                    req.request_id,
                    format!("GPU power validation error: {e}"),
                );
            }
            if let Some(gpu) = &state.registry.gpu {
                if let Err(e) = handle_actuation_result(gpu.set_power_limit_watts(watts).await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed setting GPU power limit: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetPlatformProfile { profile } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let valid = [
                "quiet",
                "low-power",
                "balanced",
                "balanced-performance",
                "performance",
            ];
            if valid.contains(&profile.as_str()) {
                if let Some(thermal) = &state.registry.thermal {
                    if let Err(e) =
                        handle_actuation_result(thermal.set_platform_profile(&profile).await)
                    {
                        return DaemonMessage::error(
                            req.request_id,
                            format!("Failed setting platform profile: {e}"),
                        );
                    }
                }
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(
                    req.request_id,
                    format!("Unsupported platform profile: {profile}"),
                )
            }
        }
        Command::SetBatteryChargeThreshold { stop_pct } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if (50..=100).contains(&stop_pct) {
                if let Some(battery) = &state.registry.battery {
                    if let Err(e) =
                        handle_actuation_result(battery.set_charge_threshold(stop_pct).await)
                    {
                        return DaemonMessage::error(
                            req.request_id,
                            format!("Failed setting charge threshold: {e}"),
                        );
                    }
                }
                DaemonMessage::success(req.request_id, CommandOutput::Empty)
            } else {
                DaemonMessage::error(
                    req.request_id,
                    format!("Charge threshold must be between 50 and 100%, got {stop_pct}%"),
                )
            }
        }
        Command::GetFans => {
            if let Err(e) = peer.check_tier1_read() {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            let fans = if let Some(thermal) = &state.registry.thermal {
                thermal.get_fan_devices().await.unwrap_or_default()
            } else {
                Vec::new()
            };
            DaemonMessage::success(req.request_id, CommandOutput::Fans(fans))
        }
        Command::SetFanSpeed {
            fan_index,
            speed_pct,
        } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if speed_pct > 100 {
                return DaemonMessage::error(
                    req.request_id,
                    format!("Fan speed must be between 0 and 100%, got {speed_pct}%"),
                );
            }
            if let Some(thermal) = &state.registry.thermal {
                if let Err(e) =
                    handle_actuation_result(thermal.set_fan_speed(fan_index, speed_pct).await)
                {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed setting fan speed: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetFanAuto { fan_index } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            if let Some(thermal) = &state.registry.thermal {
                if let Err(e) = handle_actuation_result(thermal.set_fan_auto(fan_index).await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed setting fan to auto: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
        Command::SetFanCurve { curve } => {
            if let Err(e) = peer.check_tier2_mutation(&state.authorized_group) {
                return DaemonMessage::error(req.request_id, e.to_string());
            }
            for pt in &curve.points {
                if pt.speed_pct > 100 {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Fan curve point speed must be <= 100%, got {}%", pt.speed_pct),
                    );
                }
            }
            if let Some(thermal) = &state.registry.thermal {
                if let Err(e) = handle_actuation_result(thermal.set_fan_curve(&curve).await) {
                    return DaemonMessage::error(
                        req.request_id,
                        format!("Failed configuring fan curve: {e}"),
                    );
                }
            }
            DaemonMessage::success(req.request_id, CommandOutput::Empty)
        }
    }
}
