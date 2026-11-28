# CapeIt 1.0 — Native CPU Management Specification

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Architecture Transition

In CapeIt v0.2.8, CPU control was achieved by shelling out to external binaries (`cpupower frequency-set -u <MHz>` and rewriting `/etc/intel-undervolt.conf`). This introduced process spawn overhead, file corruption risks, and lack of support for AMD CPPC or modern EPP hints.

CapeIt 1.0 transitions entirely to **direct in-kernel sysfs file operations** via `LinuxCpuProvider` in `capeit-hw`. Because `capeitd` runs with `CAP_SYS_ADMIN`, writing directly to virtual files in `/sys/devices/system/cpu/` and `/sys/class/powercap/` takes less than 50 microseconds, eliminates external package dependencies, and provides memory-safe validation.

```mermaid
flowchart TD
    subgraph Core [capeit-core]
        Trait["CpuProvider Trait"]
        Validator["SafeCpuClock & Watts Validators"]
    end

    subgraph HW [capeit-hw: LinuxCpuProvider]
        CFreq["CpuFreq Driver (/sys/devices/system/cpu/cpufreq/policy*/)\n• scaling_max_freq\n• scaling_governor\n• energy_performance_preference"]
        PState["Driver-Specific Boost Control\n• intel_pstate/no_turbo\n• amd_pstate/cpb_boost"]
        RAPL["RAPL Power Limiter (/sys/class/powercap/)\n• intel-rapl:0 (MSR PL1/PL2)\n• intel-rapl-mmio:0 (MMIO PL1/PL2)\n• energy_uj (Live Power Meter)"]
        Topo["Topology & Core Hotplug\n• cpu_atom/cpus (E-Core Detection)\n• cpu*/online (Dynamic Core Toggling)"]
    end

    Trait --> Validator
    Validator --> HW
    HW --> CFreq
    HW --> PState
    HW --> RAPL
    HW --> Topo
```

---

## 2. Kernel Interfaces & Implementation Details

### 2.1 CPUFreq Policy Discovery & Frequency Clamping
Policies are discovered by scanning `/sys/devices/system/cpu/cpufreq/policy*`:

- **Path:** `/sys/devices/system/cpu/cpufreq/policy<N>/scaling_max_freq`
- **Units:** Kilohertz (kHz). Formula: $\text{Value}_{\text{kHz}} = \text{Freq}_{\text{MHz}} \times 1000$.
- **Validation:** Clamped strictly between `cpuinfo_min_freq` (typically 800 MHz) and `cpuinfo_max_freq` (typically 4.9–5.8 GHz).
- **Execution:** Written across all discovered policies simultaneously (covering all P-core and E-core domains).

### 2.2 Energy Performance Preference (EPP)
Hardware autonomous frequency scaling (Intel Speed Shift and AMD CPPC) relies on the EPP hint to govern responsiveness vs power efficiency:
- **Path:** `/sys/devices/system/cpu/cpufreq/policy<N>/energy_performance_preference`
- **Supported Profiles:**
  - `performance`: Aggressive frequency ramping, lowest ramp-down latency.
  - `balance_performance`: Default on AC power; rapid boost on user interaction.
  - `balance_power`: Optimal on battery power; throttles clock ramping during background tasks.
  - `power`: Biased toward minimum frequencies; maximum battery conservation.

### 2.3 Turbo & Boost Control
Toggling turbo boost provides instantaneous thermal relief without recalculating custom MHz caps:
- **Intel P-State:**
  - Path: `/sys/devices/system/cpu/intel_pstate/no_turbo`
  - Writing `1` disables Turbo Boost globally; writing `0` enables Turbo Boost.
- **AMD P-State:**
  - Path: `/sys/devices/system/cpu/amd_pstate/cpb_boost` (Linux 6.9+) or legacy `/sys/devices/system/cpu/cpufreq/boost`.
  - Writing `0` disables Core Performance Boost (CPB).

---

## 3. Package Power Limits (RAPL via Powercap)

### 3.1 Sysfs Hierarchy
Linux exposes Running Average Power Limit (RAPL) in `/sys/class/powercap/intel-rapl/`:
- `intel-rapl:0`: CPU Package domain (CPU cores + uncore + memory controller).
- `constraint_0_power_limit_uw`: **PL1 (Long-Term Sustained Power Limit)** in microwatts ($\mu\text{W}$).
- `constraint_1_power_limit_uw`: **PL2 (Short-Term Burst Power Limit)** in microwatts ($\mu\text{W}$).

### 3.2 Dual RAPL Enforcement (MSR vs MMIO)
On modern Intel laptops (including the reference 14500HX), OEM firmware duplicates RAPL registers into MMIO address space. Writing only to MSR leaves the MMIO limit active, causing the OEM controller to override user settings.
CapeIt 1.0 enforces **Dual-RAPL Writes**:
1. Check if `/sys/class/powercap/intel-rapl/intel-rapl:0` exists $\rightarrow$ write PL1/PL2 $\mu\text{W}$.
2. Check if `/sys/class/powercap/intel-rapl-mmio/intel-rapl-mmio:0` exists $\rightarrow$ write PL1/PL2 $\mu\text{W}$.

