use async_trait::async_trait;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::enums::device::GpuLockedClocksSetting;
use nvml_wrapper::Nvml;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, GpuProvider, HardwareProvider, ProviderDescriptor,
};
use capeit_core::telemetry::GpuTelemetry;

/// NVIDIA discrete GPU provider using dynamic runtime NVML FFI with zero-wakeup RTD3 checks.
pub struct NvidiaGpuProvider {
    sysfs_root: PathBuf,
    pci_bus_id: String,
    nvml: Option<Nvml>,
    name: String,
    last_known_temp: AtomicU32,
}

impl std::fmt::Debug for NvidiaGpuProvider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NvidiaGpuProvider")
            .field("sysfs_root", &self.sysfs_root)
            .field("pci_bus_id", &self.pci_bus_id)
            .field("has_nvml", &self.nvml.is_some())
            .field("name", &self.name)
            .field(
                "last_known_temp",
                &self.last_known_temp.load(Ordering::Relaxed),
            )
            .finish()
    }
}

impl NvidiaGpuProvider {
    /// Attempts to probe an NVIDIA GPU on the system using default `/` sysfs root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes for an NVIDIA GPU with an explicit sysfs root.
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref().to_path_buf();
        let bus_id = Self::find_nvidia_pci_bus(&root).unwrap_or_else(|| "0000:01:00.0".to_string());

        Self::probe_with_bus_id_and_root(root, &bus_id)
    }

    /// Helper to look up NVML Device instance using PCI bus ID variants or fallback index 0.
    fn get_device<'a>(
        &self,
        nvml: &'a Nvml,
    ) -> Result<nvml_wrapper::Device<'a>, nvml_wrapper::error::NvmlError> {
        let bus = self.pci_bus_id.as_str();
        if let Ok(dev) = nvml.device_by_pci_bus_id(bus) {
            return Ok(dev);
        }
        let prefixed = format!("0000{}", bus);
        if let Ok(dev) = nvml.device_by_pci_bus_id(prefixed.as_str()) {
            return Ok(dev);
        }
        nvml.device_by_index(0)
    }

    /// Creates provider for a specific PCI bus ID and sysfs root.
    pub fn probe_with_bus_id_and_root(
        sysfs_root: PathBuf,
        pci_bus_id: &str,
    ) -> HardwareResult<Self> {
        let nvml = Nvml::init().ok();
        let mut name = "NVIDIA GeForce GPU".to_string();

        let provider = Self {
            sysfs_root,
            pci_bus_id: pci_bus_id.to_string(),
            nvml: None,
            name: String::new(),
            last_known_temp: AtomicU32::new(0),
        };

        if let Some(ref n) = nvml {
            if let Ok(dev) = provider.get_device(n) {
                if let Ok(dev_name) = dev.name() {
                    name = dev_name;
                }
            }
        }

        debug!(
            "Initialized NvidiaGpuProvider for PCI {} (name: {})",
            pci_bus_id, name
        );

        Ok(Self {
            sysfs_root: provider.sysfs_root,
            pci_bus_id: provider.pci_bus_id,
            nvml,
            name,
            last_known_temp: AtomicU32::new(0),
        })
    }

    /// Searches sysfs `/sys/bus/pci/devices` for vendor `0x10de` (NVIDIA).
    fn find_nvidia_pci_bus(root: &Path) -> Option<String> {
        let pci_dir = root.join("sys/bus/pci/devices");
        if !pci_dir.is_dir() {
            return None;
        }

        if let Ok(entries) = fs::read_dir(pci_dir) {
            for entry in entries.flatten() {
                let vendor_path = entry.path().join("vendor");
                if let Ok(vendor) = fs::read_to_string(vendor_path) {
                    if vendor.trim().eq_ignore_ascii_case("0x10de") {
                        return Some(entry.file_name().to_string_lossy().to_string());
                    }
                }
            }
        }
        None
    }

    /// Helper to find the sysfs path to runtime_status.
    fn runtime_status_path(&self) -> PathBuf {
        let pci_dir = self.sysfs_root.join("sys/bus/pci/devices");
        let direct = pci_dir.join(&self.pci_bus_id).join("power/runtime_status");
        if direct.exists() {
            return direct;
        }

        // Try format differences: "0000:01:00.0" vs "00000000:01:00.0"
        if self.pci_bus_id.starts_with("00000000:") {
            let short = format!("0000:{}", &self.pci_bus_id[9..]);
            let short_path = pci_dir.join(short).join("power/runtime_status");
            if short_path.exists() {
                return short_path;
            }
        } else if self.pci_bus_id.starts_with("0000:") {
            let long = format!("00000000:{}", &self.pci_bus_id[5..]);
            let long_path = pci_dir.join(long).join("power/runtime_status");
            if long_path.exists() {
                return long_path;
            }
        }

        direct
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    pub fn pci_bus_id(&self) -> &str {
        &self.pci_bus_id
    }
}

