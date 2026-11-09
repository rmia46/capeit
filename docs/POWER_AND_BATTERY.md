# CapeIt 1.0 — Power Supply & Battery Health Architecture

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Critical Bugs Resolved

CapeIt v0.2.8 had two major battery-related flaws:
1. **Hardcoded Adapter Path:** Checking `/sys/class/power_supply/AC/online`. On many OEM laptops (including Acer, Dell, and Lenovo), the adapter is named `ACAD` or `ADP1`, causing `ac_connected` to fail or default to `true`.
2. **Periodic Polling Overhead:** Reading battery telemetry every second generates continuous kernel timer interrupts, preventing the CPU package from entering deep C-states (C8/C10) while running on battery.

CapeIt 1.0 resolves both issues with **dynamic device discovery** and an **event-driven Netlink `kobject_uevent` architecture**.

---

## 2. Dynamic AC & Battery Telemetry Discovery

Instead of hardcoding paths, `capeitd` inspects all nodes under `/sys/class/power_supply/`:

### 2.1 Mains AC Detection
- Iterate all entries in `/sys/class/power_supply/`.
- Check if attribute `type` contains `"Mains"` or `"USB"`.
- If any node reports `online == "1"`, the system is determined to be connected to AC power.

### 2.2 Battery Telemetry & Health Calculation
For nodes with `type == "Battery"` (typically `BAT0` or `BAT1`):
- `status`: Current chemical state (`Charging`, `Discharging`, `Full`, `Not charging`).
- `capacity`: Charge level percentage (0–100%).
- `voltage_now` ($\mu\text{V}$) and `current_now` ($\mu\text{A}$): Microvolt and microamp readings.
- `power_now`: Instantaneous draw in microwatts ($\mu\text{W}$) (or calculated via $V \times I$).
- `cycle_count`: Cumulative lifetime discharge cycles.
- **Battery Health Percentage:**
  $$\text{Health (\%)} = \frac{\text{energy\_full}}{\text{energy\_full\_design}} \times 100\% \quad \text{or} \quad \frac{\text{charge\_full}}{\text{charge\_full\_design}} \times 100\%$$

---

## 3. Battery Charge Thresholds (Conservation Mode)

Lithium-ion cells held continuously at 100% capacity under elevated internal chassis heat (45–60°C) suffer accelerated chemical degradation, electrolyte breakdown, and eventual cell swelling.
Capping maximum state-of-charge between **60% and 80%** extends battery lifespan by up to 300%.

### 3.1 Kernel Sysfs Standard
- **`charge_control_end_threshold` (RW):** The maximum percentage above which charging ceases.
- **`charge_control_start_threshold` (RW):** The percentage below which charging resumes.

### 3.2 Vendor Driver Support Matrix
- **ASUS:** `/sys/class/power_supply/BAT*/charge_control_end_threshold` (supported natively via `asus-wmi`).
- **Lenovo ThinkPad:** `charge_control_start_threshold` and `charge_control_end_threshold` via `thinkpad_acpi`.
- **Lenovo IdeaPad / Legion:** `conservation_mode` (`1` caps at 60%, `0` allows 100%) via `ideapad_laptop`.
- **Framework & System76:** Native `charge_control_end_threshold`.

---

## 4. Event-Driven Netlink Uevent Listener

CapeIt 1.0 eliminates periodic battery polling by subscribing to kernel broadcast events via a Netlink socket (`NETLINK_KOBJECT_UEVENT`):

```mermaid
sequenceDiagram
    autonumber
    participant Kernel as Linux Kernel (power_supply)
    participant Netlink as Netlink Socket
    participant Daemon as capeitd (tokio-udev)
    participant Engine as Profile Engine
    participant Hardware as CPU & GPU Drivers
    participant GUI as Slint GUI Client

    Note over Kernel: User unplugs AC power cord
    Kernel->>Netlink: Broadcast kobject uevent:\nSUBSYSTEM=power_supply\nPOWER_SUPPLY_NAME=ACAD\nPOWER_SUPPLY_ONLINE=0
    Netlink->>Daemon: tokio-udev event received
    Daemon->>Engine: Trigger AC -> Battery Transition
    Engine->>Hardware: Switch platform_profile to "low-power"
    Engine->>Hardware: Switch EPP to "balance_power"
    Engine->>Hardware: Lock GPU to lowest idle clock (210 MHz)
    Engine->>GUI: Broadcast TelemetrySnapshot (ac_connected=false)
    GUI->>GUI: Update UI badge & profile selector
```

