pub mod sysfs_fast;
pub mod cpu;
pub mod gpu;
pub mod thermal;
pub mod battery;

pub use sysfs_fast::FastSysfsReader;
pub use cpu::LinuxCpuProvider;
pub use gpu::{
    check_pci_runtime_status, AmdGpuProvider, CompositeGpuProvider, IntelGpuProvider,
    NvidiaGpuProvider,
};
pub use thermal::LinuxThermalProvider;
pub use battery::LinuxBatteryProvider;
