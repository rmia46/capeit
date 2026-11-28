# CapeIt 1.0 — Native GPU Management & Hybrid Power Architecture

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Executive Summary & Critical Battery Discovery

In CapeIt v0.2.8, GPU telemetry was gathered via periodic subprocess execution:
```rust
Command::new("nvidia-smi").args(["--query-gpu=...", "--format=csv,..."]).output()
```
### The Runtime D3 (D3cold) Wakeup Catastrophe
On hybrid graphics laptops (e.g. Intel UHD / AMD Radeon 780M + NVIDIA RTX dGPU), the discrete GPU enters low-power **D3cold (power suspended)** when idle, consuming approximately 0.0W to 0.5W.
Executing `nvidia-smi` every second unconditionally opens `/dev/nvidiactl` and `/dev/nvidia0`. This forces the kernel PCIe driver to power up the dGPU into **D0 (active)** state. The card never reaches its idle timeout (1–5 seconds) to enter sleep.
- **Power Impact:** Wastes **10W to 25W** of continuous electrical power.
- **Battery Impact:** Reduces an 8-hour laptop battery runtime to under 2 hours.

CapeIt 1.0 completely eliminates this failure through a **Zero-Wakeup Polling State Machine** and **in-process NVML FFI**.

```mermaid
flowchart TD
    Tick["1-Second Telemetry Tick"] --> PreFlight{"Read PCI sysfs:\n/sys/bus/pci/devices/<BUS>/power/runtime_status"}
    PreFlight -->|"suspended"| LowPower["DO NOT TOUCH GPU DRIVERS!\nReturn [SUSPENDED] State\nClocks: 0 MHz | Power: 0W | Usage: 0%"]
    PreFlight -->|"active"| Awake["Execute Fast In-Process NVML Query (<50µs)\nReturn Live Clocks, Power, Temp & VRAM"]
```

---

## 2. Multi-Vendor GPU Architecture

### 2.1 NVIDIA Management via `nvml-wrapper`
CapeIt integrates with `libnvidia-ml.so` using the `nvml-wrapper` Rust crate:
- **Dynamic FFI Binding:** `Nvml::init()` uses `libloading` at runtime. If proprietary NVIDIA drivers are not installed, the call returns an error and CapeIt gracefully marks NVIDIA capabilities as `Unsupported` without failing.
- **Query Latency:** In-process FFI queries take **15–50 microseconds**, compared to 20–50 milliseconds for `nvidia-smi` subprocess spawning (~1,000x faster).
- **Clock Frequency Locking:** Uses `nvmlDeviceSetGpuLockedClocks(min_mhz, max_mhz)`. The legacy `setApplicationsClocks` API is officially deprecated on modern mobile GeForce GPUs (Ampere/Ada Lovelace) and returns errors.
- **Power Capping (TGP):** Sets power envelope in milliwatts via `nvmlDeviceSetPowerManagementLimit(limit_mw)`. CapeIt queries `nvmlDeviceGetPowerManagementLimitConstraints(&min, &max)` and strictly clamps values to prevent driver errors.

### 2.2 Laptop Fan Reality on Discrete GPUs
On desktop graphics cards, NVML exposes fan tachometer and direct PWM controls.
On **laptops**, `nvmlDeviceGetFanSpeed` returns `NVML_ERROR_NOT_SUPPORTED`. Laptop fans cool shared heatpipes across both CPU and GPU dies and are hardwired to the motherboard's **Embedded Controller (EC)** and ACPI thermal zone tables. CapeIt 1.0 reflects this reality: GPU fan sliders are never rendered for mobile dGPUs. Fan curves are managed via ACPI `platform_profile` and OEM platform drivers.

### 2.3 AMD Radeon Graphics (Discrete & APU)
AMD GPUs are managed natively via Linux DRM sysfs and `hwmon`:
- **Performance Levels:** `/sys/class/drm/card<N>/device/power_dpm_force_performance_level` (`auto`, `low`, `high`, `manual`).
- **Power Profile Modes:** `/sys/class/drm/card<N>/device/pp_power_profile_mode` (presets: `3D_FULL_SCREEN`, `POWER_SAVING`, `COMPUTE`).
- **Package Power Caps:** `/sys/class/drm/card<N>/device/hwmon/hwmon*/power1_cap` (value in microwatts).
- **Mobile OverDrive Notice:** On mobile RDNA2/RDNA3 laptops (e.g. RX 6800M), manual voltage/clock tables (`pp_od_clk_voltage`) are locked by SMU firmware to protect **AMD SmartShift** dynamic power budget sharing. CapeIt operates via DPM levels and power caps.

### 2.4 Intel Graphics (Integrated & Arc Discrete)
- **Clock Limits:**
  - `i915` driver: `/sys/class/drm/card<N>/gt_max_freq_mhz`
  - `xe` driver: `/sys/class/drm/card<N>/device/tile0/gt0/freq0/max_freq`
