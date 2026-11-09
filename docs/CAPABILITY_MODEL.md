# CapeIt 1.0 — Capability Discovery Model

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Concept & Rationale

CapeIt rejects the "one-size-fits-all" approach to hardware management. Desktop towers, gaming laptops, and ultraportables expose radically different interfaces:
- An Intel HX laptop supports CPU package power caps (PL1/PL2) and Hybrid E-core toggling, but may have BIOS undervolt protection.
- An AMD Ryzen laptop supports CPPC Energy Performance Preference (EPP), but locks OverDrive GPU voltage.
- An ASUS or Lenovo laptop exposes battery charge limits (`charge_control_end_threshold`), whereas other OEMs do not.
- A discrete GPU may be suspended in D3cold on battery.

The **CapeIt Capability Model** replaces static assumptions with an explicit discovery phase that evaluates what hardware exists, which interfaces are accessible, whether attributes are read-only or read-write, and what permissions are missing.

---

## 2. Discovery States

Each potential hardware feature is classified into one of six states:

```mermaid
stateDiagram-v2
    [*] --> Probing
    Probing --> SupportedReadWrite: Interface exists & RW permissions verified
    Probing --> SupportedReadOnly: Interface exists & RO permissions verified
    Probing --> TemporarilyUnavailable: Hardware present but in low-power state (e.g. dGPU D3cold)
    Probing --> MissingPermissions: Interface exists but write rejected (EACCES/EPERM)
    Probing --> MissingDriver: Hardware present on PCI/ACPI but no kernel driver bound
    Probing --> Unsupported: Hardware feature does not exist on host
```

1. **`SupportedReadWrite`**: The kernel exposes the attribute with write permissions; inputs can be validated and applied.
2. **`SupportedReadOnly`**: Telemetry or sensor readings are accessible, but control actuators are unavailable or locked by firmware.
3. **`TemporarilyUnavailable`**: Device is present but currently powered down (e.g. NVIDIA dGPU in Runtime D3cold). Polling is bypassed until awakened by an application workload.
4. **`MissingPermissions`**: File node exists, but write access is denied due to Linux capabilities or missing Polkit authorization.
5. **`MissingDriver`**: Controller identified via PCI ID or ACPI HID, but no kernel driver is loaded (e.g. proprietary NVIDIA kernel module missing).
6. **`Unsupported`**: Silicon or motherboard does not implement this capability (e.g. E-cores on monolithic AMD CPU).

---

## 3. Discovery Workflow

```mermaid
sequenceDiagram
    autonumber
    participant D as DiscoveryEngine
    participant CPU as /sys/devices/system/cpu
    participant RAPL as /sys/class/powercap
    participant GPU as PCI & NVML
    participant ACPI as /sys/firmware/acpi
    participant BAT as /sys/class/power_supply

    D->>CPU: Check cpufreq/policy*/scaling_max_freq
    D->>CPU: Check intel_pstate / amd_pstate status & no_turbo / cpb_boost
    D->>CPU: Check cpu_atom/cpus (Hybrid E-core detection)
    D->>RAPL: Probe intel-rapl:0 & intel-rapl-mmio:0 (PL1/PL2 writability)
    D->>GPU: Read PCI power/runtime_status
    D->>GPU: Check libnvidia-ml.so presence & test locked clocks range
    D->>ACPI: Read platform_profile & platform_profile_choices
    D->>BAT: Scan power_supply entries for Mains & charge_control_end_threshold
    D-->>D: Assemble DiscoveryReport
```

---

## 4. Concrete Example: Discovery Report (Reference Laptop)

Below is an authentic capability discovery report generated on the development reference machine (**Acer Predator Helios Neo 16 / Intel Core i5-14500HX / NVIDIA RTX 4050 Mobile / Linux 7.3**):

