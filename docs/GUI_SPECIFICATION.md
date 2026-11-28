# CapeIt 1.0 — GUI Specification (`capeit-gui`)

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. GUI Engine Evaluation: Retaining Slint

The existing GUI prototype in `capeit-gui` is built using the **Slint** GUI toolkit (v1.16).
An architectural assessment evaluated whether to retain Slint or migrate to GTK4/Adwaita or Qt6:
- **Decision:** **Retain Slint**.
- **Justification:**
  1. **Near-Zero Memory Footprint:** A running Slint window consumes ~15 MB RSS, compared to 300+ MB for Electron (TUXEDO Control Center) or 60+ MB for complex Qt/GTK suites.
  2. **Zero-Overhead Vector/Software Rendering:** Slint compiles UI markup directly into native Rust structs with zero runtime virtual DOM or webview interpretation.
  3. **High Architectural Quality of Existing Prototype:** The Nordic dark palette (`theme.slint`) and modular components (`widgets.slint`) in `capeit-gui` are exceptionally well designed, responsive, and need only connection to the new streaming proto crate.

---

## 2. Navigation & View Layout

The UI maintains a fixed sidebar layout with a dynamic content viewport (minimum window size: 1200x800):

```
+------------------+-------------------------------------------------------------+
| CapeIt (Logo)    | Top Bar: Profile Badge | Power Source | Throttled Status    |
+------------------+-------------------------------------------------------------+
| [⚡ Dashboard]   |                                                             |
| [⚙ Profiles]     |                   DYNAMIC CONTENT VIEWPORT                  |
| [🎛 Manual Tune] |                                                             |
| [🔋 Battery]     |       (Renders Dashboard, Profile Manager, Sliders,         |
| [🔍 Diagnostics] |        Hardware Discovery, or Conflict Doctor)              |
| [ℹ About]        |                                                             |
+------------------+-------------------------------------------------------------+
```

---

## 3. Screen Specifications

### 3.1 Dashboard View
The central operational screen:
- **CPU Hub Card:**
  - Real-time CPU Usage (%) gauge.
  - CPU Package Temperature (°C) with color threshold: Green (<70°C), Yellow (70–85°C), Red (>85°C).
  - Package Power draw in Watts (calculated from `energy_uj`).
  - Average Operating Frequency (MHz) and active EPP hint.
- **GPU Hub Card:**
  - If GPU is in D3cold: Card renders in dimmed low-power state with badge `[SUSPENDED (D3cold)]` and 0W power draw.
  - If GPU is active: Core temperature, Graphics clock speed, VRAM usage bar, and real-time TGP wattage.
- **Acoustics & Fans Card:**
  - Real-time tachometer RPM for CPU Fan and GPU Fan.
- **System Memory:**
  - Physical RAM utilization bar (GB used / total).

### 3.2 Profiles View
- Displays cards for all configured profiles (`powersave`, `balanced`, `performance`, `gaming`, custom).
- Shows active profile indicator.
- Allows one-click switching with visual confirmation toast.
- Provides "Create Custom Profile" and "Edit Profile" modals containing:
  - Profile name and description.
  - CPU max MHz ceiling and EPP hint.
  - Package power limits: PL1 (sustained W) and PL2 (burst W).
  - GPU locked clock target (MHz) and TGP power cap (W).
  - Linked ACPI platform profile (`quiet`, `balanced`, `performance`).

### 3.3 Manual Tuning View
Exposes fine-grained hardware sliders:
- **CPU Frequency Ceiling Slider:** 800 MHz to hardware maximum.
- **CPU PL1 & PL2 Power Limit Sliders:** 10 W to 150 W.
- **Intel Hybrid E-Core Toggle:** Switch to hotplug E-cores online/offline dynamically.
- **GPU Locked Clock Slider:** 210 MHz to 2500+ MHz.
- **ACPI Platform Profile Selector:** Radio buttons or drop-down matching `platform_profile_choices`.
- **Dynamic Gating:** If a capability is `Unsupported` or `MissingPermissions`, the slider is hidden or disabled with an explanatory tooltip.

### 3.4 Battery & Power View
- Power source indicator: `AC Connected` vs `Running on Battery`.
- Battery capacity percentage and health gauge ($\text{charge\_full} / \text{charge\_full\_design}$).
- Real-time battery discharge rate in Watts.
- Cumulative cycle count.
- **Battery Health Conservation Slider:** Max charge ceiling slider (e.g. 60%, 80%, 100%) if `charge_control_end_threshold` is supported.

### 3.5 Diagnostics View (`capeit doctor`)
- Renders the results of the service conflict check and capability discovery report.
- Displays detected kernel drivers, active sysfs nodes, and alerts if conflicting daemons (`TLP`, `ppd`, `auto-cpufreq`) are running.
- One-click "Copy System Diagnostics" button to export technical JSON reports for troubleshooting.

---

## 4. Real-Time Telemetry Subscription Flow

Instead of the GUI polling the daemon every 1000ms with individual RPC queries, `capeit-gui` leverages the streaming Pub-Sub protocol:
1. On startup, the GUI connects to `/run/capeit/capeit.sock` and sends `Command::SubscribeTelemetry { interval_ms: 1000 }`.
2. The daemon pushes `DaemonMessage::TelemetryBroadcast(snapshot)` frames every second.
3. The background Tokio task receives the frame and invokes `slint::invoke_from_event_loop(...)` to update reactive UI properties on the main thread.
4. If the socket closes, the GUI transitions to a red "Daemon Reconnecting..." header banner and attempts reconnection every 2 seconds.
