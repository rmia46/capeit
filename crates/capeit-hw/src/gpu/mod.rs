pub mod amd;
pub mod intel;
pub mod nvidia;

use async_trait::async_trait;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tracing::info;

pub use amd::AmdGpuProvider;
pub use intel::IntelGpuProvider;
pub use nvidia::NvidiaGpuProvider;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{GpuProvider, HardwareProvider, ProviderDescriptor};
use capeit_core::telemetry::GpuTelemetry;

/// Helper function to perform a non-waking check of PCI runtime status.
pub fn check_pci_runtime_status(sysfs_root: &Path, pci_bus_id: &str) -> bool {
    let pci_dir = sysfs_root.join("sys/bus/pci/devices");
    let candidates = [
        pci_dir.join(pci_bus_id).join("power/runtime_status"),
        pci_dir
            .join(format!(
                "0000:{}",
                pci_bus_id.trim_start_matches("00000000:")
            ))
            .join("power/runtime_status"),
        pci_dir
            .join(format!(
                "00000000:{}",
                pci_bus_id.trim_start_matches("0000:")
            ))
            .join("power/runtime_status"),
    ];

    for path in candidates {
        if let Ok(status) = fs::read_to_string(&path) {
            return status.trim() == "suspended";
        }
    }
    false
}

/// Composite GPU provider wrapping discrete and integrated GPUs discovered on the system.
/// Prioritizes discrete GPU (e.g. NVIDIA or dedicated AMD) as primary control target.
#[derive(Debug, Clone)]
pub struct CompositeGpuProvider {
    primary: Arc<dyn GpuProvider>,
    secondary: Option<Arc<dyn GpuProvider>>,
}

impl CompositeGpuProvider {
    /// Constructs a composite provider from explicit primary and optional secondary providers.
    pub fn new(primary: Arc<dyn GpuProvider>, secondary: Option<Arc<dyn GpuProvider>>) -> Self {
        Self { primary, secondary }
    }

    /// Automatically discovers and probes all system GPUs using default `/` sysfs root.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes system GPUs under an explicit sysfs root.
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref();
        let mut dgpu: Option<Arc<dyn GpuProvider>> = None;
        let mut igpu: Option<Arc<dyn GpuProvider>> = None;

        // 1. Probe NVIDIA dGPU
        if let Ok(nvidia) = NvidiaGpuProvider::probe_with_root(root) {
            info!("Found NVIDIA GPU: {}", nvidia.descriptor().name);
            dgpu = Some(Arc::new(nvidia));
        }

        // 2. Probe AMD GPU
        if let Ok(amd) = AmdGpuProvider::probe_with_root(root) {
            info!("Found AMD GPU: {}", amd.descriptor().name);
            if dgpu.is_none() {
                dgpu = Some(Arc::new(amd));
            } else {
                igpu = Some(Arc::new(amd));
            }
        }

        // 3. Probe Intel GPU
        if let Ok(intel) = IntelGpuProvider::probe_with_root(root) {
            info!("Found Intel GPU: {}", intel.descriptor().name);
            if dgpu.is_none() {
                dgpu = Some(Arc::new(intel));
            } else {
                igpu = Some(Arc::new(intel));
            }
        }

        match (dgpu, igpu) {
            (Some(d), i) => Ok(Self {
                primary: d,
                secondary: i,
            }),
            (None, Some(i)) => Ok(Self {
                primary: i,
                secondary: None,
            }),
            (None, None) => Err(HardwareError::NotFound("No compatible GPU detected".into())),
        }
    }

    pub fn primary(&self) -> &Arc<dyn GpuProvider> {
        &self.primary
    }

    pub fn secondary(&self) -> Option<&Arc<dyn GpuProvider>> {
        self.secondary.as_ref()
    }
}

#[async_trait]
impl HardwareProvider for CompositeGpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.primary.descriptor()
    }

    async fn probe(&self) -> HardwareResult<bool> {
        self.primary.probe().await
    }
}

#[async_trait]
impl GpuProvider for CompositeGpuProvider {
    fn is_suspended(&self) -> bool {
        self.primary.is_suspended()
    }

    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry> {
        self.primary.get_telemetry().await
    }

    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()> {
        self.primary.lock_core_clocks(min_mhz, max_mhz).await
    }

    async fn reset_clocks(&self) -> HardwareResult<()> {
        self.primary.reset_clocks().await
    }

    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()> {
        self.primary.set_power_limit_watts(watts).await
    }

    async fn get_power_limit_watts(&self) -> HardwareResult<Option<u32>> {
        self.primary.get_power_limit_watts().await
    }
}
