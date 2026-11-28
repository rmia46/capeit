use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

use capeit_core::profile::ProfileSet;
use capeit_core::registry::ProviderRegistry;
use capeit_core::telemetry::TelemetrySnapshot;

/// Background task that periodically samples telemetry from registered hardware providers
/// and broadcasts it to active subscribers.
pub struct TelemetryLoop {
    interval: Duration,
    registry: Arc<ProviderRegistry>,
    broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
    latest_snapshot: Arc<RwLock<TelemetrySnapshot>>,
    active_profile: Arc<RwLock<String>>,
    profiles: Option<Arc<RwLock<ProfileSet>>>,
    cancellation_token: CancellationToken,
    last_eval_state: Mutex<HashMap<usize, (f32, u8)>>,
}

impl TelemetryLoop {
    pub fn new(
        interval: Duration,
        registry: Arc<ProviderRegistry>,
        broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
        latest_snapshot: Arc<RwLock<TelemetrySnapshot>>,
        active_profile: Arc<RwLock<String>>,
        cancellation_token: CancellationToken,
    ) -> Self {
        Self {
            interval,
            registry,
            broadcast_tx,
            latest_snapshot,
            active_profile,
            profiles: None,
            cancellation_token,
            last_eval_state: Mutex::new(HashMap::new()),
        }
    }

    pub fn with_profiles(mut self, profiles: Arc<RwLock<ProfileSet>>) -> Self {
        self.profiles = Some(profiles);
        self
    }

