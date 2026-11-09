# CapeIt 1.0 — System Architecture

> **Target Version:** 1.0.0  
> **Status:** Approved Architecture Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. High-Level System Overview

CapeIt 1.0 uses a privileged daemon and multi-client architecture over a secure Unix Domain Socket. All hardware discovery, telemetry sampling, safety enforcement, and driver actuation are centralized in `capeitd`. The CLI (`capeit`) and GUI (`capeit-gui`) are lightweight clients that communicate using a strongly typed, length-delimited wire protocol.

```mermaid
flowchart TD
    subgraph Clients [Client Layer (Unprivileged User Space)]
        CLI["capeit CLI (clap)"]
        GUI["capeit-gui (Slint GUI)"]
    end

    subgraph IPC [IPC Transport Layer]
        UDS["Unix Domain Socket: /run/capeit/capeit.sock\nLengthDelimitedCodec (4-byte header)\nPermissions: 0660 root:capeit"]
    end

    subgraph Daemon [Privileged Daemon: capeitd (Systemd)]
        Auth["Peer Credential Validator (SO_PEERCRED)"]
        Router["IPC Request Router & Dispatcher"]
        PubSub["Telemetry Broadcast Channel"]
        Engine["Profile & Policy Engine (Rule-based, Rollback)"]
        Registry["Provider Registry & Capability Matrix"]
        Uevent["Netlink Uevent Listener (AC/Battery Switcher)"]
    end

    subgraph Providers [Platform Hardware Drivers: capeit-hw]
        CPU_P["CpuProvider\n(sysfs cpufreq, intel_pstate, amd_pstate, RAPL, topology)"]
        GPU_P["GpuProvider\n(nvml-wrapper FFI, amdgpu sysfs, i915/xe)"]
        THM_P["ThermalProvider\n(hwmon, thermal_zone, platform_profile)"]
        BAT_P["BatteryProvider\n(power_supply, charge_control thresholds)"]
    end

    subgraph Kernel [Linux Kernel & Hardware Interfaces]
        K_CPU["/sys/devices/system/cpu/\n/sys/class/powercap/intel-rapl/"]
        K_GPU["libnvidia-ml.so / PCI RTD3\n/sys/class/drm/card*/"]
        K_THM["/sys/firmware/acpi/platform_profile\n/sys/class/hwmon/"]
        K_BAT["/sys/class/power_supply/"]
        K_NET["NETLINK_KOBJECT_UEVENT"]
    end

    CLI <-->|Request / Response| UDS
    GUI <-->|RPC & Streaming Telemetry| UDS
    UDS <--> Auth
    Auth --> Router
    Router --> Engine
    Router --> PubSub
    Engine --> Registry
    Uevent -.->|AC Online / Offline| Engine
    PubSub -.->|Broadcast Snapshot| UDS

    Registry --> CPU_P
    Registry --> GPU_P
    Registry --> THM_P
    Registry --> BAT_P

    CPU_P <--> K_CPU
    GPU_P <--> K_GPU
    THM_P <--> K_THM
    BAT_P <--> K_BAT
    K_NET -.-> Uevent
```

---

## 2. Workspace & Crate Decomposition

CapeIt 1.0 transitions from a monolithic prototype to a modular virtual Cargo workspace:

```
capeit/
├── Cargo.toml                      # Virtual workspace root
├── crates/
│   ├── capeit-core/                # Hardware traits, capability matrix, safety validators, profiles
│   ├── capeit-hw/                  # Platform providers: Sysfs, RAPL, NVML, AMDGPU, Hwmon, ACPI
│   ├── capeit-proto/               # Wire protocol, framing codecs, streaming messages, error codes
│   ├── capeitd/                    # Privileged daemon, Tokio runtime, Polkit/RBAC, systemd integration
│   ├── capeit-cli/                 # Headless clap-based CLI utility (replaces gmode)
│   └── capeit-gui/                 # Slint-based GUI client (desktop integration)
├── docs/                           # Architecture, specifications, ADRs, research
└── systemd/                        # Service units, sysusers, udev rules, Polkit policy
```

### 2.1 Crates Responsibility Matrix

