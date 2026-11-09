use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{broadcast, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};
use capeit_core::telemetry::TelemetrySnapshot;

/// Background task that periodically samples telemetry and broadcasts it to active subscribers.
pub struct TelemetryLoop {
    interval: Duration,
    broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
    latest_snapshot: Arc<RwLock<TelemetrySnapshot>>,
    active_profile: Arc<RwLock<String>>,
    cancellation_token: CancellationToken,
}

impl TelemetryLoop {
    pub fn new(
        interval: Duration,
        broadcast_tx: broadcast::Sender<TelemetrySnapshot>,
        latest_snapshot: Arc<RwLock<TelemetrySnapshot>>,
        active_profile: Arc<RwLock<String>>,
        cancellation_token: CancellationToken,
    ) -> Self {
        Self {
            interval,
            broadcast_tx,
            latest_snapshot,
            active_profile,
            cancellation_token,
        }
    }

    /// Spawns the telemetry loop on the tokio runtime and returns the task handle.
    pub fn spawn(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            self.run().await;
        })
    }

    /// Executes the periodic sampling and broadcast loop until cancelled.
    pub async fn run(self) {
        info!("Starting telemetry sampling loop (interval: {:?})", self.interval);
        let mut ticker = tokio::time::interval(self.interval);

        loop {
            tokio::select! {
                _ = self.cancellation_token.cancelled() => {
                    info!("Telemetry sampling loop received cancellation signal");
                    break;
                }
                _ = ticker.tick() => {
                    let active_profile = {
                        let lock = self.active_profile.read().await;
                        lock.clone()
                    };

                    let snapshot = Self::sample_snapshot(&active_profile);
                    {
                        let mut lock = self.latest_snapshot.write().await;
                        *lock = snapshot.clone();
                    }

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

    /// Synthesizes a valid system telemetry snapshot for the active profile.
    pub fn sample_snapshot(active_profile: &str) -> TelemetrySnapshot {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;

        let uptime = Self::read_proc_uptime().unwrap_or(0);

        TelemetrySnapshot {
            timestamp_epoch_ms: now_ms,
            uptime_secs: uptime,
            ac_connected: true,
            active_profile: active_profile.to_string(),
            is_throttled: false,
            cpu_name: "Generic Linux Host".to_string(),
            cpu_usage_pct: 1.5,
            cpu_package_temp_c: 48.0,
            cpu_package_power_w: 18.5,
            cpu_frequencies_mhz: vec![2400, 2400, 2400, 2400],
            cpu_epp: "balance_performance".to_string(),
            cpu_turbo_enabled: true,
            gpu_name: "Generic Discrete/Integrated GPU".to_string(),
            gpu_is_active: false,
            gpu_is_suspended: true,
            gpu_temp_c: 42.0,
            gpu_clock_mhz: 210,
            gpu_usage_pct: 0.0,
            gpu_power_w: 0.0,
            vram_used_mb: 0,
            vram_total_mb: 6144,
            ram_used_gb: 4.2,
            ram_total_gb: 16.0,
            platform_profile: active_profile.to_string(),
            fan_speeds_rpm: vec![("Fan 1".to_string(), 1800), ("Fan 2".to_string(), 1800)],
            battery_capacity_pct: 90,
            battery_power_w: 0.0,
            battery_health_pct: 99.0,
        }
    }

    fn read_proc_uptime() -> Option<u64> {
        let content = std::fs::read_to_string("/proc/uptime").ok()?;
        let first = content.split_whitespace().next()?;
        let secs = first.parse::<f64>().ok()?;
        Some(secs as u64)
    }
}
