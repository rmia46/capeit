use std::sync::Arc;
use async_trait::async_trait;
use capeit_core::error::HardwareResult;
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, CpuProvider, HardwareProvider, ProviderDescriptor,
};
use capeit_core::registry::ProviderRegistry;

#[derive(Debug)]
struct MockCpuProvider {
    descriptor: ProviderDescriptor,
}

#[async_trait]
impl HardwareProvider for MockCpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        self.descriptor.clone()
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(true)
    }
}

#[async_trait]
impl CpuProvider for MockCpuProvider {
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>> {
        Ok(vec![2400, 2400, 2400, 2400])
    }

    async fn set_max_frequency(&self, _mhz: u32) -> HardwareResult<()> {
        Ok(())
    }

    async fn set_governor(&self, _governor: &str) -> HardwareResult<()> {
        Ok(())
    }

    async fn get_energy_performance_preference(&self) -> HardwareResult<String> {
        Ok("balance_performance".to_string())
    }

    async fn set_energy_performance_preference(&self, _epp: &str) -> HardwareResult<()> {
        Ok(())
    }

    async fn set_turbo_enabled(&self, _enabled: bool) -> HardwareResult<()> {
        Ok(())
    }

    async fn set_power_limits_watts(&self, _pl1: u32, _pl2: u32) -> HardwareResult<()> {
        Ok(())
    }

    async fn get_package_power_watts(&self) -> HardwareResult<f32> {
        Ok(28.5)
    }

    async fn set_e_cores_online(&self, _enabled: bool) -> HardwareResult<()> {
        Ok(())
    }
}

#[tokio::test]
async fn test_provider_registry_and_cpu_provider() {
    let desc = ProviderDescriptor::new(
        "test_cpu",
        "Test CPU Driver",
        vec![
            Capability::new(
                CapabilityKind::CpuMaxFrequency,
                AccessMode::ReadWrite,
                "CPU Max Frequency scaling",
            ),
            Capability::new(
                CapabilityKind::CpuGovernor,
                AccessMode::ReadWrite,
                "CPU Scaling Governor",
            ),
        ],
    );

    let cpu = Arc::new(MockCpuProvider { descriptor: desc });
    let registry = ProviderRegistry::new().with_cpu(cpu.clone());

    assert!(registry.has_cpu());
    assert!(!registry.has_gpu());
    assert!(!registry.has_thermal());
    assert!(!registry.has_battery());

    let cpu_ref = registry.cpu.as_ref().unwrap();
    assert!(cpu_ref.probe().await.unwrap());
    assert_eq!(cpu_ref.get_package_power_watts().await.unwrap(), 28.5);

    let freqs = cpu_ref.get_frequencies().await.unwrap();
    assert_eq!(freqs.len(), 4);
}

#[test]
fn test_capability_serde_roundtrip() {
    let cap = Capability::new(
        CapabilityKind::GpuCoreClockLock,
        AccessMode::ReadWrite,
        "NVIDIA Core Clock Manual Locking",
    );

    let json = serde_json::to_string(&cap).expect("serialize");
    let deserialized: Capability = serde_json::from_str(&json).expect("deserialize");
    assert_eq!(cap, deserialized);
}
