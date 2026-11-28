# CapeIt 1.0 — Hardware Support Matrix

> **Target Version:** 1.0.0  
> **Status:** Approved Baseline  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview

This matrix synthesizes empirical validation on physical hardware alongside extensive research into Linux kernel subsystems (Linux 5.15 through 6.x/7.x). It delineates what features are universally available, what features require specific drivers, and what features are restricted or unsupported on modern laptops.

---

## 2. Processor Architecture Matrix (CPU)

| CPU Family | Scaling Driver | Frequency Clamping | EPP Autonomous Tuning | RAPL Package Power (PL1/PL2) | E-Core Toggling | Undervolting (MSR 0x150) |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **Intel 8th–10th Gen Mobile**<br>*(Coffee / Comet Lake)* | `intel_pstate` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ `intel-rapl:0` | N/A (Monolithic) | ⚠️ Depends on BIOS Plundervolt patch |
| **Intel 11th Gen Mobile**<br>*(Tiger Lake)* | `intel_pstate` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ `intel-rapl:0` & `rapl-mmio` | N/A (Monolithic) | ❌ Microcode locked on most models |
| **Intel 12th–14th Gen H-Series**<br>*(Alder / Raptor Lake H)* | `intel_pstate` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ Dual RAPL (MSR + MMIO) | ✅ `cpu_atom/cpus` | ❌ Hardware silicon fuse locked |
| **Intel 12th–14th Gen HX-Series**<br>*(Alder / Raptor Lake HX)* | `intel_pstate` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ Dual RAPL (MSR + MMIO) | ✅ `cpu_atom/cpus` | ⚠️ Supported only if BIOS UVP = Disabled |
| **Intel Core Ultra 100/200**<br>*(Meteor / Lunar / Arrow Lake)* | `intel_pstate` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ Dual RAPL (MSR + MMIO) | ✅ `cpu_atom/cpus` | ❌ Hardware silicon fuse locked |
| **AMD Ryzen 4000/5000 Mobile**<br>*(Zen 2 / Zen 3)* | `amd_pstate` or `acpi-cpufreq` | ✅ `scaling_max_freq` | ⚠️ Kernel version dependent | ✅ `intel-rapl:0` (Linux 5.11+) | N/A (Monolithic) | ❌ SMU mailbox only (out-of-tree) |
| **AMD Ryzen 6000/7000/8000+**<br>*(Zen 3+ / Zen 4 / Zen 5)* | `amd-pstate-epp` (active) | ✅ `scaling_max_freq` | ✅ `cpufreq/policy*/epp` | ✅ `intel-rapl:0` (Linux 5.11+) | N/A (Monolithic) | ❌ SMU mailbox only (out-of-tree) |

---

## 3. Graphics Architecture Matrix (GPU)

| GPU Platform | Control Interface | Core Clock Clamping | Power Limiting (TGP) | Temperature Target | Fan Speed Overrides | Non-Waking Sleep Telemetry |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **NVIDIA GeForce RTX 20/30/40/50 Mobile** | In-process NVML (`nvml-wrapper`) | ✅ `set_gpu_locked_clocks` (Range or Specific) | ⚠️ Clamped to VBIOS min/max constraints | ⚠️ Often locked by laptop OEM VBIOS | ❌ **Unsupported** (Fans on laptop EC) | ✅ PCI `runtime_status` pre-flight check |
| **NVIDIA GeForce (Desktop)** | In-process NVML (`nvml-wrapper`) | ✅ `set_gpu_locked_clocks` | ✅ Full slider range | ✅ Supported | ✅ Direct onboard fan control | N/A (Desktop dGPU stays awake) |
| **AMD Radeon RX 6000M/7000M**<br>*(RDNA2 / RDNA3 Mobile)* | DRM sysfs + `hwmon` | ⚠️ DPM levels (`pp_dpm_sclk`); OverDrive locked by SMU | ⚠️ Constrained by SmartShift budget | ❌ Handled internally by SMU | ❌ **Unsupported** (Fans on laptop EC) | ✅ PCI `runtime_status` pre-flight check |
| **AMD Radeon (Desktop)** | DRM sysfs + `hwmon` | ✅ Full OverDrive clock/voltage | ✅ `power1_cap` | ❌ Handled by SMU | ✅ Direct PWM (`pwm1`, `fan1_target`) | N/A (Desktop dGPU stays awake) |
| **Intel Arc Discrete (Alchemist/Battlemage)** | DRM sysfs (`xe` / `i915`) | ✅ `max_freq` / `gt_max_freq_mhz` | ✅ `hwmon*/power1_cap` | ❌ Governed by TJMax | ⚠️ Desktop yes; Laptop EC | ✅ PCI `runtime_status` pre-flight check |
| **Intel Integrated UHD / Iris Xe / Arc iGPU** | DRM sysfs (`i915` / `xe`) | ✅ `gt_max_freq_mhz` | ✅ Governed by CPU Package RAPL | ❌ Package TJMax | N/A (Shares CPU cooling fans) | N/A (Always on or host managed) |