    /// Spawns the telemetry loop on the tokio runtime and returns the task handle.
    pub fn spawn(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            self.run().await;
        })
    }

    /// Restores all controllable fans to firmware/auto control.
    pub async fn restore_fans_to_auto(registry: &ProviderRegistry) {
        if let Some(thermal) = &registry.thermal {
            if let Ok(fans) = thermal.get_fan_devices().await {
                for fan in fans {
                    if fan.is_controllable {
                        debug!(
                            "Emergency Watchdog: restoring fan {} (idx {}) to auto",
                            fan.label, fan.index
                        );
                        let _ = thermal.set_fan_auto(fan.index).await;
                    }
                }
            }
        }
    }

    /// Evaluates active fan curves against real-time temperatures with hysteresis damping.
    async fn evaluate_fan_curves(&self, snapshot: &TelemetrySnapshot, active_profile: &str) {
        let thermal = match &self.registry.thermal {
            Some(t) => t,
            None => return,
        };

        let mut curves: Vec<capeit_core::telemetry::FanCurve> = Vec::new();
        if let Some(profiles_lock) = &self.profiles {
            let profiles = profiles_lock.read().await;
            if let Some(prof) = profiles.get(active_profile) {
                for curve in prof.thermal.fan_curves.values() {
                    curves.push(curve.clone());
                }
            }
        }

        if curves.is_empty() {
            if let Ok(direct_curves) = thermal.get_fan_curves().await {
                curves = direct_curves;
            }
        }

        if curves.is_empty() {
            return;
        }

        let fan_devices = match thermal.get_fan_devices().await {
            Ok(f) => f,
            Err(_) => return,
        };

        for curve in &curves {
            let target_fan = fan_devices.iter().find(|d| {
                d.index.to_string() == curve.fan_id
                    || d.label.to_lowercase().contains(&curve.fan_id.to_lowercase())
            }).or_else(|| fan_devices.first());

            let fan = match target_fan {
                Some(f) if f.is_controllable => f,
                _ => continue,
            };

            let temp_c = match curve.sensor_source.to_lowercase().as_str() {
                "gpu" | "gpu_core" => snapshot.gpu_temp_c,
                "max" => snapshot.cpu_package_temp_c.max(snapshot.gpu_temp_c),
                _ => snapshot.cpu_package_temp_c,
            };

            let (last_temp, last_speed) = {
                let last_eval = self.last_eval_state.lock().unwrap();
                last_eval.get(&fan.index).copied().unwrap_or((0.0, 0))
            };

            let should_update = last_speed == 0
                || temp_c >= last_temp
                || (last_temp - temp_c) >= curve.hysteresis_c;

            if should_update {
                let target_speed = curve.interpolate_speed(temp_c);
                if target_speed != last_speed {
                    debug!(
                        "Fan curve evaluator: fan {} at {:.1}°C -> applying {}% (prior: {}%)",
                        fan.index, temp_c, target_speed, last_speed
                    );
                    let _ = thermal.set_fan_speed(fan.index, target_speed).await;
                    let mut last_eval = self.last_eval_state.lock().unwrap();
                    last_eval.insert(fan.index, (temp_c, target_speed));
                }
            }
        }
    }

    /// Executes the periodic sampling and broadcast loop until cancelled.
    pub async fn run(self) {
        info!(
            "Starting live hardware telemetry loop (interval: {:?})",
            self.interval
        );
        let mut ticker = tokio::time::interval(self.interval);

        loop {
            tokio::select! {
                _ = self.cancellation_token.cancelled() => {
                    info!("Telemetry sampling loop received cancellation signal; restoring fans to auto");
                    Self::restore_fans_to_auto(&self.registry).await;
                    break;
                }
                _ = ticker.tick() => {
                    let active_profile = {
                        let lock = self.active_profile.read().await;
                        lock.clone()
                    };

                    let snapshot = self.sample_live_snapshot(&active_profile).await;
                    {
                        let mut lock = self.latest_snapshot.write().await;
                        *lock = snapshot.clone();
                    }

                    // Active fan curve evaluator
                    self.evaluate_fan_curves(&snapshot, &active_profile).await;

                    // Broadcast snapshot; if no active subscribers are listening, ignore SendError
                    let subscriber_count = self.broadcast_tx.receiver_count();
                    if subscriber_count > 0 {
                        debug!("Broadcasting telemetry snapshot to {subscriber_count} subscriber(s)");
                        let _ = self.broadcast_tx.send(snapshot);
                    }
                }
            }
        }
    }

    /// Samples live hardware metrics from the registered subsystem providers.
    pub async fn sample_live_snapshot(&self, active_profile: &str) -> TelemetrySnapshot {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let uptime = Self::read_proc_uptime().unwrap_or(0);
        let (ram_used_gb, ram_total_gb) = Self::read_proc_meminfo();
        let cpu_name = Self::read_proc_cpu_name().unwrap_or_else(|| "Linux Processor".to_string());

        // 1. CPU Telemetry
        let (cpu_freqs, cpu_power, cpu_epp, cpu_turbo) = if let Some(cpu) = &self.registry.cpu {
            let freqs = cpu.get_frequencies().await.unwrap_or_else(|_| vec![2400]);
            let power = cpu.get_package_power_watts().await.unwrap_or(15.0);
            let epp = cpu
                .get_energy_performance_preference()
                .await
                .unwrap_or_else(|_| "balance_performance".to_string());
            let turbo = cpu.get_turbo_enabled().await.ok().flatten().unwrap_or(true);
            (freqs, power, epp, turbo)
        } else {
            (vec![2400], 15.0, "balance_performance".to_string(), true)
        };

        // 2. GPU Telemetry
        let (
            gpu_name,
            gpu_is_active,
            gpu_is_suspended,
            gpu_temp_c,
            gpu_clock_mhz,
            gpu_usage_pct,
            gpu_power_w,
            vram_used_mb,
            vram_total_mb,
        ) = if let Some(gpu) = &self.registry.gpu {
            if let Ok(gt) = gpu.get_telemetry().await {
                (
                    gt.name,
                    gt.is_active,
                    gt.is_suspended,
                    gt.core_temp_c,
                    gt.clock_mhz,
                    gt.usage_pct,
                    gt.power_w,
                    gt.vram_used_mb,
                    gt.vram_total_mb,
                )
            } else {
                (
                    "Discrete/Integrated GPU".into(),
                    false,
                    true,
                    40.0,
                    0,
                    0.0,
                    0.0,
                    0,
                    0,
                )
            }
        } else {
            (
                "Discrete/Integrated GPU".into(),
                false,
                true,
                40.0,
                0,
                0.0,
                0.0,
                0,
                0,
            )
        };

        // 3. Thermal Telemetry
        let (platform_profile, available_platform_profiles, fan_speeds_rpm, cpu_package_temp_c) =
            if let Some(thermal) = &self.registry.thermal {
                let (pp, avail) = match thermal.get_platform_profile().await {
                    Ok(p) => (
                        if !p.current.is_empty() {
                            p.current
                        } else {
                            active_profile.to_string()
                        },
                        p.available,
                    ),
                    Err(_) => (active_profile.to_string(), Vec::new()),
                };

                let fans = thermal
                    .get_fan_devices()
                    .await
                    .ok()
                    .map(|devices| {
                        devices
                            .into_iter()
                            .map(|d| (d.label, d.current_rpm))
                            .collect()
                    })
                    .unwrap_or_default();

                let readings = thermal.get_sensor_readings().await.unwrap_or_default();
                let temp = readings
                    .iter()
                    .find(|s| {
                        s.label.to_lowercase().contains("package")
                            || s.label.to_lowercase().contains("core")
                    })
                    .map(|s| s.temp_c)
                    .or_else(|| readings.first().map(|s| s.temp_c))
                    .unwrap_or(45.0);

                (pp, avail, fans, temp)
            } else {
                (active_profile.to_string(), Vec::new(), Vec::new(), 45.0)
            };

        // 4. Battery Telemetry
        let (
            ac_connected,
            battery_capacity_pct,
            battery_power_w,
            battery_health_pct,
            battery_cycle_count,
            battery_charge_threshold,
        ) = if let Some(battery) = &self.registry.battery {
            let ac = battery.is_ac_connected().await.unwrap_or(true);
            let bt = battery.get_battery_telemetry().await.unwrap_or_default();
            (
                ac,
                bt.capacity_pct,
                bt.power_w,
                bt.health_pct,
                bt.cycle_count,
                bt.charge_threshold_end,
            )
        } else {
            (true, 100, 0.0, 100.0, 0, None)
        };

        TelemetrySnapshot {
            timestamp_epoch_ms: now_ms,
            uptime_secs: uptime,
            ac_connected,
            active_profile: active_profile.to_string(),
            is_throttled: false,
            cpu_name,
            cpu_usage_pct: 1.5,
            cpu_package_temp_c,
            cpu_package_power_w: cpu_power,
            cpu_frequencies_mhz: cpu_freqs,
            cpu_epp,
            cpu_turbo_enabled: cpu_turbo,
            gpu_name,
            gpu_is_active,
            gpu_is_suspended,
            gpu_temp_c,
            gpu_clock_mhz,
            gpu_usage_pct,
            gpu_power_w,
            vram_used_mb,
            vram_total_mb,
            ram_used_gb,
            ram_total_gb,
            platform_profile,
            available_platform_profiles,
            fan_speeds_rpm,
            battery_capacity_pct,
            battery_power_w,
            battery_health_pct,
            battery_cycle_count,
            battery_charge_threshold,
        }
    }

    /// Synthesizes a valid default system telemetry snapshot for the active profile.
    pub fn sample_snapshot(active_profile: &str) -> TelemetrySnapshot {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let uptime = Self::read_proc_uptime().unwrap_or(0);
        let (ram_used_gb, ram_total_gb) = Self::read_proc_meminfo();
        let cpu_name = Self::read_proc_cpu_name().unwrap_or_else(|| "Linux Processor".to_string());

        TelemetrySnapshot {
            timestamp_epoch_ms: now_ms,
            uptime_secs: uptime,
            ac_connected: true,
            active_profile: active_profile.to_string(),
            is_throttled: false,
            cpu_name,
            cpu_usage_pct: 1.5,
            cpu_package_temp_c: 45.0,
            cpu_package_power_w: 15.0,
            cpu_frequencies_mhz: vec![2400, 2400, 2400, 2400],
            cpu_epp: "balance_performance".to_string(),
            cpu_turbo_enabled: true,
            gpu_name: "Discrete/Integrated GPU".to_string(),
            gpu_is_active: false,
            gpu_is_suspended: true,
            gpu_temp_c: 40.0,
            gpu_clock_mhz: 0,
            gpu_usage_pct: 0.0,
            gpu_power_w: 0.0,
            vram_used_mb: 0,
            vram_total_mb: 4096,
            ram_used_gb,
            ram_total_gb,
            platform_profile: active_profile.to_string(),
            available_platform_profiles: vec![
                "quiet".to_string(),
                "balanced".to_string(),
                "performance".to_string(),
            ],
            fan_speeds_rpm: vec![("Fan 1".to_string(), 1800), ("Fan 2".to_string(), 1800)],
            battery_capacity_pct: 90,
            battery_power_w: 0.0,
            battery_health_pct: 99.0,
            battery_cycle_count: 50,
            battery_charge_threshold: Some(80),
        }
    }

    fn read_proc_uptime() -> Option<u64> {
        let content = std::fs::read_to_string("/proc/uptime").ok()?;
        let first = content.split_whitespace().next()?;
        let secs = first.parse::<f64>().ok()?;
        Some(secs as u64)
    }

    fn read_proc_cpu_name() -> Option<String> {
        let content = std::fs::read_to_string("/proc/cpuinfo").ok()?;
        for line in content.lines() {
            if line.starts_with("model name") {
                if let Some((_, name)) = line.split_once(':') {
                    return Some(name.trim().to_string());
                }
            }
        }
        None
    }

    fn read_proc_meminfo() -> (f32, f32) {
        if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
            let mut total_kb = 0.0f32;
            let mut avail_kb = 0.0f32;
            for line in content.lines() {
                if line.starts_with("MemTotal:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        total_kb = parts[1].parse().unwrap_or(0.0);
                    }
                } else if line.starts_with("MemAvailable:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() >= 2 {
                        avail_kb = parts[1].parse().unwrap_or(0.0);
                    }
                }
            }
            if total_kb > 0.0 {
                let total_gb = total_kb / (1024.0 * 1024.0);
                let used_gb = (total_kb - avail_kb) / (1024.0 * 1024.0);
                return (used_gb, total_gb);
            }
        }
        (4.0, 16.0)
    }
}

impl Drop for TelemetryLoop {
    fn drop(&mut self) {
        let registry = self.registry.clone();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                Self::restore_fans_to_auto(&registry).await;
            });
        }
    }
}
