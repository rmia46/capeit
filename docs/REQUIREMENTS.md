# CapeIt 1.0 — System Requirements Specification

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Functional Requirements

### 1.1 CPU Management
- **FR-CPU-01:** Dynamically discover CPU topology, distinguishing Performance Cores (P-cores) from Efficient Cores (E-cores) on Intel Hybrid architectures via `/sys/devices/cpu_core` and `/sys/devices/cpu_atom`.
- **FR-CPU-02:** Provide frequency scaling limits (`scaling_min_freq`, `scaling_max_freq`) across all available CPU policies in `/sys/devices/system/cpu/cpufreq/policy*/`.
- **FR-CPU-03:** Support governor selection (`powersave`, `performance`, `schedutil`) where supported by the active driver.
- **FR-CPU-04:** Support Energy Performance Preference (EPP) control (`performance`, `balance_performance`, `balance_power`, `power`) on both Intel Speed Shift (HWP) and AMD Zen (CPPC).
- **FR-CPU-05:** Support hardware Turbo/Boost control via driver-specific toggles:
  - Intel: `/sys/devices/system/cpu/intel_pstate/no_turbo`
  - AMD: `/sys/devices/system/cpu/amd_pstate/cpb_boost` or legacy `cpufreq/boost`
- **FR-CPU-06:** Enforce package power limits (PL1 sustained and PL2 burst) via Linux `powercap/intel-rapl` on both Intel and AMD Zen platforms.
- **FR-CPU-07:** Apply dual-RAPL constraints: simultaneously configure both MSR domain (`intel-rapl:0`) and MMIO domain (`intel-rapl-mmio:0`) when both are present on Intel laptops.
- **FR-CPU-08:** Expose real-time package power consumption in Watts calculated via differential sampling of `energy_uj`.
- **FR-CPU-09:** Provide dynamic CPU hotplugging to take secondary cores (specifically E-cores) online or offline on demand.

### 1.2 GPU Management
- **FR-GPU-01:** Dynamically detect active and secondary GPUs (NVIDIA, AMD Radeon, Intel Arc/iGPU).
- **FR-GPU-02:** Implement non-waking pre-flight state checks via `/sys/bus/pci/devices/<ID>/power/runtime_status`. If a discrete GPU is `suspended` (D3cold), do not invoke vendor drivers or wake PCIe lines.
- **FR-GPU-03:** On NVIDIA GPUs, interface via `nvml-wrapper` with dynamic runtime loading of `libnvidia-ml.so`.
- **FR-GPU-04:** Provide GPU core clock locking on NVIDIA via `nvmlDeviceSetGpuLockedClocks` and clock reset via `nvmlDeviceResetGpuLockedClocks`.
- **FR-GPU-05:** Provide GPU power capping (TGP) on NVIDIA via `nvmlDeviceSetPowerManagementLimit` within hardware-enforced minimum/maximum constraints.
- **FR-GPU-06:** On AMD discrete/APU graphics, control performance levels via `power_dpm_force_performance_level` and presets via `pp_power_profile_mode`.
- **FR-GPU-07:** On AMD graphics, enforce package power limits via `hwmon*/power1_cap`.
- **FR-GPU-08:** On Intel graphics, enforce frequency limits via `gt_max_freq_mhz` (`i915`) or `tile0/gt0/freq0/max_freq` (`xe`).

### 1.3 Thermal, Fan and Power Supply
- **FR-THM-01:** Classify hardware temperature sensors in `hwmon` and `thermal_zone`, distinguishing CPU Package, GPU core/hotspot, NVMe storage, and motherboard ambient temperatures.
- **FR-THM-02:** Support ACPI Platform Profiles via `/sys/firmware/acpi/platform_profile` (`low-power`, `quiet`, `balanced`, `balanced-performance`, `performance`).
- **FR-THM-03:** Monitor `/sys/firmware/acpi/platform_profile` for kernel `POLLPRI` events to sync UI state immediately when physical OEM keyboard hotkeys are pressed.
- **FR-THM-04:** Monitor fan speeds in RPM via `hwmon*/fan*_input`.
- **FR-THM-05:** Gate direct fan overrides behind vendor platform drivers (`asus-nb-wmi`, `thinkpad_acpi`, `dell-smm-hwmon`), strictly requiring a hardware watchdog to restore auto control if the daemon terminates.
- **FR-PWR-01:** Detect AC connection state dynamically by inspecting all `power_supply` devices with `type == "Mains"` rather than hardcoding static paths.
- **FR-PWR-02:** Read battery telemetry: status, charge percentage, voltage, instantaneous power draw, battery health percentage, and cycle count.
- **FR-PWR-03:** Manage battery charge thresholds (`charge_control_end_threshold`) to prolong battery lifespan.
- **FR-PWR-04:** Implement an event-driven Netlink `kobject_uevent` listener for power supply transitions to execute instantaneous automated AC $\leftrightarrow$ Battery profile switching without continuous polling.

