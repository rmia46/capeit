# CapeIt 1.0 — Hardware Abstraction Layer (HAL)

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Design Goals

Linux hardware control cannot assume identical hardware or static control paths across systems. The CapeIt Hardware Abstraction Layer (HAL) provides:
1. **Dynamic Registration:** Providers are probed and initialized at runtime. If a subsystem (e.g. discrete GPU or battery charge thresholds) is absent, the provider gracefully reports unsupported without failing daemon startup.
2. **Capability Reflection:** Every provider explicitly declares its supported capabilities and access modes (Read-Only vs Read-Write).
3. **Decoupled Actuation:** Domain logic in `capeitd` targets abstract traits (`CpuProvider`, `GpuProvider`, `ThermalProvider`, `BatteryProvider`), isolating the daemon from driver-specific sysfs paths or vendor C APIs.

---

## 2. Core Traits Architecture (`capeit-core`)

```mermaid
classDiagram
    class HardwareProvider {
        <<trait>>
        +descriptor() ProviderDescriptor
        +probe() HardwareResult~bool~
    }

    class CpuProvider {
        <<trait>>
        +get_frequencies() HardwareResult~Vec~u32~~
        +set_max_frequency(mhz) HardwareResult~()~
        +set_governor(name) HardwareResult~()~
        +get_epp() HardwareResult~String~
        +set_epp(epp) HardwareResult~()~
        +set_power_limits(pl1, pl2) HardwareResult~()~
        +set_e_cores_online(enable) HardwareResult~()~
    }

    class GpuProvider {
        <<trait>>
        +is_suspended() bool
        +get_telemetry() HardwareResult~GpuTelemetry~
        +lock_core_clocks(min_mhz, max_mhz) HardwareResult~()~
        +reset_clocks() HardwareResult~()~
        +set_power_limit(watts) HardwareResult~()~
    }

    class ThermalProvider {
        <<trait>>
        +get_temperatures() HardwareResult~Vec~SensorReading~~
        +get_platform_profile() HardwareResult~PlatformProfileInfo~
        +set_platform_profile(name) HardwareResult~()~
        +get_fan_speeds() HardwareResult~Vec~FanDevice~~
    }

    class BatteryProvider {
        <<trait>>
        +get_telemetry() HardwareResult~BatteryTelemetry~
        +is_ac_connected() HardwareResult~bool~
        +set_charge_threshold(end_pct) HardwareResult~()~
    }

    HardwareProvider <|-- CpuProvider
    HardwareProvider <|-- GpuProvider
    HardwareProvider <|-- ThermalProvider
    HardwareProvider <|-- BatteryProvider
```

---

## 3. Concrete Rust Trait Definitions

```rust
// crates/capeit-core/src/provider.rs
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use crate::error::HardwareResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CapabilityKind {
    CpuMaxFrequency,
    CpuMinFrequency,
    CpuGovernor,
    CpuEnergyPerformancePreference,
    CpuTurboBoost,
    CpuPackagePowerPl1,
    CpuPackagePowerPl2,
    CpuCoreOnlineOffline,
    GpuCoreClockLock,
    GpuPowerLimit,
    GpuTargetTemperature,
    PlatformProfile,
    FanSpeedMonitoring,
    FanSpeedManualOverride,
    BatteryChargeThreshold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessMode {
    ReadOnly,
    ReadWrite,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    pub kind: CapabilityKind,
    pub mode: AccessMode,
    pub description: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub id: &'static str,
    pub name: &'static str,
    pub capabilities: Vec<Capability>,
}

#[async_trait]
pub trait HardwareProvider: Send + Sync + Debug {
    fn descriptor(&self) -> ProviderDescriptor;
    async fn probe(&self) -> HardwareResult<bool>;
}
```

