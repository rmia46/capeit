use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::net::UnixStream;
use tokio::sync::{mpsc, Notify};
use tokio_util::codec::Framed;

use capeit_core::profile::ProfileSet;
use capeit_core::provider::Capability;
use capeit_core::telemetry::{FanDevice, TelemetrySnapshot};
use capeit_proto::codec::CapeitClientCodec;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};

use crate::conversion::{calculate_average_frequency, extract_fan_rpms, format_uptime};
use crate::AppWindow;

pub const DEFAULT_SOCKET_PATH: &str = "/run/capeit/capeit.sock";

/// Resolves the socket path, respecting `CAPEIT_SOCKET_PATH` if configured in the environment.
pub fn get_socket_path() -> PathBuf {
    std::env::var("CAPEIT_SOCKET_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_SOCKET_PATH))
}

/// Connects to the daemon socket and returns a length-delimited framed stream.
pub async fn connect_daemon(socket_path: &Path) -> Result<Framed<UnixStream, CapeitClientCodec>> {
    let stream = UnixStream::connect(socket_path).await.with_context(|| {
        format!(
            "Failed to connect to daemon socket at {}",
            socket_path.display()
        )
    })?;
    Ok(Framed::new(stream, CapeitClientCodec::new()))
}

/// Fetches hardware capabilities from the daemon over an existing framed connection.
pub async fn fetch_capabilities(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
) -> Result<Vec<Capability>> {
    client
        .send(ClientMessage::request(req_id, Command::GetCapabilities))
        .await
        .context("Failed to send GetCapabilities request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response {
            result: Ok(CommandOutput::Capabilities(caps)),
            ..
        })) => Ok(caps),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Daemon error: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to GetCapabilities: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while awaiting capabilities"),
    }
}

/// Fetches profile set from the daemon over an existing framed connection.
pub async fn fetch_profiles(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
) -> Result<ProfileSet> {
    client
        .send(ClientMessage::request(req_id, Command::GetProfiles))
        .await
        .context("Failed to send GetProfiles request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response {
            result: Ok(CommandOutput::Profiles(profiles)),
            ..
        })) => Ok(profiles),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Daemon error: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to GetProfiles: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while awaiting profiles"),
    }
}

/// Fetches detected cooling fans from the daemon over an existing framed connection.
pub async fn fetch_fans(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
) -> Result<Vec<FanDevice>> {
    client
        .send(ClientMessage::request(req_id, Command::GetFans))
        .await
        .context("Failed to send GetFans request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response {
            result: Ok(CommandOutput::Fans(fans)),
            ..
        })) => Ok(fans),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Daemon error: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to GetFans: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while awaiting fans"),
    }
}

/// Sends `SubscribeTelemetry` command to start receiving streaming snapshots.
pub async fn subscribe_telemetry(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
    interval_ms: u32,
) -> Result<()> {
    client
        .send(ClientMessage::request(
            req_id,
            Command::SubscribeTelemetry { interval_ms },
        ))
        .await
        .context("Failed to send SubscribeTelemetry request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response { result: Ok(_), .. })) => Ok(()),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Subscription rejected: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to subscription: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while subscribing to telemetry"),
    }
}

/// Bitflags representing changed telemetry fields to minimize UI repaints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TelemetryDiff {
    pub cpu_name: bool,
    pub cpu_usage: bool,
    pub cpu_temp: bool,
    pub cpu_power: bool,
    pub cpu_clock: bool,
    pub cpu_epp: bool,
    pub gpu_name: bool,
    pub gpu_suspended: bool,
    pub gpu_temp: bool,
    pub gpu_clock: bool,
    pub gpu_usage: bool,
    pub gpu_power: bool,
    pub vram_used: bool,
    pub vram_total: bool,
    pub fan_cpu: bool,
    pub fan_gpu: bool,
    pub ram_used: bool,
    pub ram_total: bool,
    pub uptime: bool,
    pub ac_connected: bool,
    pub active_profile: bool,
    pub platform_profile: bool,
    pub is_throttled: bool,
    pub battery_capacity: bool,
    pub battery_health: bool,
    pub battery_power: bool,
    pub battery_cycle_count: bool,
    pub battery_charge_threshold: bool,
}

