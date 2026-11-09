use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use tracing::debug;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, GpuProvider, HardwareProvider, ProviderDescriptor,
};
use capeit_core::telemetry::GpuTelemetry;

/// Intel Graphics provider (integrated UHD/Iris Xe or Arc discrete) via DRM sysfs.
#[derive(Debug)]
pub struct IntelGpuProvider {
    sysfs_root: PathBuf,
    card_path: PathBuf,
    device_path: PathBuf,
    pci_bus_id: Option<String>,
    name: String,
}

impl IntelGpuProvider {
    /// Probes for an Intel GPU on default `/` root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes for an Intel GPU under a custom sysfs root.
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
                            if vendor.trim().eq_ignore_ascii_case("0x8086") {
                                return Self::from_paths(root, card_path, device_path);
                            }
                        }
                    }
                }
            }
        }

        Err(HardwareError::NotFound(
            "No Intel Graphics GPU detected".into(),
        ))
    }

    fn from_paths(root: PathBuf, card_path: PathBuf, device_path: PathBuf) -> HardwareResult<Self> {
        let pci_bus_id = fs::canonicalize(&device_path)
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()));

        let mut name = "Intel Graphics".to_string();
        if let Ok(product) = fs::read_to_string(device_path.join("product_name")) {
            if !product.trim().is_empty() {
                name = product.trim().to_string();
            }
        }

        debug!(
            "Discovered Intel GPU at {:?} (pci: {:?})",
            card_path, pci_bus_id
        );

        Ok(Self {
            sysfs_root: root,
            card_path,
            device_path,
            pci_bus_id,
            name,
        })
    }

    /// Resolves max frequency control file (`gt_max_freq_mhz` or `gt0/max_freq_mhz` or Xe tile).
    fn max_freq_path(&self) -> Option<PathBuf> {
        let candidates = [
            self.card_path.join("gt_max_freq_mhz"),
            self.card_path.join("gt/gt0/max_freq_mhz"),
            self.device_path.join("tile0/gt0/freq0/max_freq"),
        ];
        candidates.into_iter().find(|p| p.exists())
    }

    /// Resolves current/actual frequency file.
    fn act_freq_path(&self) -> Option<PathBuf> {
        let candidates = [
            self.card_path.join("gt_act_freq_mhz"),
            self.card_path.join("gt_cur_freq_mhz"),
            self.card_path.join("gt/gt0/act_freq_mhz"),
            self.device_path.join("tile0/gt0/freq0/act_freq"),
        ];
        candidates.into_iter().find(|p| p.exists())
    }

    /// Resolves min frequency control file.
    fn min_freq_path(&self) -> Option<PathBuf> {
        let candidates = [
            self.card_path.join("gt_min_freq_mhz"),
            self.card_path.join("gt/gt0/min_freq_mhz"),
            self.device_path.join("tile0/gt0/freq0/min_freq"),
        ];
        candidates.into_iter().find(|p| p.exists())
    }

    /// Resolves default/base RP0 frequency.
    fn rp0_freq_path(&self) -> Option<PathBuf> {
        let candidates = [
            self.card_path.join("gt_RP0_freq_mhz"),
            self.card_path.join("gt/gt0/RP0_freq_mhz"),
        ];
        candidates.into_iter().find(|p| p.exists())
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    pub fn card_path(&self) -> &Path {
        &self.card_path
    }
}

#[async_trait]
impl HardwareProvider for IntelGpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = Vec::new();
        if self.max_freq_path().is_some() {
            caps.push(Capability::new(
                CapabilityKind::GpuCoreClockLock,
                AccessMode::ReadWrite,
                "Intel GPU frequency ceiling (gt_max_freq_mhz)",
            ));
        }

        ProviderDescriptor::new("intel-gpu", "Intel DRM sysfs Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.device_path.exists())
    }
}

#[async_trait]
impl GpuProvider for IntelGpuProvider {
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
                vendor: "Intel".into(),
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

        let clock_mhz = self
            .act_freq_path()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u32>().ok())
            .unwrap_or(0);

        Ok(GpuTelemetry {
            vendor: "Intel".into(),
            name: self.name.clone(),
            is_active: true,
            is_suspended: false,
            core_temp_c: 0.0,
            clock_mhz,
            usage_pct: 0.0,
            power_w: 0.0,
            vram_used_mb: 0,
            vram_total_mb: 0,
        })
    }

    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()> {
        let max_path = self.max_freq_path().ok_or_else(|| {
            HardwareError::UnsupportedCapability(CapabilityKind::GpuCoreClockLock)
        })?;

        if let Some(min_path) = self.min_freq_path() {
            let _ = fs::write(min_path, min_mhz.to_string());
        }

        fs::write(max_path, max_mhz.to_string()).map_err(HardwareError::Io)?;
        Ok(())
    }

    async fn reset_clocks(&self) -> HardwareResult<()> {
        let max_path = self.max_freq_path().ok_or_else(|| {
            HardwareError::UnsupportedCapability(CapabilityKind::GpuCoreClockLock)
        })?;

        if let Some(rp0) = self
            .rp0_freq_path()
            .and_then(|p| fs::read_to_string(p).ok())
        {
            let _ = fs::write(max_path, rp0.trim());
        }

        if let Some(min_path) = self.min_freq_path() {
            let rp_n = self.card_path.join("gt_RPn_freq_mhz");
            if let Ok(val) = fs::read_to_string(rp_n) {
                let _ = fs::write(min_path, val.trim());
            }
        }

        Ok(())
    }

    async fn set_power_limit_watts(&self, _watts: u32) -> HardwareResult<()> {
        Err(HardwareError::UnsupportedCapability(
            CapabilityKind::GpuPowerLimit,
        ))
    }
}