---

## 4. Laptop OEM Platform & Thermal Profile Support

| Laptop OEM / Line | Kernel Platform Driver | ACPI `platform_profile` Modes | Fan RPM Sensors | Battery Charge Thresholds |
| :--- | :--- | :--- | :--- | :--- |
| **Acer Predator / Nitro** | `acer-wmi` | `low-power`, `quiet`, `balanced`, `balanced-performance`, `performance` | ✅ `fan1_input`, `fan2_input` | ❌ Not exposed in standard sysfs |
| **ASUS ROG / TUF / ZenBook** | `asus-wmi` / `asus-nb-wmi` | `quiet`, `balanced`, `performance` | ✅ `fan1_input`, `fan2_input` | ✅ `charge_control_end_threshold` (60/80/100) |
| **Lenovo ThinkPad** | `thinkpad_acpi` | `low-power`, `balanced`, `performance` | ✅ `fan1_input`, `fan2_input` | ✅ `charge_control_start_threshold` & `end_threshold` |
| **Lenovo Legion / IdeaPad** | `ideapad_laptop` / `lenovo-legion-module` | `quiet`, `balanced`, `performance` | ✅ `hwmon` fans | ✅ `conservation_mode` / `charge_control_end_threshold` |
| **Dell XPS / Inspiron / Alienware** | `dell-wmi-ddv` / `dell-smm-hwmon` | `quiet`, `cool`, `balanced`, `performance` | ✅ `fan1_input`, `fan2_input` | ⚠️ SMBIOS charging modes via `libsmbios` |
| **HP Omen / Victus** | `hp-wmi` | `quiet`, `balanced`, `performance` | ✅ `hwmon` fans | ⚠️ Model dependent |
| **Framework Laptop (Intel & AMD)** | `framework_laptop` / Chromium EC | `low-power`, `balanced`, `performance` | ✅ `hwmon` fans | ✅ `charge_control_end_threshold` |
| **System76 (Open EC)** | `system76_acpi` | `quiet`, `balanced`, `performance` | ✅ `hwmon` PWM fans | ✅ Standard sysfs thresholds |

---

## 5. Linux Distribution Compatibility

| Distribution | Init System | Socket Runtime Directory | Default Privilege Mechanism | Packaging Format |
| :--- | :--- | :--- | :--- | :--- |
| **Arch Linux / Manjaro / CachyOS** | systemd | `/run/capeit/capeit.sock` | `wheel` / `capeit` group + Polkit | `PKGBUILD` (AUR / Repo) |
| **Fedora / RHEL 9+** | systemd | `/run/capeit/capeit.sock` | `wheel` / `capeit` group + Polkit | RPM (`.spec`) |
| **Debian 12+ / Ubuntu 22.04+** | systemd | `/run/capeit/capeit.sock` | `sudo` / `capeit` group + Polkit | DEB (`debian/`) |