---

## 5. Concrete Rust Driver Implementation (`LinuxBatteryProvider`)

```rust
// crates/capeit-hw/src/battery.rs
use std::fs;
use std::path::{Path, PathBuf};
use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    Capability, CapabilityKind, AccessMode, ProviderDescriptor, 
    HardwareProvider, BatteryProvider, BatteryTelemetry
};

#[derive(Debug)]
pub struct LinuxBatteryProvider {
    ac_paths: Vec<PathBuf>,
    bat_path: Option<PathBuf>,
    charge_threshold_path: Option<PathBuf>,
}

impl LinuxBatteryProvider {
    pub fn probe() -> HardwareResult<Self> {
        let mut ac_paths = Vec::new();
        let mut bat_path = None;
        let mut charge_threshold_path = None;

        if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
            for entry in entries.flatten() {
                let p = entry.path();
                let p_type = fs::read_to_string(p.join("type")).unwrap_or_default().trim().to_string();

                if p_type == "Mains" || p_type == "USB" {
                    ac_paths.push(p.join("online"));
                } else if p_type == "Battery" && bat_path.is_none() {
                    let end_thresh = p.join("charge_control_end_threshold");
                    if end_thresh.exists() {
                        charge_threshold_path = Some(end_thresh);
                    }
                    bat_path = Some(p);
                }
            }
        }

        Ok(Self {
            ac_paths,
            bat_path,
            charge_threshold_path,
        })
    }
}

#[async_trait::async_trait]
impl HardwareProvider for LinuxBatteryProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = Vec::new();
        if self.charge_threshold_path.is_some() {
            caps.push(Capability {
                kind: CapabilityKind::BatteryChargeThreshold,
                mode: AccessMode::ReadWrite,
                description: "Battery charge control ceiling threshold",
            });
        }
        ProviderDescriptor { id: "linux-battery", name: "Linux Battery & Power Provider", capabilities: caps }
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(!self.ac_paths.is_empty() || self.bat_path.is_some())
    }
}

#[async_trait::async_trait]
impl BatteryProvider for LinuxBatteryProvider {
    async fn is_ac_connected(&self) -> HardwareResult<bool> {
        for path in &self.ac_paths {
            if let Ok(val) = fs::read_to_string(path) {
                if val.trim() == "1" {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    async fn get_battery_telemetry(&self) -> HardwareResult<BatteryTelemetry> {
        let bat = match &self.bat_path {
            Some(p) => p,
            None => return Ok(BatteryTelemetry::default()),
        };

        let status = fs::read_to_string(bat.join("status")).unwrap_or_else(|_| "Unknown".into()).trim().to_string();
        let capacity_pct = fs::read_to_string(bat.join("capacity"))
            .ok().and_then(|s| s.trim().parse::<u8>().ok()).unwrap_or(0);
        let cycle_count = fs::read_to_string(bat.join("cycle_count"))
            .ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(0);

        let power_w = fs::read_to_string(bat.join("power_now"))
            .ok().and_then(|s| s.trim().parse::<f32>().ok())
            .map(|uw| uw / 1_000_000.0)
            .unwrap_or(0.0);

        // Compute health percentage
        let health_pct = if let (Ok(full), Ok(design)) = (
            fs::read_to_string(bat.join("charge_full")),
            fs::read_to_string(bat.join("charge_full_design")),
        ) {
            if let (Ok(f), Ok(d)) = (full.trim().parse::<f32>(), design.trim().parse::<f32>()) {
                if d > 0.0 { (f / d) * 100.0 } else { 100.0 }
            } else { 100.0 }
        } else { 100.0 };

        let threshold = self.charge_threshold_path.as_ref()
            .and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<u8>().ok());

        Ok(BatteryTelemetry {
            present: true,
            status,
            capacity_pct,
            power_w,
            health_pct,
            cycle_count,
            charge_threshold_end: threshold,
            supports_charge_control: self.charge_threshold_path.is_some(),
        })
    }

    async fn set_charge_threshold(&self, stop_pct: u8) -> HardwareResult<()> {
        let path = self.charge_threshold_path.as_ref()
            .ok_or_else(|| HardwareError::UnsupportedCapability(CapabilityKind::BatteryChargeThreshold))?;
        let clamped = stop_pct.clamp(20, 100);
        fs::write(path, clamped.to_string()).map_err(HardwareError::Io)?;
        Ok(())
    }
}
```