### 1.4 Profile & Policy Engine
- **FR-PRF-01:** Provide reusable, user-customizable profiles (e.g. `powersave`, `balanced`, `performance`, `gaming`, `silent`).
- **FR-PRF-02:** Persist system-wide configuration in `/etc/capeit/profiles.toml` with atomic file transactions.
- **FR-PRF-03:** Support automated rule-based switching based on AC/Battery connection status.
- **FR-PRF-04:** Enforce selected boot profile automatically upon daemon startup.
- **FR-PRF-05:** Support automated rollback: restore prior configuration if an actuation step in a compound profile fails.

### 1.5 CLI & GUI Interfaces
- **FR-CLI-01:** Provide a unified `capeit` binary built with `clap` exposing subcommands for status, hardware inventory, capabilities, profile management, and manual overrides.
- **FR-CLI-02:** Support script-friendly machine-readable output (`--json`).
- **FR-CLI-03:** Provide a diagnostic conflict auditor subcommand (`capeit doctor`) that detects competing daemons (`TLP`, `auto-cpufreq`, `power-profiles-daemon`).
- **FR-GUI-01:** Retain and modernize the Slint GUI (`capeit-gui`) with real-time telemetry gauges, profile selection, manual tuning sliders, and battery health controls.
- **FR-GUI-02:** Dynamically render only verified available hardware controls.
- **FR-GUI-03:** Show explicit `[SUSPENDED]` visual state when hybrid dGPU is resting in D3cold.

---

## 2. Non-Functional Requirements

### 2.1 Security & Permissions
- **NFR-SEC-01:** Move the IPC Unix Domain Socket to `/run/capeit/capeit.sock` with permissions `0660` owned by `root:capeit`.
- **NFR-SEC-02:** The daemon must verify caller credentials on every connection using `SO_PEERCRED`.
- **NFR-SEC-03:** Read-only queries are permitted to any authorized member of group `capeit`.
- **NFR-SEC-04:** Hardware modifications require root UID or Polkit authentication (`org.capeit.hardware.control`).
- **NFR-SEC-05:** The daemon must never execute arbitrary shell commands passed from clients. All IPC actions must map to strictly typed Rust enums.
- **NFR-SEC-06:** Systemd service hardening: `ProtectSystem=strict`, `PrivateTmp=true`, `CapabilityBoundingSet=CAP_SYS_ADMIN CAP_SYS_RAWIO`.

### 2.2 Performance & Efficiency
- **NFR-PERF-01:** Daemon memory footprint must not exceed 15 MB Resident Set Size (RSS).
- **NFR-PERF-02:** Telemetry polling CPU consumption must remain below 0.1% of a single CPU core.
- **NFR-PERF-03:** Telemetry sysfs reads must reuse open file descriptors with `seek(0)`, avoiding heap allocations during normal monitoring loops.
- **NFR-PERF-04:** Polling must never wake sleeping PCIe devices from Runtime D3 (D3cold).

### 2.3 Reliability & Safety
- **NFR-REL-01:** Hardware inputs must be clamped to safe ranges (CPU 800–6000 MHz, GPU 200–3500 MHz, Power 10–200 W, TJ offset 0–25°C).
- **NFR-REL-02:** If the daemon encounters an unrecoverable crash while managing fan speeds, the hardware watchdog must release fan control back to the Embedded Controller within 5 seconds.
- **NFR-REL-03:** The IPC layer must employ length-delimited framing (`tokio_util::codec::LengthDelimitedCodec`) with a 1 MB maximum frame boundary to prevent buffer overflow or truncation under fragmented socket streams.
