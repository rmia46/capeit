# CapeIt 1.0 — Profile & Policy Engine

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Core Mission

A performance profile in CapeIt is a synchronized, compound configuration that coordinates CPU frequencies, package power limits, EPP hints, GPU clocks, platform thermal modes, and fan behavior across the system.

Instead of user scripts issuing separate commands to individual tools, CapeIt's Profile Engine ensures:
1. **Holistic Tuning:** Applying a profile adjusts CPU, GPU, platform thermals, and power caps simultaneously.
2. **Atomic Rollback:** If any actuation step fails (e.g. GPU driver rejects clock lock), the engine rolls back previously applied steps to restore the prior stable state.
3. **Event-Driven Automation:** Automated switching between dedicated AC power profiles and Battery profiles.
4. **Boot-Time Enforcement:** The configured default profile is applied on daemon startup before user login.

---

## 2. Profile Data Schema

Profiles are defined in `capeit-core` and serialized to TOML:

```rust
// crates/capeit-core/src/profile.rs
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CpuProfileConfig {
    pub max_frequency_mhz: Option<u32>,
    pub governor: Option<String>,
    pub epp: Option<String>,
    pub turbo_enabled: Option<bool>,
    pub pl1_watts: Option<u32>,
    pub pl2_watts: Option<u32>,
    pub e_cores_enabled: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuProfileConfig {
    pub locked_clock_mhz: Option<u32>,
    pub power_limit_watts: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ThermalProfileConfig {
    pub platform_profile: Option<String>, // "quiet", "balanced", "performance"
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PowerProfile {
    pub name: String,
    pub description: String,
    pub is_system_default: bool,
    pub cpu: CpuProfileConfig,
    pub gpu: GpuProfileConfig,
    pub thermal: ThermalProfileConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileSet {
    pub default_ac_profile: String,
    pub default_battery_profile: String,
    pub auto_switch_on_power_state: bool,
    pub profiles: HashMap<String, PowerProfile>,
}
```

---

## 3. Standard System Profiles

CapeIt 1.0 ships with five pre-calibrated baseline profiles:

| Profile Name | CPU Frequency Cap | CPU EPP | RAPL PL1 / PL2 | GPU Clock Lock | Platform Profile | Target Use Case |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **`powersave`** | 1,300 MHz | `power` | 25 W / 25 W | 210 MHz (Lowest) | `low-power` | Maximum battery life, travel, media playback |
| **`balanced`** | 2,400 MHz | `balance_performance` | 35 W / 30 W | Driver Boost | `balanced` | Daily computing, web browsing, office tasks |
| **`silent`** | 2,000 MHz | `balance_power` | 30 W / 25 W | 1,200 MHz | `quiet` | Acoustic optimization, library/meeting environments |
| **`gaming`** | 3,200 MHz | `performance` | 45 W / 40 W | 1,905 MHz (Locked) | `balanced-performance` | High framerate, steady frame times, no thermal stutter |
| **`performance`** | Uncapped | `performance` | Max OEM | Max OEM Boost | `performance` | Full unconstrained hardware capacity (Max fans) |

---

## 4. Transactional Profile Application with Rollback

When a profile is applied, operations execute sequentially against the registered providers. If any step fails, an internal rollback stack restores the exact previous hardware state:

```mermaid
sequenceDiagram
    autonumber
    participant Engine as ProfileExecutor
    participant CPU as CpuProvider
    participant GPU as GpuProvider
    participant THM as ThermalProvider

    Engine->>CPU: Query current CPU state (save to rollback stack)
    Engine->>CPU: Set Max Freq & RAPL Limits
    CPU-->>Engine: Success
    Engine->>THM: Query current Platform Profile (save to rollback stack)
    Engine->>THM: Set Platform Profile ("balanced")
    THM-->>Engine: Success
    Engine->>GPU: Query current GPU clock state (save to rollback stack)
    Engine->>GPU: Lock GPU Clocks (1,905 MHz)
    alt GPU Driver Rejects Clock Lock
        GPU-->>Engine: Error(NVML_ERROR_INVALID_ARGUMENT)
        Note over Engine: Execution Failed! Executing Rollback Stack in Reverse
        Engine->>THM: Restore prior Platform Profile
        Engine->>CPU: Restore prior CPU Freq & RAPL
        Engine-->>Engine: Return Error (System Restored)
    else GPU Driver Accepts Clock Lock
        GPU-->>Engine: Success
        Engine-->>Engine: Commit Transaction (State Updated)
    end
```

---

## 5. Storage & Persistence (`/etc/capeit/profiles.toml`)

Profiles and switching rules are persisted in `/etc/capeit/profiles.toml`:
- **Atomic Writes:** Written using `tempfile` and atomic rename (`std::fs::rename`). This guarantees that power interruptions during a write operation will never corrupt the active configuration file.
- **Daemon Initialization:** On boot, `capeitd` parses `/etc/capeit/profiles.toml`, determines AC connection status via the BatteryProvider, and immediately enforces either `default_ac_profile` or `default_battery_profile`.