| Crate | Primary Responsibilities | Key Dependencies |
| :--- | :--- | :--- |
| **`capeit-core`** | • `HardwareProvider` trait contracts<br>• `Capability` definitions & access modes<br>• Safety validation boundary types (`SafeCpuClock`, `Watts`)<br>• Profile schemas & inheritance rules | `serde`, `thiserror`, `async-trait` |
| **`capeit-hw`** | • Linux `sysfs` & `hwmon` driver implementations<br>• Dual RAPL powercap actuation<br>• In-process NVML FFI integration via `nvml-wrapper`<br>• AMD DRM & Intel Xe frequency controls<br>• ACPI `platform_profile` & Netlink uevent listener | `capeit-core`, `nvml-wrapper`, `nix`, `tracing` |
| **`capeit-proto`** | • Length-delimited framing codec (`LengthDelimitedCodec`)<br>• Strongly typed RPC `Command` and `DaemonMessage`<br>• Real-time `TelemetrySnapshot` wire model<br>• Structured error codes | `capeit-core`, `tokio-util`, `bytes`, `serde_json` |
| **`capeitd`** | • Systemd root service orchestrator<br>• Unix socket listener on `/run/capeit/capeit.sock`<br>• `SO_PEERCRED` caller authentication<br>• Transactional profile executor with automated rollback<br>• System-wide persistence in `/etc/capeit/profiles.toml` | `capeit-core`, `capeit-hw`, `capeit-proto`, `tokio`, `tracing-subscriber` |
| **`capeit-cli`** | • Direct command-line interaction (`status`, `apply`, `monitor`, `doctor`)<br>• Human-readable ANSI output & scriptable `--json`<br>• Conflict detection engine for competing daemons | `capeit-proto`, `clap`, `tokio`, `comfy-table` |
| **`capeit-gui`** | • Modern Slint desktop frontend<br>• Real-time non-blocking telemetry subscription<br>• Profile management, hardware compatibility badges, battery conservation toggles | `capeit-proto`, `slint`, `tokio` |

---

## 3. Component Interaction & Lifecycle

### 3.1 Daemon Startup Sequence
```mermaid
sequenceDiagram
    autonumber
    participant Systemd as systemd
    participant Daemon as capeitd
    participant Registry as ProviderRegistry
    participant Hardware as Hardware Subsystems
    participant Socket as /run/capeit/capeit.sock
    participant Uevent as Netlink Listener

    Systemd->>Daemon: ExecStart (/usr/bin/capeitd)
    Daemon->>Daemon: Initialize tracing & structured journald logger
    Daemon->>Registry: Probe Hardware Providers
    Registry->>Hardware: Inspect CPU (cpufreq, RAPL, topology)
    Registry->>Hardware: Inspect GPU (PCI runtime_status, NVML)
    Registry->>Hardware: Inspect Thermal (platform_profile, hwmon)
    Registry->>Hardware: Inspect Battery (power_supply, thresholds)
    Registry-->>Daemon: Return Active Capability Matrix
    Daemon->>Daemon: Load /etc/capeit/profiles.toml
    Daemon->>Hardware: Enforce Default Boot Profile (Transactional)
    Daemon->>Uevent: Spawn Netlink kobject_uevent listener
    Daemon->>Socket: Bind Unix Socket (/run/capeit/capeit.sock, 0660)
    Daemon->>Systemd: sd_notify(READY=1)
```

### 3.2 Client Connection & Request Execution
```mermaid
sequenceDiagram
    autonumber
    participant Client as capeit-cli / capeit-gui
    participant Socket as Unix Domain Socket
    participant Auth as SO_PEERCRED Checker
    participant Executor as Profile Executor
    participant Hardware as Kernel / Drivers

    Client->>Socket: Connect()
    Socket->>Auth: getsockopt(SO_PEERCRED)
    Auth-->>Socket: Identity (UID, GID, PID)
    alt Unauthorized User
        Auth-->>Client: Close stream / Permission Denied
    else Authorized Peer
        Client->>Socket: Send Framed Command (Length + JSON)
        Socket->>Executor: Dispatch Validated Command
        Executor->>Executor: Check Safety Boundaries (Clamping)
        Executor->>Hardware: Apply Hardware Changes
        alt Hardware Success
            Hardware-->>Executor: OK
            Executor-->>Client: Send Framed Response (Success)
        else Hardware Failure
            Hardware-->>Executor: Error
            Executor->>Hardware: Trigger Rollback Stack (Restore Prior State)
            Executor-->>Client: Send Framed Response (Error + Rolled Back)
        end
    end
```

---

## 4. Key Architectural Decisions (Summary)

1. **Native Sysfs over Subprocesses:** Eliminate `cpupower`, `nvidia-smi`, `intel-undervolt`, and `inxi`. Direct virtual file I/O reduces actuation latency from milliseconds to microseconds.
2. **Non-Waking GPU Polling:** Check `/sys/bus/pci/devices/<BUS>/power/runtime_status` prior to invoking GPU driver APIs. When the GPU is in D3cold, return `[SUSPENDED]` without touching the PCIe bus.
3. **Length-Delimited IPC:** Replace raw buffer reading with 4-byte length-delimited JSON frames over `/run/capeit/capeit.sock`.
4. **Peer Authentication:** Inspect caller credentials using `SO_PEERCRED` on every socket accept, enforcing group ownership (`capeit`) and root/Polkit validation for hardware modifications.
5. **ACPI Platform Profile Integration:** Treat `/sys/firmware/acpi/platform_profile` as the foundational thermal and acoustic management layer on modern laptops.
