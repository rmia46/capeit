# CapeIt 1.0 — Thermal, Fan & ACPI Management

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Laptop Thermal Realities

On desktop motherboards, cooling fans connect to standardized Super I/O controllers (ITE, Nuvoton, Winbond) that expose documented hardware PWM registers directly to the kernel `hwmon` subsystem.
On **laptops**, thermal management is fundamentally different:
1. **Autonomous Embedded Controller (EC):** An isolated microcontroller runs closed OEM microcode to manage thermal safety, battery charging, and fan speed lookup tables independently of the OS.
2. **Shared Cooling Assembly:** Heatpipes are bridged across CPU, GPU, and VRM components. High temperature on one silicon package rapidly conducts heat to the other.
3. **Danger of Raw EC Access:** Userspace software writing raw bytes directly to port `0x62`/`0x66` or `/dev/ec` bypasses kernel ACPI locks. This introduces severe race conditions with the kernel ACPI EC driver (`drivers/acpi/ec.c`), resulting in ACPI lockups, kernel deadlocks, and potential thermal runaway.

CapeIt 1.0 establishes a **tiered, safe thermal architecture** prioritizing native ACPI platform drivers over dangerous low-level port poking.

```mermaid
flowchart TD
    subgraph Tier1 [Tier 1: Standardized OEM ACPI API (Safe & Universal)]
        PP["/sys/firmware/acpi/platform_profile\n• low-power\n• quiet\n• balanced\n• performance\nSimultaneously controls power caps & fan curves"]
    end

    subgraph Tier2 [Tier 2: Upstream Vendor Platform Drivers]
        ASUS["asus-nb-wmi (fan_boost_mode, throttle_thermal_policy)"]
        LENOVO["thinkpad_acpi (/proc/acpi/ibm/fan)"]
        DELL["dell-smm-hwmon (SMBIOS I8K interface)"]
    end

    subgraph Tier3 [Tier 3: Experimental Model-Specific EC Overrides (Gated)]
        EC["NBFC Model Profiles with Mandatory 5-Second Hardware Watchdog\nAuto-Releases to EC if Daemon Dies or Silicon > 85°C"]
    end

    CapeIt["CapeIt Thermal Engine"] --> Tier1
    CapeIt --> Tier2
    CapeIt -.->|Requires User Opt-in| Tier3
```

---

## 2. Linux ACPI Platform Profiles (`platform_profile`)

Introduced in Linux 5.12 and modernized in 6.x, `/sys/firmware/acpi/platform_profile` is the official kernel interface for OEM laptop thermal modes.

### 2.1 Sysfs Interface Structure
- `/sys/firmware/acpi/platform_profile_choices` (RO): Space-separated list of modes supported by the OEM firmware.
  *Example (Acer Predator Helios Neo 16):* `low-power quiet balanced balanced-performance performance`
- `/sys/firmware/acpi/platform_profile` (RW): Active profile mode. Writing one of the supported strings alters the OEM thermal table instantly.

### 2.2 Standard Modes Semantics
- `low-power`: Lowest acoustic profile, lowered CPU PL1/PL2 thresholds, GPU clocks locked to idle.
- `quiet`: Prioritizes low fan RPM; allows silicon to run hotter before ramping fans.
- `balanced`: Factory baseline for daily productivity.
- `balanced-performance`: Elevated fan speeds, moderate burst power headroom.
- `performance`: Maximum OEM cooling curve (often engaging 100% fan duty cycle / Turbo boost mode).

### 2.3 Kernel `POLLPRI` Hotkey Synchronization
When a user presses an OEM physical keyboard hotkey (e.g. Acer Predator Turbo key, Lenovo Fn+Q, ASUS ROG key):
- The kernel platform driver updates `/sys/firmware/acpi/platform_profile`.
- The kernel triggers an exceptional `POLLPRI` event on the file descriptor.
- `capeitd` listens on this descriptor using Tokio file polling. When notified, it immediately broadcasts the updated profile to connected CLI and GUI clients, keeping the user interface perfectly synchronized with physical buttons.

---

## 3. Sensor Classification & Fan Monitoring in `hwmon`

### 3.1 Classifying Sensors
`capeitd` scans `/sys/class/hwmon/hwmon*` and filters entries by the `name` attribute:
- **CPU Package:** `coretemp` (Intel, `temp1_input`), `k10temp` (AMD Zen, `temp1_input` with label `"Tdie"`).
- **GPU Core / Hotspot:** `amdgpu` (AMD, `temp1_input` edge, `temp2_input` junction), `nvme` (NVMe storage).
- **OEM Motherboard & Fans:** Driver names matching `acer`, `asus`, `thinkpad`, `dell_smm`, `hp`.

### 3.2 Reading Fan Tachometers
Fans are discovered under the platform hwmon node:
- `fan[1-N]_input`: Instantaneous fan speed in **Rotations Per Minute (RPM)**.
- `fan[1-N]_label`: Descriptive label (e.g. `"CPU Fan"`, `"GPU Fan"`).

---

## 4. Concrete Rust Driver Implementation (`LinuxThermalProvider`)