- **Telemetry:** Real-time operating clock via `gt_act_freq_mhz` or `act_freq`.

---

## 3. Concrete Rust Driver Implementation (`NvidiaGpuProvider`)

```rust
// crates/capeit-hw/src/gpu/nvidia.rs
use std::fs;
use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, GpuLockedClocksSetting, TemperatureSensor};
use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    Capability, CapabilityKind, AccessMode, ProviderDescriptor, 
    HardwareProvider, GpuProvider, GpuTelemetry
};

#[derive(Debug)]
pub struct NvidiaGpuProvider {
    pci_bus_id: String,
    nvml: Option<Nvml>,
    name: String,
    last_known_temp: f32,
}

impl NvidiaGpuProvider {
    pub fn probe(pci_bus_id: &str) -> HardwareResult<Self> {
        let nvml = Nvml::init().ok();
        let name = if let Some(ref n) = nvml {
            n.device_by_pci_bus_id(pci_bus_id)
                .and_then(|d| d.name())
                .unwrap_or_else(|_| "NVIDIA GeForce GPU".into())
        } else {
            "NVIDIA GPU (Driver Inactive)".into()
        };

        Ok(Self {
            pci_bus_id: pci_bus_id.to_string(),
            nvml,
            name,
            last_known_temp: 0.0,
        })
    }
}

#[async_trait::async_trait]
impl HardwareProvider for NvidiaGpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let caps = vec![
            Capability { kind: CapabilityKind::GpuCoreClockLock, mode: AccessMode::ReadWrite, description: "Lock GPU core clock frequency range" },
            Capability { kind: CapabilityKind::GpuPowerLimit, mode: AccessMode::ReadWrite, description: "Set total graphics power limit (TGP)" },
        ];
        ProviderDescriptor { id: "nvidia-gpu", name: "NVIDIA NVML Provider", capabilities: caps }
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.nvml.is_some())
    }
}

#[async_trait::async_trait]
impl GpuProvider for NvidiaGpuProvider {
    fn is_suspended(&self) -> bool {
        let path = format!("/sys/bus/pci/devices/{}/power/runtime_status", self.pci_bus_id);
        if let Ok(status) = fs::read_to_string(&path) {
            return status.trim() == "suspended";
        }
        false
    }

    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry> {
        if self.is_suspended() {
            return Ok(GpuTelemetry {
                vendor: "NVIDIA".into(),
                name: self.name.clone(),
                is_active: false,
                is_suspended: true,
                core_temp_c: self.last_known_temp,
                clock_mhz: 0,
                usage_pct: 0.0,
                power_w: 0.0,
                vram_used_mb: 0,
                vram_total_mb: 0,
            });
        }

        let nvml = self.nvml.as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;
        let device = nvml.device_by_pci_bus_id(&self.pci_bus_id)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;

        let temp = device.temperature(TemperatureSensor::Gpu).unwrap_or(0) as f32;
        let clocks = device.clock_info(Clock::Graphics).unwrap_or(0);
        let util = device.utilization_rates().map(|u| u.gpu as f32).unwrap_or(0.0);
        let power_w = device.power_usage().map(|mw| mw as f32 / 1000.0).unwrap_or(0.0);
        let mem = device.memory_info().ok();

        Ok(GpuTelemetry {
            vendor: "NVIDIA".into(),
            name: self.name.clone(),
            is_active: true,
            is_suspended: false,
            core_temp_c: temp,
            clock_mhz: clocks,
            usage_pct: util,
            power_w,
            vram_used_mb: mem.as_ref().map(|m| (m.used / 1024 / 1024) as u32).unwrap_or(0),
            vram_total_mb: mem.as_ref().map(|m| (m.total / 1024 / 1024) as u32).unwrap_or(0),
        })
    }

    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()> {
        let nvml = self.nvml.as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;
        let mut device = nvml.device_by_pci_bus_id(&self.pci_bus_id)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        device.set_gpu_locked_clocks(GpuLockedClocksSetting::Range { min: min_mhz, max: max_mhz })
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        Ok(())
    }

    async fn reset_clocks(&self) -> HardwareResult<()> {
        let nvml = self.nvml.as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;
        let mut device = nvml.device_by_pci_bus_id(&self.pci_bus_id)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        device.reset_gpu_locked_clocks()
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        Ok(())
    }

    async fn set_power_limit_watts(&self, watts: u32) -> HardwareResult<()> {
        let nvml = self.nvml.as_ref()
            .ok_or_else(|| HardwareError::DriverError("NVML unavailable".into()))?;
        let mut device = nvml.device_by_pci_bus_id(&self.pci_bus_id)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        let target_mw = watts * 1000;
        let constraints = device.power_management_limit_constraints()
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        let clamped = target_mw.clamp(constraints.min_limit, constraints.max_limit);
        device.set_power_management_limit(clamped)
            .map_err(|e| HardwareError::DriverError(e.to_string()))?;
        Ok(())
    }
}
```