impl TelemetryDiff {
    pub fn has_changes(&self) -> bool {
        self.cpu_name
            || self.cpu_usage
            || self.cpu_temp
            || self.cpu_power
            || self.cpu_clock
            || self.cpu_epp
            || self.gpu_name
            || self.gpu_suspended
            || self.gpu_temp
            || self.gpu_clock
            || self.gpu_usage
            || self.gpu_power
            || self.vram_used
            || self.vram_total
            || self.fan_cpu
            || self.fan_gpu
            || self.ram_used
            || self.ram_total
            || self.uptime
            || self.ac_connected
            || self.active_profile
            || self.platform_profile
            || self.is_throttled
            || self.battery_capacity
            || self.battery_health
            || self.battery_power
            || self.battery_cycle_count
            || self.battery_charge_threshold
    }
}

/// Client-side telemetry cache that diffs incoming telemetry frames against the last snapshot.
#[derive(Debug, Default)]
pub struct TelemetryCache {
    last: Option<TelemetrySnapshot>,
    cached_avg_freq: i32,
    cached_fan_cpu: i32,
    cached_fan_gpu: i32,
    cached_uptime_str: String,
}

impl TelemetryCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Compares `new_snap` with the cached snapshot and returns the field differences.
    pub fn diff(&self, new_snap: &TelemetrySnapshot) -> TelemetryDiff {
        self.diff_with_derived(new_snap).0
    }

    /// Compares `new_snap` with the cached snapshot and returns the diff alongside derived values
    /// so callers can avoid recomputing `calculate_average_frequency`, `extract_fan_rpms`, and `format_uptime`.
    pub fn diff_with_derived(
        &self,
        new_snap: &TelemetrySnapshot,
    ) -> (TelemetryDiff, i32, i32, i32, Option<String>) {
        let new_avg_freq = calculate_average_frequency(&new_snap.cpu_frequencies_mhz) as i32;
        let (new_fan_cpu, new_fan_gpu) = extract_fan_rpms(&new_snap.fan_speeds_rpm);

        let Some(prev) = &self.last else {
            // First snapshot: everything changed
            let uptime_str = format_uptime(new_snap.uptime_secs);
            let diff = TelemetryDiff {
                cpu_name: true,
                cpu_usage: true,
                cpu_temp: true,
                cpu_power: true,
                cpu_clock: true,
                cpu_epp: true,
                gpu_name: true,
                gpu_suspended: true,
                gpu_temp: true,
                gpu_clock: true,
                gpu_usage: true,
                gpu_power: true,
                vram_used: true,
                vram_total: true,
                fan_cpu: true,
                fan_gpu: true,
                ram_used: true,
                ram_total: true,
                uptime: true,
                ac_connected: true,
                active_profile: true,
                platform_profile: true,
                is_throttled: true,
                battery_capacity: true,
                battery_health: true,
                battery_power: true,
                battery_cycle_count: true,
                battery_charge_threshold: true,
            };
            return (
                diff,
                new_avg_freq,
                new_fan_cpu as i32,
                new_fan_gpu as i32,
                Some(uptime_str),
            );
        };

        let (uptime_changed, new_uptime_opt) = if prev.uptime_secs != new_snap.uptime_secs {
            let formatted = format_uptime(new_snap.uptime_secs);
            let changed = self.cached_uptime_str != formatted;
            (changed, Some(formatted))
        } else {
            (false, None)
        };

        let diff = TelemetryDiff {
            cpu_name: prev.cpu_name != new_snap.cpu_name,
            cpu_usage: (prev.cpu_usage_pct - new_snap.cpu_usage_pct).abs() > 0.1,
            cpu_temp: (prev.cpu_package_temp_c - new_snap.cpu_package_temp_c).abs() > 0.1,
            cpu_power: (prev.cpu_package_power_w - new_snap.cpu_package_power_w).abs() > 0.05,
            cpu_clock: self.cached_avg_freq != new_avg_freq,
            cpu_epp: prev.cpu_epp != new_snap.cpu_epp,
            gpu_name: prev.gpu_name != new_snap.gpu_name,
            gpu_suspended: prev.gpu_is_suspended != new_snap.gpu_is_suspended,
            gpu_temp: (prev.gpu_temp_c - new_snap.gpu_temp_c).abs() > 0.1,
            gpu_clock: prev.gpu_clock_mhz != new_snap.gpu_clock_mhz,
            gpu_usage: (prev.gpu_usage_pct - new_snap.gpu_usage_pct).abs() > 0.1,
            gpu_power: (prev.gpu_power_w - new_snap.gpu_power_w).abs() > 0.05,
            vram_used: prev.vram_used_mb != new_snap.vram_used_mb,
            vram_total: prev.vram_total_mb != new_snap.vram_total_mb,
            fan_cpu: self.cached_fan_cpu != new_fan_cpu as i32,
            fan_gpu: self.cached_fan_gpu != new_fan_gpu as i32,
            ram_used: (prev.ram_used_gb - new_snap.ram_used_gb).abs() > 0.05,
            ram_total: (prev.ram_total_gb - new_snap.ram_total_gb).abs() > 0.05,
            uptime: uptime_changed,
            ac_connected: prev.ac_connected != new_snap.ac_connected,
            active_profile: prev.active_profile != new_snap.active_profile,
            platform_profile: prev.platform_profile != new_snap.platform_profile,
            is_throttled: prev.is_throttled != new_snap.is_throttled,
            battery_capacity: prev.battery_capacity_pct != new_snap.battery_capacity_pct,
            battery_health: (prev.battery_health_pct - new_snap.battery_health_pct).abs() > 0.1,
            battery_power: (prev.battery_power_w - new_snap.battery_power_w).abs() > 0.05,
            battery_cycle_count: prev.battery_cycle_count != new_snap.battery_cycle_count,
            battery_charge_threshold: prev.battery_charge_threshold
                != new_snap.battery_charge_threshold,
        };

        (
            diff,
            new_avg_freq,
            new_fan_cpu as i32,
            new_fan_gpu as i32,
            new_uptime_opt,
        )
    }

    /// Returns the most recently cached formatted uptime string.
    pub fn cached_uptime_str(&self) -> &str {
        &self.cached_uptime_str
    }

    /// Records `new_snap` as the latest cached snapshot and updates internal caches.
    pub fn update(&mut self, new_snap: &TelemetrySnapshot) {
        let avg_freq = calculate_average_frequency(&new_snap.cpu_frequencies_mhz) as i32;
        let (cpu_fan, gpu_fan) = extract_fan_rpms(&new_snap.fan_speeds_rpm);
        let uptime_opt = if self.last.as_ref().map(|p| p.uptime_secs) != Some(new_snap.uptime_secs)
        {
            Some(format_uptime(new_snap.uptime_secs))
        } else {
            None
        };
        self.update_with_derived(
            new_snap.clone(),
            avg_freq,
            cpu_fan as i32,
            gpu_fan as i32,
            uptime_opt,
        );
    }

    /// Records `new_snap` by value along with precomputed derived values to avoid redundant work.
    pub fn update_with_derived(
        &mut self,
        new_snap: TelemetrySnapshot,
        avg_freq: i32,
        fan_cpu: i32,
        fan_gpu: i32,
        uptime_str: Option<String>,
    ) {
        self.cached_avg_freq = avg_freq;
        self.cached_fan_cpu = fan_cpu;
        self.cached_fan_gpu = fan_gpu;
        if let Some(uptime) = uptime_str {
            self.cached_uptime_str = uptime;
        }
        self.last = Some(new_snap);
    }

    /// Updates cache and applies only changed fields to the Slint AppWindow instance.
    pub fn apply_diff(&mut self, ui: &AppWindow, new_snap: &TelemetrySnapshot) -> TelemetryDiff {
        let (diff, avg_freq, fan_cpu, fan_gpu, uptime_opt) = self.diff_with_derived(new_snap);

        if !diff.has_changes() {
            return diff;
        }

        self.update_with_derived(
            new_snap.clone(),
            avg_freq,
            fan_cpu,
            fan_gpu,
            uptime_opt.clone(),
        );
        let uptime_str = uptime_opt.as_deref().unwrap_or(&self.cached_uptime_str);
        Self::apply_diff_to_ui_with_derived(
            ui,
            new_snap,
            &diff,
            avg_freq,
            fan_cpu,
            fan_gpu,
            uptime_str,
        );
        diff
    }

    /// Static method to update UI fields based on a computed diff.
    pub fn apply_diff_to_ui(ui: &AppWindow, new_snap: &TelemetrySnapshot, diff: &TelemetryDiff) {
        let avg_freq = if diff.cpu_clock {
            calculate_average_frequency(&new_snap.cpu_frequencies_mhz) as i32
        } else {
            0
        };
        let (fan_cpu, fan_gpu) = if diff.fan_cpu || diff.fan_gpu {
            let (c, g) = extract_fan_rpms(&new_snap.fan_speeds_rpm);
            (c as i32, g as i32)
        } else {
            (0, 0)
        };
        let uptime_str = if diff.uptime {
            format_uptime(new_snap.uptime_secs)
        } else {
            String::new()
        };

        Self::apply_diff_to_ui_with_derived(
            ui,
            new_snap,
            diff,
            avg_freq,
            fan_cpu,
            fan_gpu,
            &uptime_str,
        );
    }

    /// Updates UI fields using precomputed derived telemetry values.
    pub fn apply_diff_to_ui_with_derived(
        ui: &AppWindow,
        new_snap: &TelemetrySnapshot,
        diff: &TelemetryDiff,
        avg_freq: i32,
        fan_cpu: i32,
        fan_gpu: i32,
        uptime_str: &str,
    ) {
        if diff.cpu_name {
            ui.set_cpu_name(new_snap.cpu_name.clone().into());
        }
        if diff.cpu_usage {
            ui.set_cpu_usage(new_snap.cpu_usage_pct);
        }
        if diff.cpu_temp {
            ui.set_cpu_temp(new_snap.cpu_package_temp_c);
        }
        if diff.cpu_power {
            ui.set_cpu_power_w(new_snap.cpu_package_power_w);
        }
        if diff.cpu_clock {
            ui.set_cpu_clock(avg_freq);
        }
        if diff.cpu_epp {
            ui.set_cpu_epp(new_snap.cpu_epp.clone().into());
        }

        if diff.gpu_name {
            ui.set_gpu_name(new_snap.gpu_name.clone().into());
        }
        if diff.gpu_suspended {
            ui.set_gpu_is_suspended(new_snap.gpu_is_suspended);
        }
        if diff.gpu_temp {
            ui.set_gpu_temp(new_snap.gpu_temp_c);
        }
        if diff.gpu_clock {
            ui.set_gpu_clock(new_snap.gpu_clock_mhz as i32);
        }
        if diff.gpu_usage {
            ui.set_gpu_usage(new_snap.gpu_usage_pct);
        }
        if diff.gpu_power {
            ui.set_gpu_power_w(new_snap.gpu_power_w);
        }
        if diff.vram_used {
            ui.set_vram_used(new_snap.vram_used_mb as i32);
        }
        if diff.vram_total {
            ui.set_vram_total(new_snap.vram_total_mb as i32);
        }

        if diff.fan_cpu {
            ui.set_fan_cpu_rpm(fan_cpu);
        }
        if diff.fan_gpu {
            ui.set_fan_gpu_rpm(fan_gpu);
        }

        if diff.ram_used {
            ui.set_ram_used(new_snap.ram_used_gb);
        }
        if diff.ram_total {
            ui.set_ram_total(new_snap.ram_total_gb);
        }
        if diff.uptime {
            ui.set_uptime(uptime_str.into());
        }
        if diff.ac_connected {
            ui.set_ac_connected(new_snap.ac_connected);
        }
        if diff.active_profile {
            ui.set_active_profile(new_snap.active_profile.clone().into());
        }
        if diff.platform_profile {
            ui.set_platform_profile(new_snap.platform_profile.clone().into());
            if !new_snap.available_platform_profiles.is_empty() {
                let model: Vec<slint::SharedString> = new_snap
                    .available_platform_profiles
                    .iter()
                    .map(|s| s.as_str().into())
                    .collect();
                ui.set_available_platform_profiles(slint::ModelRc::new(slint::VecModel::from(model)));
            }
        }
        if diff.is_throttled {
            ui.set_is_throttled(new_snap.is_throttled);
        }

        if diff.battery_capacity {
            ui.set_battery_capacity(new_snap.battery_capacity_pct as i32);
        }
        if diff.battery_health {
            ui.set_battery_health(new_snap.battery_health_pct);
        }
        if diff.battery_power {
            ui.set_battery_power_w(new_snap.battery_power_w);
        }
        if diff.battery_cycle_count {
            ui.set_battery_cycle_count(new_snap.battery_cycle_count as i32);
        }
        if diff.battery_charge_threshold {
            if let Some(threshold) = new_snap.battery_charge_threshold {
                ui.set_battery_charge_threshold(threshold as i32);
            }
        }
    }
}