Formula:
$$\text{Limit}_{\mu\text{W}} = \text{Watts} \times 1\,000\,000$$

### 3.3 Live Socket Power Metering
`capeitd` computes real-time CPU power consumption without external tools by sampling the cumulative energy counter `/sys/class/powercap/intel-rapl/intel-rapl:0/energy_uj`:
$$\Delta E = E_t - E_{t-1} \quad (\mu\text{J})$$
$$P = \frac{\Delta E}{\Delta t} \quad (\text{Watts})$$
If $E_t < E_{t-1}$, counter overflow is handled using `max_energy_range_uj`.

---

## 4. Intel Hybrid Architecture & Core Toggling

On hybrid processors (12th, 13th, 14th Gen, Core Ultra), the kernel exposes PMU nodes:
- Performance Cores: `/sys/devices/cpu_core/cpus` (e.g. `0-11`)
- Efficiency Cores: `/sys/devices/cpu_atom/cpus` (e.g. `12-19`)

CapeIt implements dynamic core hotplugging:
- **Toggling E-Cores:** Iterating through CPU IDs identified in `cpu_atom/cpus` and writing `0` or `1` to `/sys/devices/system/cpu/cpu<N>/online`.
- Disabling E-cores while running legacy game titles eliminates thread migration stutter and scheduler latency.

---

## 5. Concrete Rust Driver Implementation (`LinuxCpuProvider`)