#[async_trait]
impl HardwareProvider for NvidiaGpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = vec![
            Capability::new(
                CapabilityKind::GpuCoreClockLock,
                AccessMode::ReadWrite,
                "Lock GPU core clock frequency range in MHz",
            ),
            Capability::new(
                CapabilityKind::GpuPowerLimit,
                AccessMode::ReadWrite,
                "Set total graphics power limit (TGP) in Watts",
            ),
        ];

        if self.nvml.is_some() {
            caps.push(Capability::new(
                CapabilityKind::GpuTargetTemperature,
                AccessMode::ReadOnly,
                "Query GPU temperature via NVML",
            ));
        }

        ProviderDescriptor::new("nvidia-gpu", "NVIDIA NVML Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.nvml.is_some() || self.runtime_status_path().exists())
    }
}

#[async_trait]
impl GpuProvider for NvidiaGpuProvider {
    fn is_suspended(&self) -> bool {
        let path = self.runtime_status_path();
        if let Ok(status) = fs::read_to_string(&path) {
            return status.trim() == "suspended";
        }
        false
    }

    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry> {
        // Zero-wakeup check: Never invoke NVML while GPU is asleep in D3cold
        if self.is_suspended() {
            let cached_temp = self.last_known_temp.load(Ordering::Relaxed) as f32;
            return Ok(GpuTelemetry {
                vendor: "NVIDIA".into(),
                name: self.name.clone(),
                is_active: false,
                is_suspended: true,
                core_temp_c: cached_temp,
                clock_mhz: 0,
                usage_pct: 0.0,
                power_w: 0.0,
                vram_used_mb: 0,
                vram_total_mb: 0,
            });
        }

        let nvml = match &self.nvml {
            Some(n) => n,
            None => {
                return Ok(GpuTelemetry {
                    vendor: "NVIDIA".into(),
                    name: self.name.clone(),
                    is_active: false,
                    is_suspended: false,
                    core_temp_c: 0.0,
                    clock_mhz: 0,
                    usage_pct: 0.0,
                    power_w: 0.0,
                    vram_used_mb: 0,
                    vram_total_mb: 0,
                });
            }
        };

        let device = self
            .get_device(nvml)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;

        let temp = device.temperature(TemperatureSensor::Gpu).unwrap_or(0);
        self.last_known_temp.store(temp, Ordering::Relaxed);

        let clocks = device.clock_info(Clock::Graphics).unwrap_or(0);
        let util = device
            .utilization_rates()
            .map(|u| u.gpu as f32)
            .unwrap_or(0.0);
        let power_w = device
            .power_usage()
            .map(|mw| mw as f32 / 1000.0)
            .unwrap_or(0.0);
        let mem = device.memory_info().ok();

        Ok(GpuTelemetry {
            vendor: "NVIDIA".into(),
            name: self.name.clone(),
            is_active: true,
            is_suspended: false,
            core_temp_c: temp as f32,
            clock_mhz: clocks,
            usage_pct: util,
            power_w,
            vram_used_mb: mem
                .as_ref()
                .map(|m| (m.used / (1024 * 1024)) as u32)
                .unwrap_or(0),
            vram_total_mb: mem
                .as_ref()
                .map(|m| (m.total / (1024 * 1024)) as u32)
                .unwrap_or(0),
        })
    }

    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()> {
        let nvml = self
            .nvml
            .as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;

        let mut device = self
            .get_device(nvml)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;

        device
            .set_gpu_locked_clocks(GpuLockedClocksSetting::Numeric {
                min_clock_mhz: min_mhz,
                max_clock_mhz: max_mhz,
            })
            .map_err(|e| HardwareError::DriverError(format!("NVML locked clocks error: {}", e)))?;

        Ok(())
    }

    async fn reset_clocks(&self) -> HardwareResult<()> {
        let nvml = self
            .nvml
            .as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;

        let mut device = self
            .get_device(nvml)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;

        device
            .reset_gpu_locked_clocks()
            .map_err(|e| HardwareError::DriverError(format!("NVML reset clocks error: {}", e)))?;

        Ok(())
    }

    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()> {
        let nvml = self
            .nvml
            .as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;

        let mut device = self
            .get_device(nvml)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;

        let target_mw = watts * 1000;
        let constraints = device.power_management_limit_constraints().map_err(|e| {
            HardwareError::DriverError(format!("NVML power constraints error: {}", e))
        })?;

        let clamped = target_mw.clamp(constraints.min_limit, constraints.max_limit);
        device.set_power_management_limit(clamped).map_err(|e| {
            HardwareError::DriverError(format!("NVML set power limit error: {}", e))
        })?;

        Ok(())
    }

    async fn get_power_limit_watts(&self) -> HardwareResult<Option<u32>> {
        if self.is_suspended() {
            return Ok(None);
        }
        let nvml = match &self.nvml {
            Some(n) => n,
            None => return Ok(None),
        };
        if let Ok(device) = self.get_device(nvml) {
            if let Ok(limit_mw) = device.power_management_limit() {
                return Ok(Some(limit_mw / 1000));
            }
        }
        Ok(None)
    }
}
