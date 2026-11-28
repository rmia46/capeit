# CapeIt 1.0 Fan Control Architecture & Subsystem Specification

## 1. Overview

CapeIt 1.0 introduces a modular hardware thermal and cooling management subsystem designed for modern Linux gaming laptops and workstations. The architecture decouples hardware discovery, kernel sysfs actuation, profile automation, and user interface representation across a multi-tier IPC architecture.

```
+-------------------------------------------------------------+
|                      CapeIt GUI (Slint)                     |
|  - Interactive Fan Curve Visualizer & Precision Controls    |
|  - Preset Selection (Quiet, Balanced, Aggressive, Max)      |
|  - CyberSlider & Direct Numerical Input                     |
+-------------------------------------------------------------+
                               |
                               | IPC (Unix Domain Socket / Streaming Protocol)
                               v
+-------------------------------------------------------------+
|                       capeitd (Daemon)                      |
|  - Request Envelope Authorization (Tier 1 vs Tier 2)        |
|  - Curve Validation & Bounds Enforcement                    |
|  - Dynamic Sensor Polling & Interpolation Loop              |
+-------------------------------------------------------------+
                               |
                               | capeit-hw Abstraction
                               v
+-------------------------------------------------------------+
|                   Thermal Hardware Backends                 |
|  - Standard Linux hwmon (`pwmX`, `pwmX_enable`)             |
|  - Acer PredatorSense / NitroSense / Linuwu-Sense WMI       |
|  - ACPI Platform Profiles (`platform_profile`)              |
+-------------------------------------------------------------+
```

## 2. Fan Operating Modes

CapeIt supports three distinct fan operating modes defined in [`FanMode`](file:///data/rspace/codespace/projects/capeit/crates/capeit-core/src/telemetry.rs):

| Mode | Enumeration | Description |
| :--- | :--- | :--- |
| **Automatic** | `FanMode::Auto` | Complete delegation to embedded controller (EC) and ACPI BIOS firmware. Restores `pwmX_enable=2` or Acer WMI `0`. |
| **Fixed Manual** | `FanMode::Fixed(u8)` | Constant target fan duty cycle (0% to 100%). Overrides firmware cooling logic; clamped to hardware safety limits. |
| **Dynamic Curve** | `FanMode::Curve` | Custom piecewise linear temperature-to-speed mapping evaluated continuously against selected hardware thermal sensors. |

## 3. IPC Message Protocol

Fan control operations communicate via framed JSON-RPC style messages over `/run/capeit/capeit.sock` (or `/tmp/capeit.sock`).

### 3.1 Commands

- **`Command::GetFans`**:
  Query all detected fan devices, current RPM readouts, controllability status, and active operating modes.
  *Tier 1 Authorization (Unprivileged read access).*
- **`Command::SetFanSpeed { fan_index: usize, speed_pct: u8 }`**:
  Manually lock a specific fan to a fixed duty cycle percentage (0–100%).
  *Tier 2 Authorization (Root or `wheel`/`sudo` group required).*
- **`Command::SetFanAuto { fan_index: usize }`**:
  Restore standard firmware/EC thermal control for the designated fan and clear any registered custom curves.
  *Tier 2 Authorization.*
- **`Command::SetFanCurve { curve: FanCurve }`**:
  Register an active temperature-to-speed curve for runtime evaluation.
  *Tier 2 Authorization.*

### 3.2 Telemetry Streaming

Fan speeds (RPM) and active thermal sensor temperatures are included in every periodic `TelemetryBroadcast` frame emitted by `capeitd`, allowing real-time GUI updates without blocking manual actuation requests.