/// Identifiers for manual slider tuning commands to allow targeted trailing-edge debouncing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DebounceTarget {
    CpuMaxClock,
    CpuPowerLimits,
    GpuLockedClocks,
    GpuPowerLimit,
    BatteryThreshold,
}

/// Trailing-edge debouncer for UI slider inputs to prevent flooding IPC Unix Domain Sockets.
/// Reuses a single background worker task per debouncer instead of spawning per event.
#[derive(Clone)]
pub struct TrailingDebouncer {
    target: DebounceTarget,
    debounce_duration: Duration,
    pending: Arc<Mutex<Option<(tokio::time::Instant, Command)>>>,
    notify: Arc<Notify>,
}

impl TrailingDebouncer {
    pub fn new(
        outbound_tx: mpsc::Sender<Command>,
        target: DebounceTarget,
        debounce_duration: Duration,
    ) -> Self {
        let pending: Arc<Mutex<Option<(tokio::time::Instant, Command)>>> =
            Arc::new(Mutex::new(None));
        let notify = Arc::new(Notify::new());

        let pending_clone = Arc::clone(&pending);
        let notify_clone = Arc::clone(&notify);

        tokio::spawn(async move {
            loop {
                let next_deadline = {
                    let guard = pending_clone.lock().unwrap_or_else(|e| e.into_inner());
                    guard.as_ref().map(|(d, _)| *d)
                };

                match next_deadline {
                    None => {
                        tokio::select! {
                            _ = notify_clone.notified() => {}
                            _ = outbound_tx.closed() => break,
                        }
                    }
                    Some(deadline) => {
                        tokio::select! {
                            _ = tokio::time::sleep_until(deadline) => {
                                let cmd_to_send = {
                                    let mut guard = pending_clone.lock().unwrap_or_else(|e| e.into_inner());
                                    if let Some((d, _)) = guard.as_ref() {
                                        if tokio::time::Instant::now() >= *d {
                                            guard.take().map(|(_, c)| c)
                                        } else {
                                            None
                                        }
                                    } else {
                                        None
                                    }
                                };
                                if let Some(cmd) = cmd_to_send {
                                    if outbound_tx.send(cmd).await.is_err() {
                                        break;
                                    }
                                }
                            }
                            _ = notify_clone.notified() => {}
                            _ = outbound_tx.closed() => break,
                        }
                    }
                }
            }
        });

        Self {
            target,
            debounce_duration,
            pending,
            notify,
        }
    }

    pub fn target(&self) -> DebounceTarget {
        self.target
    }

    /// Submits a command for debounced trailing-edge transmission.
    pub fn dispatch(&self, cmd: Command) {
        let deadline = tokio::time::Instant::now() + self.debounce_duration;
        {
            let mut guard = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            *guard = Some((deadline, cmd));
        }
        self.notify.notify_one();
    }
}