```rust
// crates/capeit-hw/src/thermal.rs
use std::fs;
use std::path::{Path, PathBuf};
use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    Capability, CapabilityKind, AccessMode, ProviderDescriptor, 
    HardwareProvider, ThermalProvider, PlatformProfileInfo, FanDevice, SensorReading
};

#[derive(Debug)]
pub struct LinuxThermalProvider {
    platform_profile_supported: bool,
    platform_profile_choices: Vec<String>,
    hwmon_fan_paths: Vec<(usize, String, PathBuf)>,
    cpu_temp_paths: Vec<PathBuf>,
}

impl LinuxThermalProvider {
    pub fn probe() -> HardwareResult<Self> {
        let pp_choices_path = Path::new("/sys/firmware/acpi/platform_profile_choices");
        let mut platform_profile_choices = Vec::new();
        let mut platform_profile_supported = false;

        if pp_choices_path.exists() {
            if let Ok(raw) = fs::read_to_string(pp_choices_path) {
                platform_profile_choices = raw.split_whitespace().map(|s| s.to_string()).collect();
                platform_profile_supported = !platform_profile_choices.is_empty();
            }
        }

        let mut hwmon_fan_paths = Vec::new();
        let mut cpu_temp_paths = Vec::new();

        if let Ok(entries) = fs::read_dir("/sys/class/hwmon") {
            for entry in entries.flatten() {
                let p = entry.path();
                let name = fs::read_to_string(p.join("name")).unwrap_or_default().trim().to_string();

                if name == "coretemp" || name == "k10temp" {
                    cpu_temp_paths.push(p.join("temp1_input"));
                }

                // Check for fans
                for i in 1..=4 {
                    let fan_file = p.join(format!("fan{}_input", i));
                    if fan_file.exists() {
                        let label_file = p.join(format!("fan{}_label", i));
                        let label = fs::read_to_string(&label_file)
                            .unwrap_or_else(|_| format!("Fan {}", i))
                            .trim().to_string();
                        hwmon_fan_paths.push((i, label, fan_file));
                    }
                }
            }
        }

        Ok(Self {
            platform_profile_supported,
            platform_profile_choices,
            hwmon_fan_paths,
            cpu_temp_paths,
        })
    }
}

#[async_trait::async_trait]
impl HardwareProvider for LinuxThermalProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = vec![
            Capability { kind: CapabilityKind::FanSpeedMonitoring, mode: AccessMode::ReadOnly, description: "Monitor fan speeds in RPM" }
        ];
        if self.platform_profile_supported {
            caps.push(Capability { kind: CapabilityKind::PlatformProfile, mode: AccessMode::ReadWrite, description: "ACPI platform thermal profiles" });
        }
        ProviderDescriptor { id: "linux-thermal", name: "Linux Thermal & Fan Provider", capabilities: caps }
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(self.platform_profile_supported || !self.hwmon_fan_paths.is_empty())
    }
}

#[async_trait::async_trait]
impl ThermalProvider for LinuxThermalProvider {
    async fn get_sensor_readings(&self) -> HardwareResult<Vec<SensorReading>> {
        let mut readings = Vec::new();
        for (i, p) in self.cpu_temp_paths.iter().enumerate() {
            if let Ok(raw) = fs::read_to_string(p) {
                if let Ok(milli_c) = raw.trim().parse::<f32>() {
                    let temp_c = milli_c / 1000.0;
                    readings.push(SensorReading {
                        label: format!("CPU Package {}", i),
                        temp_c,
                        is_critical: temp_c >= 95.0,
                    });
                }
            }
        }
        Ok(readings)
    }

    async fn get_platform_profile(&self) -> HardwareResult<PlatformProfileInfo> {
        if !self.platform_profile_supported {
            return Ok(PlatformProfileInfo::default());
        }
        let current = fs::read_to_string("/sys/firmware/acpi/platform_profile")
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|_| "unknown".into());

        Ok(PlatformProfileInfo {
            current,
            available: self.platform_profile_choices.clone(),
            supported: true,
        })
    }

    async fn set_platform_profile(&self, profile: &str) -> HardwareResult<()> {
        if !self.platform_profile_supported {
            return Err(HardwareError::UnsupportedCapability(CapabilityKind::PlatformProfile));
        }
        if !self.platform_profile_choices.contains(&profile.to_string()) {
            return Err(HardwareError::DriverError(format!("Invalid profile '{}'", profile)));
        }
        fs::write("/sys/firmware/acpi/platform_profile", profile).map_err(HardwareError::Io)?;
        Ok(())
    }

    async fn get_fan_devices(&self) -> HardwareResult<Vec<FanDevice>> {
        let mut devices = Vec::new();
        for (idx, label, path) in &self.hwmon_fan_paths {
            let rpm = fs::read_to_string(path)
                .ok()
                .and_then(|s| s.trim().parse::<u32>().ok())
                .unwrap_or(0);
            devices.push(FanDevice {
                index: *idx,
                label: label.clone(),
                current_rpm: rpm,
                is_controllable: false,
            });
        }
        Ok(devices)
    }
}
```
