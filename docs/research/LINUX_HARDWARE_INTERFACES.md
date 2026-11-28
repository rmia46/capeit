# Research Report: Linux Kernel Hardware Control Interfaces

> **Authors:** Agent B (CPU), Agent C (GPU), Agent D (Thermal & Power)  
> **Target:** CapeIt 1.0 Architecture Team  

---

## 1. Primary Linux Kernel Sysfs Subsystems

### 1.1 CPU Frequency & Autonomous P-States
- **Policy Nodes:** `/sys/devices/system/cpu/cpufreq/policy<N>/`
  - `scaling_cur_freq` (RO, kHz): Real-time instantaneous operating frequency.
  - `scaling_min_freq` / `scaling_max_freq` (RW, kHz): Software frequency floor and ceiling.
  - `scaling_governor` (RW, string): Active governor (`powersave`, `performance`, `schedutil`).
  - `energy_performance_preference` (RW, string): Autonomous hardware hint (`performance`, `balance_performance`, `balance_power`, `power`).
- **Intel P-State Global:** `/sys/devices/system/cpu/intel_pstate/`
  - `no_turbo` (RW, 0/1): Global hardware turbo boost toggle.
  - `max_perf_pct` / `min_perf_pct` (RW, 10–100): Percentage capacity ceilings.
- **AMD P-State Global:** `/sys/devices/system/cpu/amd_pstate/`
  - `cpb_boost` (RW, 0/1, Linux 6.9+): Core Performance Boost toggle.

### 1.2 Running Average Power Limiting (RAPL Powercap)
- **Base Tree:** `/sys/class/powercap/intel-rapl/intel-rapl:0/` (and `intel-rapl-mmio:0/`)
  - `enabled` (RW, 0/1): RAPL limit domain activation.
  - `energy_uj` (RO, microjoules): Cumulative socket energy consumption.
  - `constraint_0_power_limit_uw` (RW, microwatts): **PL1 Sustained Long-Term Power Limit**.
  - `constraint_1_power_limit_uw` (RW, microwatts): **PL2 Burst Short-Term Power Limit**.
  - `constraint_0_time_window_us` (RW, microseconds): Tau time window.

### 1.3 ACPI Platform Profiles (`platform_profile`)
- **Nodes:**
  - `/sys/firmware/acpi/platform_profile` (RW, string): Active platform profile.
  - `/sys/firmware/acpi/platform_profile_choices` (RO, string): Space-separated list of OEM supported modes (`low-power`, `quiet`, `balanced`, `balanced-performance`, `performance`).
  - Supports `POLLPRI` epoll notifications on physical OEM keyboard hotkey presses.

### 1.4 Hardware Monitoring (`hwmon`)
- **Nodes:** `/sys/class/hwmon/hwmon<N>/`
  - `name`: Driver identifier (`coretemp`, `k10temp`, `acer`, `asus`, `thinkpad`, `dell_smm`, `amdgpu`).
  - `temp[1-N]_input` (RO, millidegrees C): Instantaneous die/junction temperature.
  - `fan[1-N]_input` (RO, RPM): Real-time fan speed tachometer reading.

### 1.5 Power Supply Subsystem
- **Nodes:** `/sys/class/power_supply/<DEVICE>/`
  - `type`: `Mains`, `USB`, or `Battery`.
  - `online` (RO, 0/1): AC adapter connection state.
  - `capacity` (RO, 0–100%): Battery charge percentage.
  - `charge_control_end_threshold` (RW, 20–100): Maximum charge conservation ceiling.

### 1.6 PCI Runtime Power Management (RTD3)
- **Path:** `/sys/bus/pci/devices/<BUS_ID>/power/runtime_status`
- **Values:** `suspended` (D3cold low-power sleep), `active` (D0 powered on).
- **Critical Invariant:** Reading this node never wakes the discrete GPU from sleep.
