use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, GpuProvider, HardwareProvider, ProviderDescriptor,
};
use capeit_core::telemetry::GpuTelemetry;

/// AMD Radeon graphics provider operating via Linux DRM sysfs and hwmon.
#[derive(Debug)]
pub struct AmdGpuProvider {
    sysfs_root: PathBuf,
    card_path: PathBuf,
    device_path: PathBuf,
    hwmon_path: Option<PathBuf>,
    pci_bus_id: Option<String>,
    name: String,
}

impl AmdGpuProvider {
    /// Probes for AMD GPU on default `/` root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes for AMD GPU under a custom sysfs root.
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref().to_path_buf();
        let drm_dir = root.join("sys/class/drm");

        if drm_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&drm_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("card") && !name.contains('-') {
                        let card_path = entry.path();
                        let device_path = card_path.join("device");
                        let vendor_file = device_path.join("vendor");
                        if let Ok(vendor) = fs::read_to_string(&vendor_file) {
                            if vendor.trim().eq_ignore_ascii_case("0x1002") {
                                return Self::from_paths(root, card_path, device_path);
                            }
                        }
                    }
                }
            }
        }

        Err(HardwareError::NotFound("No AMD Radeon GPU detected".into()))
    }

    fn from_paths(root: PathBuf, card_path: PathBuf, device_path: PathBuf) -> HardwareResult<Self> {
        let hwmon_dir = device_path.join("hwmon");
        let mut hwmon_path = None;
        if hwmon_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&hwmon_dir) {
                for entry in entries.flatten() {
                    if entry.file_name().to_string_lossy().starts_with("hwmon") {
                        hwmon_path = Some(entry.path());
                        break;
                    }
                }
            }
        }

        let pci_bus_id = fs::canonicalize(&device_path)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));

        let mut name = "AMD Radeon Graphics".to_string();
        if let Ok(product) = fs::read_to_string(device_path.join("product_name")) {
            if !product.trim().is_empty() {
                name = product.trim().to_string();
            }
        }

        debug!(
            "Discovered AMD GPU at {:?} (pci: {:?})",
            card_path, pci_bus_id
        );

        Ok(Self {
            sysfs_root: root,
            card_path,
            device_path,
            hwmon_path,
            pci_bus_id,
            name,
        })
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    pub fn card_path(&self) -> &Path {
        &self.card_path
    }
}

#[async_trait]
impl HardwareProvider for AmdGpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = vec![Capability::new(
            CapabilityKind::GpuPowerLimit,
            AccessMode::ReadWrite,
            "AMD package power limit (power1_cap)",
        )];

        if self
            .device_path
            .join("power_dpm_force_performance_level")
            .exists()
        {
            caps.push(Capability::new(
                CapabilityKind::GpuCoreClockLock,
                AccessMode::ReadWrite,
                "AMD DPM force performance level",
            ));
        }

        ProviderDescriptor::new("amd-gpu", "AMD DRM sysfs Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.device_path.exists())
    }
}

#[async_trait]
impl GpuProvider for AmdGpuProvider {
    fn is_suspended(&self) -> bool {
        if let Some(ref bus) = self.pci_bus_id {
            let path = self
                .sysfs_root
                .join(format!("sys/bus/pci/devices/{}/power/runtime_status", bus));
            if let Ok(status) = fs::read_to_string(path) {
                return status.trim() == "suspended";
            }
        }
        let device_status = self.device_path.join("power/runtime_status");
        if let Ok(status) = fs::read_to_string(device_status) {
            return status.trim() == "suspended";
        }
        false
    }

    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry> {
        if self.is_suspended() {
            return Ok(GpuTelemetry {
                vendor: "AMD".into(),
                name: self.name.clone(),
                is_active: false,
                is_suspended: true,
                core_temp_c: 0.0,
                clock_mhz: 0,
                usage_pct: 0.0,
                power_w: 0.0,
                vram_used_mb: 0,
                vram_total_mb: 0,
            });
        }

        let mut temp_c = 0.0;
        let mut power_w = 0.0;
        let mut clock_mhz = 0;

        if let Some(ref hwmon) = self.hwmon_path {
            if let Ok(s) = fs::read_to_string(hwmon.join("temp1_input")) {
                if let Ok(milli) = s.trim().parse::<f32>() {
                    temp_c = milli / 1000.0;
                }
            }
            if let Ok(s) = fs::read_to_string(hwmon.join("power1_average"))
                .or_else(|_| fs::read_to_string(hwmon.join("power1_input")))
            {
                if let Ok(uw) = s.trim().parse::<f32>() {
                    power_w = uw / 1_000_000.0;
                }
            }
            if let Ok(s) = fs::read_to_string(hwmon.join("freq1_input")) {
                if let Ok(hz) = s.trim().parse::<u64>() {
                    clock_mhz = (hz / 1_000_000) as u32;
                }
            }
        }

        let usage_pct = fs::read_to_string(self.device_path.join("gpu_busy_percent"))
            .ok()
            .and_then(|s| s.trim().parse::<f32>().ok())
            .unwrap_or(0.0);

        let vram_used_mb = fs::read_to_string(self.device_path.join("mem_info_vram_used"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| (b / (1024 * 1024)) as u32)
            .unwrap_or(0);

        let vram_total_mb = fs::read_to_string(self.device_path.join("mem_info_vram_total"))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .map(|b| (b / (1024 * 1024)) as u32)
            .unwrap_or(0);

        Ok(GpuTelemetry {
            vendor: "AMD".into(),
            name: self.name.clone(),
            is_active: true,
            is_suspended: false,
            core_temp_c: temp_c,
            clock_mhz,
            usage_pct,
            power_w,
            vram_used_mb,
            vram_total_mb,
        })
    }

    async fn lock_core_clocks(&self, min_mhz: u32, _max_mhz: u32) -> HardwareResult<()> {
        let perf_level_file = self.device_path.join("power_dpm_force_performance_level");
        if !perf_level_file.exists() {
            return Err(HardwareError::UnsupportedCapability(
                CapabilityKind::GpuCoreClockLock,
            ));
        }

        // Set manual or low/high based on requested MHz
        let level = if min_mhz <= 400 {
            "low"
        } else if min_mhz >= 1800 {
            "high"
        } else {
            "manual"
        };

        fs::write(&perf_level_file, level).map_err(HardwareError::Io)?;
        Ok(())
    }

    async fn reset_clocks(&self) -> HardwareResult<()> {
        let perf_level_file = self.device_path.join("power_dpm_force_performance_level");
        if perf_level_file.exists() {
            fs::write(&perf_level_file, "auto").map_err(HardwareError::Io)?;
        }
        Ok(())
    }

    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()> {
        let hwmon = self
            .hwmon_path
            .as_ref()
            .ok_or_else(|| HardwareError::UnsupportedCapability(CapabilityKind::GpuPowerLimit))?;

        let cap_file = hwmon.join("power1_cap");
        if !cap_file.exists() {
            return Err(HardwareError::UnsupportedCapability(
                CapabilityKind::GpuPowerLimit,
            ));
        }

        let uw = (watts as u64) * 1_000_000;
        fs::write(&cap_file, uw.to_string()).map_err(HardwareError::Io)?;
        Ok(())
    }
}