### 3.1 `CpuProvider`
```rust
#[async_trait]
pub trait CpuProvider: HardwareProvider {
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>>; // MHz per policy
    async fn set_max_frequency(&self, mhz: u32) -> HardwareResult<()>;
    async fn set_governor(&self, governor: &str) -> HardwareResult<()>;
    async fn get_energy_performance_preference(&self) -> HardwareResult<String>;
    async fn set_energy_performance_preference(&self, epp: &str) -> HardwareResult<()>;
    async fn set_turbo_enabled(&self, enabled: bool) -> HardwareResult<()>;
    async fn set_power_limits_watts(&self, pl1: u32, pl2: u32) -> HardwareResult<()>;
    async fn get_package_power_watts(&self) -> HardwareResult<f32>;
    async fn set_e_cores_online(&self, enabled: bool) -> HardwareResult<()>;
}
```

### 3.2 `GpuProvider`
```rust
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct GpuTelemetry {
    pub vendor: String,
    pub name: String,
    pub is_active: bool,
    pub is_suspended: bool,
    pub core_temp_c: f32,
    pub clock_mhz: u32,
    pub usage_pct: f32,
    pub power_w: f32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,
}

#[async_trait]
pub trait GpuProvider: HardwareProvider {
    fn is_suspended(&self) -> bool;
    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry>;
    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()>;
    async fn reset_clocks(&self) -> HardwareResult<()>;
    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()>;
}
```

### 3.3 `ThermalProvider`
```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SensorReading {
    pub label: String,
    pub temp_c: f32,
    pub is_critical: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlatformProfileInfo {
    pub current: String,
    pub available: Vec<String>,
    pub supported: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FanDevice {
    pub index: usize,
    pub label: String,
    pub current_rpm: u32,
    pub is_controllable: bool,
}

#[async_trait]
pub trait ThermalProvider: HardwareProvider {
    async fn get_sensor_readings(&self) -> HardwareResult<Vec<SensorReading>>;
    async fn get_platform_profile(&self) -> HardwareResult<PlatformProfileInfo>;
    async fn set_platform_profile(&self, profile: &str) -> HardwareResult<()>;
    async fn get_fan_devices(&self) -> HardwareResult<Vec<FanDevice>>;
}
```

### 3.4 `BatteryProvider`
```rust
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BatteryTelemetry {
    pub present: bool,
    pub status: String,
    pub capacity_pct: u8,
    pub power_w: f32,
    pub health_pct: f32,
    pub cycle_count: u32,
    pub charge_threshold_end: Option<u8>,
    pub supports_charge_control: bool,
}

#[async_trait]
pub trait BatteryProvider: HardwareProvider {
    async fn is_ac_connected(&self) -> HardwareResult<bool>;
    async fn get_battery_telemetry(&self) -> HardwareResult<BatteryTelemetry>;
    async fn set_charge_threshold(&self, stop_pct: u8) -> HardwareResult<()>;
}
```

---

## 4. Provider Registry & Lifecycle

The `ProviderRegistry` holds active references to discovered providers wrapped in `Arc`:

```rust
// crates/capeit-core/src/registry.rs
use std::sync::Arc;
use crate::provider::{CpuProvider, GpuProvider, ThermalProvider, BatteryProvider};

#[derive(Default, Clone)]
pub struct ProviderRegistry {
    pub cpu: Option<Arc<dyn CpuProvider>>,
    pub gpu: Option<Arc<dyn GpuProvider>>,
    pub thermal: Option<Arc<dyn ThermalProvider>>,
    pub battery: Option<Arc<dyn BatteryProvider>>,
}
```

At startup, the discovery routine initializes available implementations from `capeit-hw`:
- `LinuxCpuProvider` (discovers Intel P-State / AMD P-State, sysfs cpufreq, RAPL domains, and Hybrid PMU).
- `NvidiaGpuProvider` (initializes `nvml-wrapper`, detects PCI bus ID for non-waking RTD3 check).
- `AmdGpuProvider` (detects AMD DRM sysfs and hwmon power caps).
- `LinuxThermalProvider` (detects `/sys/firmware/acpi/platform_profile` and parses hwmon sensors/fans).
- `LinuxBatteryProvider` (scans `/sys/class/power_supply` for Mains AC and battery charge thresholds).

If any provider fails its pre-flight probe, it is omitted from the registry without halting daemon execution.