```rust
// crates/capeit-hw/src/cpu.rs
use anyhow::{Context, Result};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;
use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{Capability, CapabilityKind, AccessMode, ProviderDescriptor, HardwareProvider, CpuProvider};

#[derive(Debug)]
pub struct LinuxCpuProvider {
    policies: Vec<PathBuf>,
    rapl_paths: Vec<PathBuf>,
    e_cores: Vec<u32>,
    last_energy_uj: u64,
    last_energy_time: Instant,
    max_energy_range_uj: u64,
}

impl LinuxCpuProvider {
    pub fn probe() -> HardwareResult<Self> {
        let mut policies = Vec::new();
        let mut i = 0;
        while Path::new(&format!("/sys/devices/system/cpu/cpufreq/policy{}", i)).exists() {
            policies.push(PathBuf::from(format!("/sys/devices/system/cpu/cpufreq/policy{}", i)));
            i += 1;
        }

        if policies.is_empty() {
            return Err(HardwareError::SensorNotFound("No cpufreq policies found".into()));
        }

        let rapl_candidates = [
            "/sys/class/powercap/intel-rapl/intel-rapl:0",
            "/sys/class/powercap/intel-rapl-mmio/intel-rapl-mmio:0",
        ];
        let rapl_paths: Vec<PathBuf> = rapl_candidates.iter()
            .filter(|p| Path::new(p).exists())
            .map(PathBuf::from)
            .collect();

        let e_cores = Self::detect_e_cores();
        let max_range = rapl_paths.first()
            .and_then(|p| fs::read_to_string(p.join("max_energy_range_uj")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(u64::MAX);

        let initial_uj = rapl_paths.first()
            .and_then(|p| fs::read_to_string(p.join("energy_uj")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);

        Ok(Self {
            policies,
            rapl_paths,
            e_cores,
            last_energy_uj: initial_uj,
            last_energy_time: Instant::now(),
            max_energy_range_uj: max_range,
        })
    }

    fn detect_e_cores() -> Vec<u32> {
        if let Ok(content) = fs::read_to_string("/sys/devices/cpu_atom/cpus") {
            parse_cpu_range(content.trim())
        } else {
            Vec::new()
        }
    }
}

#[async_trait::async_trait]
impl HardwareProvider for LinuxCpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = vec![
            Capability { kind: CapabilityKind::CpuMaxFrequency, mode: AccessMode::ReadWrite, description: "Max frequency limit" },
            Capability { kind: CapabilityKind::CpuGovernor, mode: AccessMode::ReadWrite, description: "Scaling governor" },
            Capability { kind: CapabilityKind::CpuEnergyPerformancePreference, mode: AccessMode::ReadWrite, description: "EPP bias" },
            Capability { kind: CapabilityKind::CpuTurboBoost, mode: AccessMode::ReadWrite, description: "Global turbo boost" },
        ];
        if !self.rapl_paths.is_empty() {
            caps.push(Capability { kind: CapabilityKind::CpuPackagePowerPl1, mode: AccessMode::ReadWrite, description: "RAPL PL1 limit" });
            caps.push(Capability { kind: CapabilityKind::CpuPackagePowerPl2, mode: AccessMode::ReadWrite, description: "RAPL PL2 limit" });
        }
        if !self.e_cores.is_empty() {
            caps.push(Capability { kind: CapabilityKind::CpuCoreOnlineOffline, mode: AccessMode::ReadWrite, description: "E-core dynamic hotplug" });
        }
        ProviderDescriptor { id: "linux-cpu", name: "Linux CPU Provider", capabilities: caps }
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(!self.policies.is_empty())
    }
}

#[async_trait::async_trait]
impl CpuProvider for LinuxCpuProvider {
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>> {
        let mut freqs = Vec::new();
        for p in &self.policies {
            if let Ok(s) = fs::read_to_string(p.join("scaling_cur_freq")) {
                if let Ok(khz) = s.trim().parse::<u32>() {
                    freqs.push(khz / 1000);
                }
            }
        }
        Ok(freqs)
    }

    async fn set_max_frequency(&self, mhz: u32) -> HardwareResult<()> {
        let khz = mhz * 1000;
        for p in &self.policies {
            let target = p.join("scaling_max_freq");
            fs::write(&target, khz.to_string()).map_err(HardwareError::Io)?;
        }
        Ok(())
    }

    async fn set_governor(&self, governor: &str) -> HardwareResult<()> {
        for p in &self.policies {
            let target = p.join("scaling_governor");
            fs::write(&target, governor).map_err(HardwareError::Io)?;
        }
        Ok(())
    }

    async fn get_energy_performance_preference(&self) -> HardwareResult<String> {
        if let Some(p) = self.policies.first() {
            let path = p.join("energy_performance_preference");
            if path.exists() {
                return fs::read_to_string(path).map(|s| s.trim().to_string()).map_err(HardwareError::Io);
            }
        }
        Ok("unsupported".into())
    }

    async fn set_energy_performance_preference(&self, epp: &str) -> HardwareResult<()> {
        for p in &self.policies {
            let target = p.join("energy_performance_preference");
            if target.exists() {
                fs::write(&target, epp).map_err(HardwareError::Io)?;
            }
        }
        Ok(())
    }

    async fn set_turbo_enabled(&self, enabled: bool) -> HardwareResult<()> {
        let intel_pstate = Path::new("/sys/devices/system/cpu/intel_pstate/no_turbo");
        if intel_pstate.exists() {
            let val = if enabled { "0" } else { "1" };
            return fs::write(intel_pstate, val).map_err(HardwareError::Io);
        }

        let amd_boost = Path::new("/sys/devices/system/cpu/amd_pstate/cpb_boost");
        if amd_boost.exists() {
            let val = if enabled { "1" } else { "0" };
            return fs::write(amd_boost, val).map_err(HardwareError::Io);
        }

        let legacy_boost = Path::new("/sys/devices/system/cpu/cpufreq/boost");
        if legacy_boost.exists() {
            let val = if enabled { "1" } else { "0" };
            return fs::write(legacy_boost, val).map_err(HardwareError::Io);
        }

        Ok(())
    }

    async fn set_power_limits_watts(&self, pl1: u32, pl2: u32) -> HardwareResult<()> {
        let pl1_uw = (pl1 as u64) * 1_000_000;
        let pl2_uw = (pl2 as u64) * 1_000_000;

        for domain in &self.rapl_paths {
            let _ = fs::write(domain.join("enabled"), "1");
            let c0 = domain.join("constraint_0_power_limit_uw");
            if c0.exists() {
                fs::write(&c0, pl1_uw.to_string()).map_err(HardwareError::Io)?;
            }
            let c1 = domain.join("constraint_1_power_limit_uw");
            if c1.exists() {
                fs::write(&c1, pl2_uw.to_string()).map_err(HardwareError::Io)?;
            }
        }
        Ok(())
    }

    async fn get_package_power_watts(&self) -> HardwareResult<f32> {
        if let Some(domain) = self.rapl_paths.first() {
            if let Ok(s) = fs::read_to_string(domain.join("energy_uj")) {
                if let Ok(current_uj) = s.trim().parse::<u64>() {
                    let now = Instant::now();
                    let elapsed_us = now.duration_since(self.last_energy_time).as_micros() as f32;
                    if elapsed_us > 0.0 {
                        let delta_uj = if current_uj >= self.last_energy_uj {
                            (current_uj - self.last_energy_uj) as f32
                        } else {
                            ((self.max_energy_range_uj - self.last_energy_uj) + current_uj) as f32
                        };
                        return Ok(delta_uj / elapsed_us);
                    }
                }
            }
        }
        Ok(0.0)
    }

    async fn set_e_cores_online(&self, enabled: bool) -> HardwareResult<()> {
        let val = if enabled { "1" } else { "0" };
        for core in &self.e_cores {
            let path = format!("/sys/devices/system/cpu/cpu{}/online", core);
            if Path::new(&path).exists() {
                fs::write(&path, val).map_err(HardwareError::Io)?;
            }
        }
        Ok(())
    }
}

fn parse_cpu_range(range_str: &str) -> Vec<u32> {
    let mut cpus = Vec::new();
    for part in range_str.split(',') {
        if let Some((start, end)) = part.split_once('-') {
            if let (Ok(s), Ok(e)) = (start.parse::<u32>(), end.parse::<u32>()) {
                for c in s..=e { cpus.push(c); }
            }
        } else if let Ok(c) = part.parse::<u32>() {
            cpus.push(c);
        }
    }
    cpus
}
```
