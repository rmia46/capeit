//! Core hardware abstraction traits, capability models, safety validators,
//! and profile schemas for the CapeIt hardware management suite.

#![allow(clippy::double_must_use)]

pub mod error;
pub mod profile;
pub mod provider;
pub mod registry;
pub mod safety;
pub mod telemetry;

pub use error::{HardwareError, HardwareResult, ValidationError};
pub use profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ProfileSet, ThermalProfileConfig,
};
pub use provider::{
    AccessMode, BatteryProvider, Capability, CapabilityKind, CpuProvider, GpuProvider,
    HardwareProvider, ProviderDescriptor, ThermalProvider,
};
pub use registry::ProviderRegistry;
pub use safety::{SafeCpuClock, SafeWatts};
pub use telemetry::{
    BatteryTelemetry, CurvePoint, FanCurve, FanDevice, FanMode, GpuTelemetry, PlatformProfileInfo,
    SensorReading, TelemetrySnapshot,
};
