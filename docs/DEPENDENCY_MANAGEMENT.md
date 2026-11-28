# CapeIt 1.0 — Dependency Management Specification

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Philosophical Baseline

A fundamental flaw of CapeIt v0.2.8 was forcing external system dependencies (`cpupower`, `nvidia-smi`, `intel-undervolt`, `inxi`) for core functionality:
- If `cpupower` was missing, CPU clock adjustment crashed.
- If `intel-undervolt` was missing, power limit actuation failed.
- Spawning subprocesses coupled the daemon to text-output formatting changes across distributions.

**CapeIt 1.0 Philosophy:** The core application must be **self-sufficient and native-first**.
- Direct Linux kernel interfaces (`sysfs`, `powercap`, `hwmon`, ACPI `platform_profile`) require **zero external utilities or shared libraries**.
- Vendor libraries (`libnvidia-ml.so`) are loaded **dynamically at runtime via FFI**; if absent, features gracefully degrade rather than crashing.
- External utilities are strictly optional. Missing tools never disable core functionality.
- Package installation requires **explicit, informed human consent**; CapeIt will never autonomously run `pacman`, `dnf`, or `apt`.

---

## 2. Provider Dependency Declarations

Every hardware provider declares its prerequisites across five distinct tiers:
1. **Kernel Interfaces:** Required sysfs paths or device nodes.
2. **Shared Dynamic Libraries:** Optional dynamic libraries resolved via `dlopen`.
3. **Optional External Utilities:** Non-essential CLI tools for auxiliary reporting.
4. **Linux Capabilities:** Required process security privileges.
5. **Kernel Modules / Drivers:** Required kernel drivers.

### 2.1 Dependency Matrix by Provider

| Provider | Required Kernel Interfaces | Optional Shared Libraries | Optional External Utilities | Required Linux Capabilities | Required Drivers |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`LinuxCpuProvider`** | `/sys/devices/system/cpu/cpufreq/policy*`<br>`/sys/class/powercap/intel-rapl/` | None (Zero C deps) | `inxi` (optional diagnostics) | `CAP_SYS_ADMIN` | `intel_pstate` or `amd_pstate` |
| **`NvidiaGpuProvider`** | `/sys/bus/pci/devices/*/power/runtime_status` | `libnvidia-ml.so` (dynamically loaded via `nvml-wrapper`) | `nvidia-smi` (fallback only) | `CAP_SYS_ADMIN` | `nvidia` or `nvidia-open` |
| **`AmdGpuProvider`** | `/sys/class/drm/card*/device/` | None (Zero C deps) | None | `CAP_SYS_ADMIN` | `amdgpu` |
| **`LinuxThermalProvider`** | `/sys/firmware/acpi/platform_profile`<br>`/sys/class/hwmon/` | None (Zero C deps) | None | `CAP_SYS_ADMIN` | Vendor WMI / ACPI driver |
| **`LinuxBatteryProvider`** | `/sys/class/power_supply/` | None (Zero C deps) | None | `CAP_SYS_ADMIN` | Standard ACPI battery driver |

---

## 3. Distribution-Aware Package Detection

When CapeIt diagnoses an optional utility or driver (e.g. during `capeit doctor`), it detects the host Linux distribution and suggests exact package installation commands.

```mermaid
flowchart TD
    Detect["Inspect /etc/os-release (ID, ID_LIKE)"]
    Detect --> Arch["arch / cachyos / manjaro\nPackage: nvidia-utils, linux-tools"]
    Detect --> Fedora["fedora / rhel\nPackage: xorg-x11-drv-nvidia-cuda, kernel-tools"]
    Detect --> Debian["debian / ubuntu / pop\nPackage: nvidia-utils-*, linux-tools-common"]
    Detect --> Other["Generic / Unknown Linux\nDisplay manual upstream instructions"]
```

### 3.1 Mapping Table

| Component | Arch / CachyOS / Manjaro | Fedora / RHEL | Debian / Ubuntu / Pop!_OS |
| :--- | :--- | :--- | :--- |
| **NVIDIA NVML / Driver** | `nvidia-utils` or `nvidia-open` | `xorg-x11-drv-nvidia-cuda` | `nvidia-utils-550` (or active series) |
| **Hardware Info (Optional)** | `inxi` | `inxi` | `inxi` |
| **Kernel Performance Tools** | `linux-tools` | `kernel-tools` | `linux-tools-common` |
| **PolicyKit** | `polkit` | `polkit` | `policykit-1` |

---

## 4. Hardware and Driver Disclaimers

> [!IMPORTANT]
> **Missing Drivers Cannot Be Solved by Package Installation Alone:**
> - If an OEM laptop does not implement ACPI `charge_control_end_threshold`, installing packages will not make battery capping work.
> - If an Intel CPU has Undervolt Protection locked by BIOS fuses, installing `intel-undervolt` or any utility will not unlock MSR 0x150.
> - CapeIt strictly informs the user of hardware and firmware limitations without misleading recommendations.
