use async_trait::async_trait;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, HardwareProvider, ProviderDescriptor, ThermalProvider,
};
use capeit_core::telemetry::{FanCurve, FanDevice, FanMode, PlatformProfileInfo, SensorReading};

#[derive(Debug, Clone)]
pub struct SensorInfo {
    pub label: String,
    pub input_path: PathBuf,
    pub crit_c: f32,
}

/// Fan speed actuation mechanism detected for a cooling fan.
#[derive(Debug, Clone)]
pub enum FanControl {
    HwmonPwm {
        pwm_path: PathBuf,
        pwm_enable_path: Option<PathBuf>,
    },
    AcerWmi {
        node_path: PathBuf,
        fan_index: usize,
    },
}

#[derive(Debug, Clone)]
pub struct FanInfo {
    pub index: usize,
    pub label: String,
    pub input_path: PathBuf,
    pub control: Option<FanControl>,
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
    fan_curves: RwLock<HashMap<String, FanCurve>>,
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

                    // Discover cooling fans (fan1..fan8 or pwm1..pwm8)
                    for i in 1..=8 {
                        let fan_file = p.join(format!("fan{}_input", i));
                        let pwm_file = p.join(format!("pwm{}", i));
                        let pwm_enable_file = p.join(format!("pwm{}_enable", i));

                        if fan_file.exists() || pwm_file.exists() {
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

                            let control = if pwm_file.exists() {
                                Some(FanControl::HwmonPwm {
                                    pwm_path: pwm_file,
                                    pwm_enable_path: if pwm_enable_file.exists() {
                                        Some(pwm_enable_file)
                                    } else {
                                        None
                                    },
                                })
                            } else {
                                None
                            };

                            let fan_idx = fans.len() + 1;
                            fans.push(FanInfo {
                                index: fan_idx,
                                label,
                                input_path: fan_file,
                                control,
                            });
                        }
                    }
                }
            }
        }

        // Discover vendor platform fan control:
        // Acer PredatorSense / NitroSense / Linuwu-Sense fan_speed sysfs nodes
        let vendor_fan_candidates = [
            root.join("sys/devices/platform/acer-wmi/predator_sense/fan_speed"),
            root.join("sys/devices/platform/acer-wmi/nitro_sense/fan_speed"),
            root.join("sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/predator_sense/fan_speed"),
            root.join("sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/nitro_sense/fan_speed"),
        ];
        if let Some(predator_fan_speed) = vendor_fan_candidates.into_iter().find(|p| p.exists()) {
            let mut acer_slot = 0;
            let mut attached = false;
            for fan in fans.iter_mut() {
                if fan.control.is_none() {
                    fan.control = Some(FanControl::AcerWmi {
                        node_path: predator_fan_speed.clone(),
                        fan_index: acer_slot,
                    });
                    acer_slot += 1;
                    attached = true;
                }
            }
            if !attached && fans.is_empty() {
                fans.push(FanInfo {
                    index: 1,
                    label: "CPU Fan".to_string(),
                    input_path: PathBuf::new(),
                    control: Some(FanControl::AcerWmi {
                        node_path: predator_fan_speed.clone(),
                        fan_index: 0,
                    }),
                });
                fans.push(FanInfo {
                    index: 2,
                    label: "GPU Fan".to_string(),
                    input_path: PathBuf::new(),
                    control: Some(FanControl::AcerWmi {
                        node_path: predator_fan_speed,
                        fan_index: 1,
                    }),
                });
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
            fan_curves: RwLock::new(HashMap::new()),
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

        if self.fans.iter().any(|f| f.control.is_some()) {
            caps.push(Capability::new(
                CapabilityKind::FanSpeedControl,
                AccessMode::ReadWrite,
                "Real-time cooling fan speed control (0-100%)",
            ));
            caps.push(Capability::new(
                CapabilityKind::FanCurveControl,
                AccessMode::ReadWrite,
                "Dynamic thermal sensor fan curve control",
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
            let rpm = if fan.input_path.as_os_str().is_empty() {
                0
            } else {
                fs::read_to_string(&fan.input_path)
                    .ok()
                    .and_then(|s| s.trim().parse::<u32>().ok())
                    .unwrap_or(0)
            };

            let (is_controllable, pwm_path, pwm_enable_path, current_speed_pct, mode) = match &fan.control {
                Some(FanControl::HwmonPwm { pwm_path, pwm_enable_path }) => {
                    let speed = fs::read_to_string(pwm_path)
                        .ok()
                        .and_then(|s| s.trim().parse::<u32>().ok())
                        .map(|v| ((v * 100) / 255).min(100) as u8);

                    let mode = if let Some(enable_p) = pwm_enable_path {
                        let enable_val = fs::read_to_string(enable_p).unwrap_or_default();
                        match enable_val.trim() {
                            "1" => speed.map(FanMode::Fixed).unwrap_or(FanMode::Fixed(0)),
                            "2" => FanMode::Auto,
                            _ => FanMode::Auto,
                        }
                    } else if let Some(s) = speed {
                        FanMode::Fixed(s)
                    } else {
                        FanMode::Auto
                    };

                    (
                        true,
                        Some(pwm_path.display().to_string()),
                        pwm_enable_path.as_ref().map(|p| p.display().to_string()),
                        speed,
                        mode,
                    )
                }
                Some(FanControl::AcerWmi { node_path, fan_index }) => {
                    let raw = fs::read_to_string(node_path).unwrap_or_default();
                    let parts: Vec<&str> = raw.trim().split(',').map(|s| s.trim()).collect();
                    let speed_val = parts.get(*fan_index).and_then(|s| s.parse::<u8>().ok());
                    let (speed, mode) = match speed_val {
                        Some(0) | None => (None, FanMode::Auto),
                        Some(s) => (Some(s), FanMode::Fixed(s)),
                    };

                    (
                        true,
                        Some(node_path.display().to_string()),
                        None,
                        speed,
                        mode,
                    )
                }
                None => (false, None, None, None, FanMode::Auto),
            };

            devices.push(FanDevice {
                index: fan.index,
                label: fan.label.clone(),
                current_rpm: rpm,
                is_controllable,
                pwm_path,
                pwm_enable_path,
                current_speed_pct,
                mode,
            });
        }
        Ok(devices)
    }

    async fn set_fan_speed(&self, fan_index: usize, speed_pct: u8) -> HardwareResult<()> {
        let fan = self
            .fans
            .iter()
            .find(|f| f.index == fan_index)
            .ok_or_else(|| HardwareError::NotFound(format!("Fan index {fan_index} not found")))?;

        let speed_pct = speed_pct.min(100);

        match &fan.control {
            Some(FanControl::HwmonPwm { pwm_path, pwm_enable_path }) => {
                if let Some(enable_p) = pwm_enable_path {
                    fs::write(enable_p, "1").map_err(HardwareError::Io)?;
                }
                let pwm_val = ((speed_pct as u32 * 255) / 100) as u8;
                fs::write(pwm_path, format!("{pwm_val}\n")).map_err(HardwareError::Io)?;
                Ok(())
            }
            Some(FanControl::AcerWmi { node_path, fan_index: slot }) => {
                let raw = fs::read_to_string(node_path).unwrap_or_default();
                let mut parts: Vec<String> = raw
                    .trim()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();

                while parts.len() <= *slot {
                    parts.push("0".to_string());
                }
                parts[*slot] = speed_pct.to_string();
                let content = format!("{}\n", parts.join(","));
                fs::write(node_path, content).map_err(HardwareError::Io)?;
                Ok(())
            }
            None => Err(HardwareError::Unsupported(format!(
                "Fan {} is not controllable",
                fan.label
            ))),
        }
    }

    async fn set_fan_auto(&self, fan_index: usize) -> HardwareResult<()> {
        if let Ok(mut curves) = self.fan_curves.write() {
            curves.retain(|k, v| k != &fan_index.to_string() && v.fan_id != fan_index.to_string());
        }

        let fan = self
            .fans
            .iter()
            .find(|f| f.index == fan_index)
            .ok_or_else(|| HardwareError::NotFound(format!("Fan index {fan_index} not found")))?;

        match &fan.control {
            Some(FanControl::HwmonPwm { pwm_enable_path, .. }) => {
                if let Some(enable_p) = pwm_enable_path {
                    fs::write(enable_p, "2").map_err(HardwareError::Io)?;
                    Ok(())
                } else {
                    Err(HardwareError::Unsupported(format!(
                        "Fan {} lacks pwmX_enable control node",
                        fan.label
                    )))
                }
            }
            Some(FanControl::AcerWmi { node_path, fan_index: slot }) => {
                let raw = fs::read_to_string(node_path).unwrap_or_default();
                let mut parts: Vec<String> = raw
                    .trim()
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();

                while parts.len() <= *slot {
                    parts.push("0".to_string());
                }
                parts[*slot] = "0".to_string();

                let all_auto = parts.iter().all(|s| s == "0");
                let content = if all_auto {
                    // When all fans are in auto mode, ensure "0,0\n" is written
                    // so linuwu_sense executes 0x410009 (AUTO FAN MODE).
                    "0,0\n".to_string()
                } else {
                    format!("{}\n", parts.join(","))
                };
                fs::write(node_path, content).map_err(HardwareError::Io)?;
                Ok(())
            }
            None => Err(HardwareError::Unsupported(format!(
                "Fan {} is not controllable",
                fan.label
            ))),
        }
    }

    async fn set_fan_curve(&self, curve: &FanCurve) -> HardwareResult<()> {
        let mut curves = self.fan_curves.write().map_err(|e| {
            HardwareError::Internal(format!("Failed acquiring fan curve lock: {e}"))
        })?;
        curves.insert(curve.fan_id.clone(), curve.clone());
        Ok(())
    }

    async fn get_fan_curves(&self) -> HardwareResult<Vec<FanCurve>> {
        let curves = self.fan_curves.read().map_err(|e| {
            HardwareError::Internal(format!("Failed acquiring fan curve lock: {e}"))
        })?;
        Ok(curves.values().cloned().collect())
    }
}

/// Helper: piecewise linear interpolation of fan speed % for a given temperature according to curve points.
pub fn interpolate_fan_speed(curve: &FanCurve, temp_c: f32) -> u8 {
    curve.interpolate_speed(temp_c)
}
