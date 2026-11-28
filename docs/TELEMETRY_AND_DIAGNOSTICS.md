# CapeIt 1.0 — Telemetry & Diagnostics Specification

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Performance Goals

Telemetry collection in a hardware management daemon must be **exceptionally lightweight**. Inefficient monitoring can cause:
1. Thread pool starvation in async runtimes.
2. Continuous CPU interrupts that prevent modern processor package C-states.
3. PCIe bus wakeups that drain laptop batteries.

**CapeIt 1.0 Telemetry Goals:**
- Total sampling latency under **250 microseconds** per cycle.
- **Zero heap allocations** during normal telemetry loop iterations.
- Non-blocking execution that avoids starving Tokio async workers.
- Evidence-based diagnostic throttling detection.

---

## 2. High-Performance Zero-Allocation Sysfs Reader

Reading virtual files in `/sys` and `/proc` is an in-kernel function call taking ~15–30 nanoseconds. However, `tokio::fs::read_to_string` dispatches each read to Tokio's blocking thread pool (`spawn_blocking`), creating thread synchronization overhead and memory allocations.

CapeIt 1.0 implements `FastSysfsReader`, maintaining open file descriptors across cycles:

```rust
// crates/capeit-hw/src/sysfs_fast.rs
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use capeit_core::error::{HardwareError, HardwareResult};

pub struct FastSysfsReader {
    file: File,
    buf: [u8; 32],
}

impl FastSysfsReader {
    pub fn open<P: AsRef<Path>>(path: P) -> HardwareResult<Self> {
        let file = File::open(path).map_err(HardwareError::Io)?;
        Ok(Self { file, buf: [0u8; 32] })
    }

    pub fn read_u32(&mut self) -> HardwareResult<u32> {
        self.file.seek(SeekFrom::Start(0)).map_err(HardwareError::Io)?;
        let n = self.file.read(&mut self.buf).map_err(HardwareError::Io)?;
        let raw = std::str::from_utf8(&self.buf[..n])
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        raw.trim().parse::<u32>()
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e).into())
    }

    pub fn read_string(&mut self) -> HardwareResult<String> {
        self.file.seek(SeekFrom::Start(0)).map_err(HardwareError::Io)?;
        let mut s = String::with_capacity(32);
        self.file.read_to_string(&mut s).map_err(HardwareError::Io)?;
        Ok(s.trim().to_string())
    }
}
```

---

## 3. Sampling Rates & Freshness Windows

| Subsystem | Sampling Interval | Mechanism | Rationale |
| :--- | :--- | :--- | :--- |
| **CPU Usage (`/proc/stat`)** | 1,000 ms | Differential tick delta | Sufficient granularity for user perception; zero timer thrashing |
| **CPU Clock & Temperature** | 1,000 ms | `FastSysfsReader` (`hwmon`) | Cached open descriptors; near-zero overhead |
| **CPU Package Power (RAPL)** | 1,000 ms | `energy_uj` delta sampling | Accurate average power draw in Watts |
| **Discrete GPU Telemetry** | 1,000 ms (Active)<br>Bypassed (Suspended) | PCI `runtime_status` check + `nvml-wrapper` | Prevents waking dGPU from low-power D3cold |
| **Platform Thermal Profile** | Event-Driven (`POLLPRI`) | File descriptor epoll | Instant response to physical OEM hotkeys |
| **Battery & AC Connection** | Event-Driven (Netlink) | `NETLINK_KOBJECT_UEVENT` | Zero polling wakeups on battery power |

---

## 4. Diagnostics & Throttling Detection

CapeIt v0.2.8 used synthetic threshold heuristics (`cpu_temp > 95.0 || gpu_temp > 87.0`).
CapeIt 1.0 implements **evidence-based throttling diagnostics**:

```mermaid
flowchart TD
    Diag["Diagnostic Throttling Evaluator"] --> CPU_Check{"CPU Throttling Analysis"}
    Diag --> GPU_Check{"GPU Throttling Analysis"}

    CPU_Check --> Thermal{"Silicon Junction Temp >= TJMax - 2°C\nor sysfs core_throttle_count incremented"}
    CPU_Check --> Power{"RAPL Package Power >= Enforced PL1 Limit\nwith Clock Drops"}
    Thermal --> CPU_Alert["Alert: CPU Thermal Throttling Active"]
    Power --> CPU_Power_Alert["Alert: CPU Power Limit Throttling (PL1 Clamp)"]

    GPU_Check --> GPU_Sleep{"dGPU runtime_status == 'suspended'?"}
    GPU_Sleep -->|Yes| GPU_Normal["dGPU Resting in Low-Power D3cold"]
    GPU_Sleep -->|No| GPU_NVML{"Query NVML Throttle Reasons via FFI"}
    GPU_NVML --> NVML_Thermal["nvmlClocksThrottleReasonGpuHardwareSlowdown"]
    GPU_NVML --> NVML_Power["nvmlClocksThrottleReasonSwPowerCap"]
    NVML_Thermal --> GPU_Alert["Alert: GPU Thermal Throttling Active"]
    NVML_Power --> GPU_Power_Alert["Alert: GPU Dynamic Boost / TGP Power Cap"]
```

1. **CPU Thermal Throttling:**
   - Detects whether current core temperatures approach hardware TJMax (typically 100°C on Intel, 95°C on AMD).
   - Monitors `/sys/devices/system/cpu/cpu*/thermal_throttle/core_throttle_count` for verified hardware throttle events.
2. **CPU Power Capping:**
   - Detects when real-time package power draws within 2% of the enforced PL1 limit while CPU clock frequencies are stepped down.
3. **GPU Throttle Analysis:**
   - Uses `nvmlDeviceGetCurrentClocksThrottleReasons`:
     - `nvmlClocksThrottleReasonGpuHardwareSlowdown` (Thermal trip point exceeded).
     - `nvmlClocksThrottleReasonSwPowerCap` (Software TGP ceiling hit).
     - `nvmlClocksThrottleReasonHwPowerBrakeSlowdown` (External power supply limit hit).
