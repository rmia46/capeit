use crate::error::{HardwareError, HardwareResult};
use crate::telemetry::{
    BatteryTelemetry, FanCurve, FanDevice, GpuTelemetry, PlatformProfileInfo, SensorReading,
};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::fmt::Debug;

/// Specific hardware control or sensor capability types recognized by CapeIt.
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
    FanSpeedControl,
    FanCurveControl,
    BatteryChargeThreshold,
}

/// Permitted access level for a given hardware capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AccessMode {
    ReadOnly,
    ReadWrite,
}

/// Representation of a single hardware control or observation feature.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capability {
    pub kind: CapabilityKind,
    pub mode: AccessMode,
    pub description: String,
}

impl Capability {
    pub fn new(kind: CapabilityKind, mode: AccessMode, description: impl Into<String>) -> Self {
        Self {
            kind,
            mode,
            description: description.into(),
        }
    }
}

/// Metadata descriptor identifying a hardware provider and its exposed capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderDescriptor {
    pub id: String,
    pub name: String,
    pub capabilities: Vec<Capability>,
}

impl ProviderDescriptor {
    pub fn new(
        id: impl Into<String>,
        name: impl Into<String>,
        capabilities: Vec<Capability>,
    ) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            capabilities,
        }
    }
}

/// Base trait implemented by all hardware subsystem providers.
#[async_trait]
pub trait HardwareProvider: Send + Sync + Debug {
    fn descriptor(&self) -> ProviderDescriptor;
    async fn probe(&self) -> HardwareResult<bool>;
}

/// Abstract CPU frequency, governor, EPP, and powercap interface.
#[async_trait]
pub trait CpuProvider: HardwareProvider {
    /// Retrieve current clock frequencies in MHz for all detected CPU policy domains.
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>>;

    /// Set upper clock frequency boundary in MHz across all CPU policies.
    async fn set_max_frequency(&self, mhz: u32) -> HardwareResult<()>;

    /// Apply cpufreq scaling governor (e.g. "powersave", "performance").
    async fn set_governor(&self, governor: &str) -> HardwareResult<()>;

    /// Query current Energy Performance Preference hint.
    async fn get_energy_performance_preference(&self) -> HardwareResult<String>;

    /// Set Energy Performance Preference hint (e.g. "power", "balance_performance", "performance").
    async fn set_energy_performance_preference(&self, epp: &str) -> HardwareResult<()>;

    /// Enable or disable CPU Turbo Boost across all cores.
    async fn set_turbo_enabled(&self, enabled: bool) -> HardwareResult<()>;

    /// Set dual RAPL package power limits in Watts (PL1 sustained, PL2 burst).
    async fn set_power_limits_watts(&self, pl1: u32, pl2: u32) -> HardwareResult<()>;

    /// Measure instantaneous package power consumption in Watts.
    async fn get_package_power_watts(&self) -> HardwareResult<f32>;

    /// Set Intel Hybrid Architecture Efficiency cores online or offline.
    async fn set_e_cores_online(&self, enabled: bool) -> HardwareResult<()>;

    /// Query current maximum frequency limit in MHz.
    async fn get_max_frequency(&self) -> HardwareResult<Option<u32>> {
        Ok(None)
    }

    /// Query current cpufreq scaling governor.
    async fn get_governor(&self) -> HardwareResult<Option<String>> {
        Ok(None)
    }

    /// Query current CPU Turbo Boost state.
    async fn get_turbo_enabled(&self) -> HardwareResult<Option<bool>> {
        Ok(None)
    }

    /// Query current RAPL package power limits in Watts (PL1, PL2).
    async fn get_power_limits_watts(&self) -> HardwareResult<Option<(u32, u32)>> {
        Ok(None)
    }

    /// Query whether Intel Hybrid Architecture Efficiency cores are online.
    async fn get_e_cores_online(&self) -> HardwareResult<Option<bool>> {
        Ok(None)
    }
}

/// Abstract discrete/integrated GPU telemetry and clock management interface.
#[async_trait]
pub trait GpuProvider: HardwareProvider {
    /// Query whether GPU is currently sleeping in low-power PCIe D3cold state.
    fn is_suspended(&self) -> bool;

    /// Retrieve full GPU metrics snapshot without waking up suspended hardware.
    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry>;

    /// Lock core clocks within explicit MHz boundaries.
    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()>;

    /// Reset locked clocks back to driver-managed default dynamic boost curve.
    async fn reset_clocks(&self) -> HardwareResult<()>;

    /// Set maximum GPU total board power / TGP in Watts.
    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()>;

    /// Query current GPU total board power limit in Watts.
    async fn get_power_limit_watts(&self) -> HardwareResult<Option<u32>> {
        Ok(None)
    }
}

/// Abstract platform thermal profiles, hwmon temperatures, and fan speeds.
#[async_trait]
pub trait ThermalProvider: HardwareProvider {
    /// Retrieve real-time temperatures across available hwmon thermal sensors.
    async fn get_sensor_readings(&self) -> HardwareResult<Vec<SensorReading>>;

    /// Query current ACPI platform profile state and supported options.
    async fn get_platform_profile(&self) -> HardwareResult<PlatformProfileInfo>;

    /// Set active ACPI platform profile (e.g. "quiet", "balanced", "performance").
    async fn set_platform_profile(&self, profile: &str) -> HardwareResult<()>;

    /// Retrieve RPM speeds and status of detected cooling fans.
    async fn get_fan_devices(&self) -> HardwareResult<Vec<FanDevice>>;

    /// Set manual fan speed percentage (0..100) on a specific fan.
    async fn set_fan_speed(&self, _fan_index: usize, _speed_pct: u8) -> HardwareResult<()> {
        Err(HardwareError::Unsupported(
            "Fan speed control not supported by provider".into(),
        ))
    }

    /// Restore automated / firmware fan speed control on a specific fan.
    async fn set_fan_auto(&self, _fan_index: usize) -> HardwareResult<()> {
        Err(HardwareError::Unsupported(
            "Fan speed control not supported by provider".into(),
        ))
    }

    /// Configure dynamic temperature-driven fan curve for a cooling fan.
    async fn set_fan_curve(&self, _curve: &FanCurve) -> HardwareResult<()> {
        Err(HardwareError::Unsupported(
            "Fan curve control not supported by provider".into(),
        ))
    }

    /// Retrieve dynamic fan curves currently registered for cooling fans.
    async fn get_fan_curves(&self) -> HardwareResult<Vec<FanCurve>> {
        Ok(Vec::new())
    }
}

/// Abstract battery power status, capacity, and charge threshold interface.
#[async_trait]
pub trait BatteryProvider: HardwareProvider {
    /// Check whether external AC power adapter is currently connected.
    async fn is_ac_connected(&self) -> HardwareResult<bool>;

    /// Read comprehensive battery capacity, power draw, and health telemetry.
    async fn get_battery_telemetry(&self) -> HardwareResult<BatteryTelemetry>;

    /// Configure battery charge stop threshold percentage (e.g. 80% conservation mode).
    async fn set_charge_threshold(&self, stop_pct: u8) -> HardwareResult<()>;
}