```json
{
  "hostname": "rstation",
  "kernel": "7.3.3-1-cachyos",
  "dmi": {
    "sys_vendor": "Acer",
    "product_name": "Predator PHN16-72",
    "product_version": "V1.15"
  },
  "capabilities": {
    "cpu": {
      "model": "Intel(R) Core(TM) i5-14500HX",
      "architecture": "Intel Raptor Lake (Hybrid)",
      "total_threads": 20,
      "p_cores": [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
      "e_cores": [12, 13, 14, 15, 16, 17, 18, 19],
      "scaling_driver": "intel_pstate",
      "controls": {
        "max_frequency": { "status": "SupportedReadWrite", "path": "/sys/devices/system/cpu/cpufreq/policy*/scaling_max_freq", "min_khz": 800000, "max_khz": 4900000 },
        "governor": { "status": "SupportedReadWrite", "available": ["powersave", "performance"] },
        "epp": { "status": "SupportedReadWrite", "available": ["performance", "balance_performance", "balance_power", "power"] },
        "turbo_boost": { "status": "SupportedReadWrite", "path": "/sys/devices/system/cpu/intel_pstate/no_turbo" },
        "e_core_hotplug": { "status": "SupportedReadWrite", "toggle_path": "/sys/devices/system/cpu/cpu{12-19}/online" },
        "undervolt_msr": { "status": "MissingPermissions", "reason": "Intel Undervolt Protection active in BIOS" }
      },
      "power_limits": {
        "rapl_msr": { "status": "SupportedReadWrite", "pl1_path": "/sys/class/powercap/intel-rapl/intel-rapl:0/constraint_0_power_limit_uw", "pl2_path": "/sys/class/powercap/intel-rapl/intel-rapl:0/constraint_1_power_limit_uw", "current_pl1_w": 30, "current_pl2_w": 35 },
        "rapl_mmio": { "status": "SupportedReadWrite", "path": "/sys/class/powercap/intel-rapl-mmio/intel-rapl-mmio:0" }
      }
    },
    "gpu": {
      "primary_igpu": {
        "model": "Intel Corporation Raptor Lake-S UHD Graphics",
        "driver": "i915",
        "controls": {
          "max_frequency": { "status": "SupportedReadWrite", "path": "/sys/class/drm/card1/gt_max_freq_mhz" }
        }
      },
      "discrete_dgpu": {
        "model": "NVIDIA GeForce RTX 4050 Max-Q / Mobile (AD107M)",
        "driver": "nvidia",
        "pci_bus_id": "0000:01:00.0",
        "runtime_power_status": "active",
        "controls": {
          "clock_locking": { "status": "SupportedReadWrite", "method": "nvmlDeviceSetGpuLockedClocks", "min_mhz": 210, "max_mhz": 2500 },
          "power_limit": { "status": "SupportedReadWrite", "min_w": 10, "max_w": 100, "current_w": 100 },
          "fan_control": { "status": "Unsupported", "reason": "Laptop fans managed by Embedded Controller, not GPU board" }
        }
      }
    },
    "thermal": {
      "platform_profile": {
        "status": "SupportedReadWrite",
        "driver": "acer-wmi",
        "current": "balanced",
        "available": ["low-power", "quiet", "balanced", "balanced-performance", "performance"]
      },
      "fans": {
        "status": "SupportedReadOnly",
        "monitored_fans": [
          { "index": 1, "label": "CPU/System Fan", "path": "/sys/class/hwmon/hwmon4/fan1_input", "current_rpm": 2439 },
          { "index": 2, "label": "GPU Fan", "path": "/sys/class/hwmon/hwmon4/fan2_input", "current_rpm": 2307 }
        ]
      }
    },
    "power": {
      "ac_adapter": { "status": "SupportedReadOnly", "device": "ACAD", "online": true },
      "battery": {
        "status": "SupportedReadWrite",
        "device": "BAT1",
        "capacity_pct": 80,
        "health_pct": 79.6,
        "charge_threshold": { "status": "Unsupported", "reason": "Acer EC does not expose charge_control_end_threshold in sysfs" }
      }
    }
  }
}
```

---

## 5. UI and CLI Reflection

The output of the discovery report dictates exactly what the CLI and GUI present:
- Because `undervolt_msr` is reported with `MissingPermissions`, the UI hides the voltage offset slider and displays an informational hint: *"Undervolting is locked by BIOS Undervolt Protection."*
- Because `charge_threshold` is `Unsupported`, the battery charge limiter toggle is hidden, preventing user confusion.
- Because `e_core_hotplug` is `SupportedReadWrite`, the E-core toggle switch is rendered and functional.
