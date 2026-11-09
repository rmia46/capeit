use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, HardwareProvider, ProviderDescriptor, ThermalProvider,
};
use capeit_core::telemetry::{FanDevice, PlatformProfileInfo, SensorReading};

#[derive(Debug, Clone)]
pub struct SensorInfo {
    pub label: String,
    pub input_path: PathBuf,
    pub crit_c: f32,
}

#[derive(Debug, Clone)]
pub struct FanInfo {
    pub index: usize,
    pub label: String,
    pub input_path: PathBuf,
}

/// Linux thermal and platform profile provider using ACPI and hwmon.
#[derive(Debug)]
pub struct LinuxThermalProvider {
    sysfs_root: PathBuf,
    platform_profile_supported: bool,
    platform_profile_choices: Vec<String>,
    platform_profile_path: PathBuf,
    sensors: Vec<SensorInfo>,
    fans: Vec<FanInfo>,
}

impl LinuxThermalProvider {
    /// Probes the thermal subsystem using default `/` sysfs root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes using an explicit sysfs root for isolated virtual testing.
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref().to_path_buf();
        let pp_path = root.join("sys/firmware/acpi/platform_profile");
        let pp_choices_path = root.join("sys/firmware/acpi/platform_profile_choices");

        let mut choices = Vec::new();
        let mut supported = false;

        if pp_choices_path.exists() {
            if let Ok(raw) = fs::read_to_string(&pp_choices_path) {
                choices = raw.split_whitespace().map(|s| s.to_string()).collect();
                supported = !choices.is_empty();
            }
        }

        let mut sensors = Vec::new();
        let mut fans = Vec::new();
        let hwmon_dir = root.join("sys/class/hwmon");

        if hwmon_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&hwmon_dir) {
                let mut hwmon_entries: Vec<_> = entries.flatten().collect();
                hwmon_entries.sort_by_key(|e| e.file_name());

                for entry in hwmon_entries {
                    let p = entry.path();
                    let driver_name = fs::read_to_string(p.join("name"))
                        .unwrap_or_default()
                        .trim()
                        .to_string();

                    // Discover temperature sensors (temp1..temp32)
                    for i in 1..=32 {
                        let temp_file = p.join(format!("temp{}_input", i));
                        if temp_file.exists() {
                            let label_file = p.join(format!("temp{}_label", i));
                            let label = fs::read_to_string(&label_file)
                                .map(|s| s.trim().to_string())
                                .unwrap_or_else(|_| {
                                    if !driver_name.is_empty() {
                                        format!("{} Temp {}", driver_name, i)
                                    } else {
                                        format!("Temp {}", i)
                                    }
                                });

                            let crit_c = fs::read_to_string(p.join(format!("temp{}_crit", i)))
                                .ok()
                                .and_then(|s| s.trim().parse::<f32>().ok())
                                .map(|mc| mc / 1000.0)
                                .unwrap_or(95.0);

                            sensors.push(SensorInfo {
                                label,
                                input_path: temp_file,
                                crit_c,
                            });
                        }
                    }

                    // Discover fan tachometers (fan1..fan8)
                    for i in 1..=8 {
                        let fan_file = p.join(format!("fan{}_input", i));
                        if fan_file.exists() {
                            let label_file = p.join(format!("fan{}_label", i));
                            let label = fs::read_to_string(&label_file)
                                .map(|s| s.trim().to_string())
                                .unwrap_or_else(|_| {
                                    if !driver_name.is_empty() {
                                        format!("{} Fan {}", driver_name, i)
                                    } else {
                                        format!("Fan {}", i)
                                    }
                                });

                            let fan_idx = fans.len() + 1;
                            fans.push(FanInfo {
                                index: fan_idx,
                                label,
                                input_path: fan_file,
                            });
                        }
                    }
                }
            }
        }

        debug!(
            "Thermal provider initialized: platform_profile={}, {} sensors, {} fans",
            supported,
            sensors.len(),
            fans.len()
        );

        Ok(Self {
            sysfs_root: root,
            platform_profile_supported: supported,
            platform_profile_choices: choices,
            platform_profile_path: pp_path,
            sensors,
            fans,
        })
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    pub fn platform_profile_choices(&self) -> &[String] {
        &self.platform_profile_choices
    }

    pub fn sensors(&self) -> &[SensorInfo] {
        &self.sensors
    }

    pub fn fans(&self) -> &[FanInfo] {
        &self.fans
    }
}

#[async_trait]
impl HardwareProvider for LinuxThermalProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = Vec::new();
        if self.platform_profile_supported {
            caps.push(Capability::new(
                CapabilityKind::PlatformProfile,
                AccessMode::ReadWrite,
                "ACPI platform performance profile (e.g. quiet, balanced, performance)",
            ));
        }

        if !self.fans.is_empty() {
            caps.push(Capability::new(
                CapabilityKind::FanSpeedMonitoring,
                AccessMode::ReadOnly,
                "Real-time cooling fan tachometer RPM monitoring",
            ));
        }

        ProviderDescriptor::new("linux-thermal", "Linux Thermal & Platform Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.platform_profile_supported || !self.sensors.is_empty() || !self.fans.is_empty())
    }
}

#[async_trait]
impl ThermalProvider for LinuxThermalProvider {
    async fn get_sensor_readings(&self) -> HardwareResult<Vec<SensorReading>> {
        let mut readings = Vec::with_capacity(self.sensors.len());
        for sensor in &self.sensors {
            if let Ok(raw) = fs::read_to_string(&sensor.input_path) {
                if let Ok(milli_c) = raw.trim().parse::<f32>() {
                    let temp_c = milli_c / 1000.0;
                    readings.push(SensorReading {
                        label: sensor.label.clone(),
                        temp_c,
                        is_critical: temp_c >= sensor.crit_c,
                    });
                }
            }
        }
        Ok(readings)
    }

    async fn get_platform_profile(&self) -> HardwareResult<PlatformProfileInfo> {
        if !self.platform_profile_supported {
            return Ok(PlatformProfileInfo::default());
        }

        let current = fs::read_to_string(&self.platform_profile_path)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "unknown".into());

        Ok(PlatformProfileInfo {
            current,
            available: self.platform_profile_choices.clone(),
            supported: true,
        })
    }

    async fn set_platform_profile(&self, profile: &str) -> HardwareResult<()> {
        if !self.platform_profile_supported {
            return Err(HardwareError::UnsupportedCapability(
                CapabilityKind::PlatformProfile,
            ));
        }

        if !self.platform_profile_choices.iter().any(|c| c == profile) {
            return Err(HardwareError::DriverError(format!(
                "Invalid platform profile '{}'. Available: {:?}",
                profile, self.platform_profile_choices
            )));
        }

        fs::write(&self.platform_profile_path, profile).map_err(HardwareError::Io)?;
        Ok(())
    }

    async fn get_fan_devices(&self) -> HardwareResult<Vec<FanDevice>> {
        let mut devices = Vec::with_capacity(self.fans.len());
        for fan in &self.fans {
            let rpm = fs::read_to_string(&fan.input_path)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(0);

            devices.push(FanDevice {
                index: fan.index,
                label: fan.label.clone(),
                current_rpm: rpm,
                is_controllable: false,
            });
        }
        Ok(devices)
    }
}
