use crate::provider::{BatteryProvider, CpuProvider, GpuProvider, ThermalProvider};
use std::sync::Arc;

/// Central registry maintaining active hardware subsystem providers.
#[derive(Default, Clone, Debug)]
pub struct ProviderRegistry {
    pub cpu: Option<Arc<dyn CpuProvider>>,
    pub gpu: Option<Arc<dyn GpuProvider>>,
    pub thermal: Option<Arc<dyn ThermalProvider>>,
    pub battery: Option<Arc<dyn BatteryProvider>>,
}

impl ProviderRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_cpu(mut self, cpu: Arc<dyn CpuProvider>) -> Self {
        self.cpu = Some(cpu);
        self
    }

    pub fn with_gpu(mut self, gpu: Arc<dyn GpuProvider>) -> Self {
        self.gpu = Some(gpu);
        self
    }

    pub fn with_thermal(mut self, thermal: Arc<dyn ThermalProvider>) -> Self {
        self.thermal = Some(thermal);
        self
    }

    pub fn with_battery(mut self, battery: Arc<dyn BatteryProvider>) -> Self {
        self.battery = Some(battery);
        self
    }

    pub fn has_cpu(&self) -> bool {
        self.cpu.is_some()
    }

    pub fn has_gpu(&self) -> bool {
        self.gpu.is_some()
    }

    pub fn has_thermal(&self) -> bool {
        self.thermal.is_some()
    }

    pub fn has_battery(&self) -> bool {
        self.battery.is_some()
    }
}
