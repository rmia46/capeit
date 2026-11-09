# CapeIt Architecture

```mermaid
flowchart TD
    subgraph UserSpace [User Space]
        GUI["capeit-gui (Slint UI)"]
        Cache["~/.cache/capeit/sys_info.json"]
        INXI["inxi (Hardware Specs)"]
    end

    subgraph IPC [IPC Layer]
        UDS["Unix Domain Socket (/tmp/capeit.sock)\nJSON Protocol"]
    end

    subgraph RootSpace [Root / Privileged Space]
        Daemon["capeitd (Tokio Daemon)"]
        ConfigFile["~/.config/capeit/config.toml"]
        SysFS["/sys & /proc (Sensors, Clocks, Uptime)"]
        NV["nvidia-smi (GPU Sensors & Clock Lock)"]
        CPU["cpupower (CPU Frequency Limits)"]
        UV["intel-undervolt (/etc/intel-undervolt.conf)"]
    end

    GUI <-->|Action / DaemonResponse| UDS
    UDS <--> Daemon
    GUI -.->|Reads/Writes Cache| Cache
    GUI -.->|Async Spawn| INXI

    Daemon -->|Polls Telemetry| SysFS
    Daemon -->|Polls & Sets Clocks| NV
    Daemon -->|Sets Frequencies| CPU
    Daemon -->|Sets Power / TJOffset| UV
    Daemon <-->|Loads/Saves Profiles| ConfigFile
```

## 1. Components & Roles

### [`capeit-common`](file:///data/rspace/codespace/projects/capeit/capeit-common)
- **Shared Data Contracts**:
  - `Action`: Enum describing client-to-daemon requests (`GetTelemetry`, `GetConfig`, `ApplyPowerProfile`, `SetCpuMaxClock`, etc.).
  - `DaemonResponse`: Enum for daemon replies (`Telemetry(Telemetry)`, `Config(Config)`, `Ok`, `Error(String)`).
  - `Telemetry`: Real-time system state (CPU/GPU temps, usages, clock speeds, VRAM, RAM, AC power status, throttling flags, active limits).
  - `PowerProfile` & `ThermalProfile`: Profile parameters for CPU frequencies, GPU locked clocks, and TDP package power (PL1/PL2).

### [`capeitd`](file:///data/rspace/codespace/projects/capeit/capeitd)
- **Background Daemon**: Runs as root via `capeitd.service`.
- **Telemetry Loop**: Gathers telemetry every 1000ms:
  - CPU usage: Calculated from differential idle vs. total ticks in `/proc/stat`.
  - CPU temperature: Discovered through `/sys/class/thermal/thermal_zone*/type` (`x86_pkg_temp`, `acpitz`, `TCPU`).
  - CPU clock: Read from `/sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq`.
  - GPU telemetry: Query executed against `nvidia-smi --query-gpu=...`.
  - Memory & Uptime: Parsed from `/proc/meminfo` and `/proc/uptime`.
- **Hardware Actuation**:
  - CPU frequency scaling via `cpupower frequency-set -u <MHz>`.
  - GPU clocks and thermal targets via `nvidia-smi --lock-gpu-clocks` and `-gpu-target-temp`.
  - Package power limits and thermal offset via `/etc/intel-undervolt.conf` and `intel-undervolt apply`.

### [`capeit-gui`](file:///data/rspace/codespace/projects/capeit/capeit-gui)
- **GUI Engine**: Built with Slint toolkit (1.16) utilizing a dark Nordic color palette (`theme.slint`).
- **Telemetry Loop**: Uses an asynchronous Tokio task connected to `/tmp/capeit.sock`. Polls telemetry every 1 second and forwards actions generated from UI buttons and sliders.
- **Hardware Info Caching**: Invokes `inxi -Fxz -c0` once asynchronously and caches the parsed result in `~/.cache/capeit/sys_info.json` to prevent repeated heavy CLI calls.
