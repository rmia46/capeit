use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, BatteryProvider, Capability, CapabilityKind, HardwareProvider, ProviderDescriptor,
};
use capeit_core::telemetry::BatteryTelemetry;

/// Linux power supply provider managing Mains/USB AC detection, battery telemetry, and charge caps.
#[derive(Debug)]
pub struct LinuxBatteryProvider {
    sysfs_root: PathBuf,
    ac_paths: Vec<PathBuf>,
    bat_path: Option<PathBuf>,
    charge_threshold_path: Option<PathBuf>,
}

impl LinuxBatteryProvider {
    /// Probes power supplies using default `/` sysfs root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes using an explicit sysfs root for isolated virtual testing.
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref().to_path_buf();
        let power_supply_dir = root.join("sys/class/power_supply");

        let mut ac_paths = Vec::new();
        let mut bat_path = None;
        let mut charge_threshold_path = None;

        if power_supply_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&power_supply_dir) {
                let mut psy_entries: Vec<_> = entries.flatten().collect();
                psy_entries.sort_by_key(|e| e.file_name());

                for entry in psy_entries {
                    let p = entry.path();
                    let p_type = fs::read_to_string(p.join("type"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();

                    if p_type.eq_ignore_ascii_case("Mains") || p_type.eq_ignore_ascii_case("USB") {
                        let online_file = p.join("online");
                        if online_file.exists() {
                            ac_paths.push(online_file);
                        }
                    } else if p_type.eq_ignore_ascii_case("Battery") && bat_path.is_none() {
                        let end_thresh = p.join("charge_control_end_threshold");
                        if end_thresh.exists() {
                            charge_threshold_path = Some(end_thresh);
                        }
                        bat_path = Some(p);
                    }
                }
            }
        }

        debug!(
            "Battery provider initialized: {} AC inputs, battery present: {}, charge control: {}",
            ac_paths.len(),
            bat_path.is_some(),
            charge_threshold_path.is_some()
        );

        Ok(Self {
            sysfs_root: root,
            ac_paths,
            bat_path,
            charge_threshold_path,
        })
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    pub fn ac_paths(&self) -> &[PathBuf] {
        &self.ac_paths
    }

    pub fn bat_path(&self) -> Option<&PathBuf> {
        self.bat_path.as_ref()
    }

    pub fn charge_threshold_path(&self) -> Option<&PathBuf> {
        self.charge_threshold_path.as_ref()
    }
}

#[async_trait]
impl HardwareProvider for LinuxBatteryProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = Vec::new();
        if self.charge_threshold_path.is_some() {
            caps.push(Capability::new(
                CapabilityKind::BatteryChargeThreshold,
                AccessMode::ReadWrite,
                "Battery charge end threshold percentage ceiling (conservation mode)",
            ));
        }

        ProviderDescriptor::new("linux-battery", "Linux Battery & Power Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(!self.ac_paths.is_empty() || self.bat_path.is_some())
    }
}

#[async_trait]
impl BatteryProvider for LinuxBatteryProvider {
    async fn is_ac_connected(&self) -> HardwareResult<bool> {
        for path in &self.ac_paths {
            if let Ok(val) = fs::read_to_string(path) {
                if val.trim() == "1" {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    async fn get_battery_telemetry(&self) -> HardwareResult<BatteryTelemetry> {
        let bat = match &self.bat_path {
            Some(p) => p,
            None => return Ok(BatteryTelemetry::default()),
        };

        let status = fs::read_to_string(bat.join("status"))
            .unwrap_or_else(|_| "Unknown".into())
            .trim()
            .to_string();

        let capacity_pct = fs::read_to_string(bat.join("capacity"))
            .ok()
            .and_then(|s| s.trim().parse::<u8>().ok())
            .unwrap_or(0);

        let cycle_count = fs::read_to_string(bat.join("cycle_count"))
            .ok()
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);

        // Instantaneous power draw: power_now (uW) or voltage_now (uV) * current_now (uA)
        let power_w = if let Ok(s) = fs::read_to_string(bat.join("power_now")) {
            s.trim()
                .parse::<f32>()
                .ok()
                .map(|uw| uw / 1_000_000.0)
                .unwrap_or(0.0)
        } else if let (Ok(v_str), Ok(i_str)) = (
            fs::read_to_string(bat.join("voltage_now")),
            fs::read_to_string(bat.join("current_now")),
        ) {
            match (v_str.trim().parse::<f64>(), i_str.trim().parse::<f64>()) {
                (Ok(v_uv), Ok(i_ua)) => ((v_uv * i_ua) / 1_000_000_000_000.0) as f32,
                _ => 0.0,
            }
        } else {
            0.0
        };

        // Battery health percentage calculation
        let health_pct = if let (Ok(full), Ok(design)) = (
            fs::read_to_string(bat.join("charge_full")),
            fs::read_to_string(bat.join("charge_full_design")),
        ) {
            if let (Ok(f), Ok(d)) = (full.trim().parse::<f32>(), design.trim().parse::<f32>()) {
                if d > 0.0 {
                    ((f / d) * 100.0).clamp(0.0, 100.0)
                } else {
                    100.0
                }
            } else {
                100.0
            }
        } else if let (Ok(full), Ok(design)) = (
            fs::read_to_string(bat.join("energy_full")),
            fs::read_to_string(bat.join("energy_full_design")),
        ) {
            if let (Ok(f), Ok(d)) = (full.trim().parse::<f32>(), design.trim().parse::<f32>()) {
                if d > 0.0 {
                    ((f / d) * 100.0).clamp(0.0, 100.0)
                } else {
                    100.0
                }
            } else {
                100.0
            }
        } else {
            100.0
        };

        let threshold = self
            .charge_threshold_path
            .as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u8>().ok());

        Ok(BatteryTelemetry {
            present: true,
            status,
            capacity_pct,
            power_w,
            health_pct,
            cycle_count,
            charge_threshold_end: threshold,
            supports_charge_control: self.charge_threshold_path.is_some(),
        })
    }

    async fn set_charge_threshold(&self, stop_pct: u8) -> HardwareResult<()> {
        let path = self.charge_threshold_path.as_ref().ok_or_else(|| {
            HardwareError::UnsupportedCapability(CapabilityKind::BatteryChargeThreshold)
        })?;

        let clamped = stop_pct.clamp(20, 100);
        fs::write(path, clamped.to_string()).map_err(HardwareError::Io)?;
        Ok(())
    }
}
