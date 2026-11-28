# CapeIt 1.0 — CLI Specification (`capeit`)

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Overview & Purpose

The `capeit` CLI replaces the legacy 147-line Bash script (`gmode`). Built with `clap` (v4, derive API), it connects directly to the `capeitd` Unix Domain Socket as an unprivileged or administrative client.

**Guiding Principles:**
1. **Full Operational Parity:** Every control available in the Slint GUI is accessible via the CLI.
2. **Script-Friendly:** Every command supports both formatted human-readable ANSI output (with UTF-8 tables) and raw `--json` machine-readable output.
3. **Consistent Error Codes:** Standardized exit codes (0 = Success, 1 = Generic Error, 2 = Hardware Limit Validation Failed, 3 = Permission Denied, 4 = Daemon Unreachable).
4. **Diagnostic Integrity (`capeit doctor`):** Audits running services, detects conflicting daemons (`TLP`, `auto-cpufreq`, `power-profiles-daemon`), and checks kernel sysfs permissions.

---

## 2. Command Hierarchy

```
capeit
├── status                     # Live system snapshot (CPU, GPU, thermal, battery)
├── monitor                    # Real-time terminal dashboard (curses/live streaming)
├── hardware                   # Physical hardware detection & DMI specifications
├── capabilities               # Verified capability matrix (RW vs RO vs Unsupported)
│
├── profile
│   ├── list                   # List available profiles and mark active
│   ├── apply <NAME>           # Enforce profile immediately
│   ├── show <NAME>            # Display full profile parameters (TDP, clocks, EPP)
│   ├── create                 # Interactive profile builder
│   └── delete <NAME>          # Delete custom profile
│
├── cpu
│   ├── status                 # Detailed CPU policies, governors, EPP, and RAPL limits
│   ├── frequency --max <MHZ>  # Clamp maximum frequency ceiling across all policies
│   ├── governor <GOVERNOR>    # Set governor (powersave, performance, schedutil)
│   ├── epp <HINT>             # Set EPP (performance, balance_performance, etc.)
│   ├── turbo <on|off>         # Toggle hardware turbo/boost
│   ├── power --pl1 <W> --pl2 <W> # Set package power limits
│   └── e-cores <on|off>       # Toggle Intel Hybrid E-cores online/offline
│
├── gpu
│   ├── status                 # Detailed GPU clocks, power draw, temperature, sleep state
│   ├── clock --lock <MHZ>     # Lock GPU core frequency
│   ├── clock --range <MIN> <MAX> # Set locked frequency window
│   ├── clock --reset          # Restore driver dynamic boosting
│   └── power --limit <WATTS>  # Set TGP power cap
│
├── thermal
│   ├── status                 # Thermal zones, platform profile, and fan RPM
│   └── profile <NAME>         # Set ACPI platform profile (quiet, balanced, performance)
│
├── battery
│   ├── status                 # Battery health, charge rate, capacity, and cycle count
│   └── threshold <PERCENT>    # Set maximum charge ceiling (e.g. 80)
│
└── doctor                     # Inspect conflicts, socket permissions, and driver health
```

---

## 3. Command Output Examples

### 3.1 `capeit status`
```text
$ capeit status
CAPEIT HARDWARE STATUS [AC POWER CONNECTED]
Active Profile: balanced | Platform Mode: balanced | System Health: OPTIMAL

CPU: Intel(R) Core(TM) i5-14500HX (20 Threads: 6P + 8E)
  Package Power: 28.4 W / 30.0 W PL1 (Tau: 56s)
  Temperature:   58.0°C | Avg Clock: 2,420 MHz
  EPP Bias:      balance_performance | Turbo: Enabled

GPU: NVIDIA GeForce RTX 4050 Max-Q / Mobile [ACTIVE]
  Power Draw:    14.2 W / 100.0 W TGP
  Temperature:   54.0°C | Core Clock: 1,905 MHz (Locked)
  VRAM Usage:    1,210 MB / 6,141 MB (19.7%)

THERMAL & ACOUSTICS:
  CPU Fan:       2,439 RPM
  GPU Fan:       2,307 RPM

BATTERY (BAT1):
  Charge Level:  80% [NOT CHARGING - CAP ACTIVE]
  Health:        79.6% (Design: 57.5 Wh, Full: 45.8 Wh, 142 Cycles)
```

### 3.2 `capeit status --json`
```json
{
  "ac_connected": true,
  "active_profile": "balanced",
  "platform_profile": "balanced",
  "is_throttled": false,
  "cpu": {
    "name": "Intel(R) Core(TM) i5-14500HX",
    "usage_pct": 14.5,
    "package_temp_c": 58.0,
    "package_power_w": 28.4,
    "epp": "balance_performance",
    "turbo": true
  },
  "gpu": {
    "name": "NVIDIA GeForce RTX 4050 Max-Q / Mobile",
    "is_suspended": false,
    "temp_c": 54.0,
    "clock_mhz": 1905,
    "power_w": 14.2,
    "vram_used_mb": 1210,
    "vram_total_mb": 6141
  },
  "fans": [
    { "label": "CPU Fan", "rpm": 2439 },
    { "label": "GPU Fan", "rpm": 2307 }
  ]
}
```

### 3.3 `capeit doctor` (Conflict Auditor)
```text
$ capeit doctor
Running CapeIt Hardware & Service Health Audit...

[✓] Kernel Version: 7.3.3-1-cachyos (Supported)
[✓] Socket Path: /run/capeit/capeit.sock (Mode 0660 root:capeit)
[✓] Linux RAPL Interface: /sys/class/powercap/intel-rapl (Available & Writable)
[✓] ACPI Platform Profile: /sys/firmware/acpi/platform_profile (Available, driver: acer-wmi)
[✓] NVIDIA Driver & NVML: libnvidia-ml.so loaded (Driver 620.70.06)

SERVICE CONFLICT CHECK:
[!] Warning: 'power-profiles-daemon.service' is currently ACTIVE.
    Risk: May overwrite platform_profile changes made by CapeIt.
    Recommendation: Run 'sudo systemctl mask power-profiles-daemon' or enable CapeIt Hybrid Mode.
[✓] TLP service: Disabled (No conflict)
[✓] auto-cpufreq service: Disabled (No conflict)

All critical hardware checks passed.
```

---

## 4. Error Handling & Exit Codes

| Exit Code | Meaning | Example Scenario |
| :--- | :--- | :--- |
| `0` | Success | Operation executed and validated. |
| `1` | Generic Error | Internal daemon fault, I/O error. |
| `2` | Validation Error | Requested CPU frequency below 800 MHz or wattage exceeds ceiling. |
| `3` | Permission Denied | Caller not in `capeit` group or Polkit authorization rejected. |
| `4` | Daemon Unreachable | Socket `/run/capeit/capeit.sock` does not exist or daemon is stopped. |
| `5` | Hardware Unsupported | Invoking battery charge threshold on unsupported OEM motherboard. |
