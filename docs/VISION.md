# CapeIt 1.0 — Product Vision & Philosophy

> **Target Version:** 1.0.0  
> **Status:** Approved Architectural Baseline  
> **Author:** CapeIt Architecture Team  

---

## 1. Problem Statement

Linux exposes rich, low-level hardware control interfaces across the kernel:
- CPU frequency scaling via `cpufreq`, `intel_pstate`, and `amd_pstate`
- Package power envelopes via `powercap` (Intel/AMD RAPL)
- Dedicated GPU clocks and power caps via NVML and DRM sysfs
- Platform thermal curves and acoustic profiles via ACPI `platform_profile`
- Battery health and charging limits via `power_supply` class attributes

However, these capabilities are deeply fragmented across disparate CLI tools (`cpupower`, `nvidia-smi`, `intel-undervolt`, `lm_sensors`, `tlp`), non-standard shell scripts, distribution-specific daemons, and vendor-specific out-of-tree hacks. Users on Linux laptops face:
1. **Tooling Fragmentation:** Maintaining complex scripts combining `sed` on `/etc/intel-undervolt.conf`, `nvidia-smi` lock commands, and `cpupower`.
2. **Daemon Conflicts:** Tools like `TLP`, `auto-cpufreq`, and `power-profiles-daemon` competing for identical sysfs nodes, causing write thrashing, cache corruption, and elevated battery consumption.
3. **Severe Laptop Inefficiencies:** Unmonitored continuous polling that pulls discrete GPUs out of deep low-power sleep (D3cold), draining battery in less than two hours.
4. **Security Vulnerabilities:** Naive scripts and prototypes opening world-writable sockets or executing arbitrary unsanitized root commands.

---

## 2. Product Mission

**CapeIt** is a modular, laptop-first Linux performance management system.

The core mission: **The user interacts with CapeIt — never needing to understand which underlying Linux utility, kernel driver, or MSR interface controls each piece of hardware.**

CapeIt provides:
- A privileged background daemon (`capeitd`) that communicates natively with Linux kernel subsystems (`sysfs`, `powercap`, `hwmon`, ACPI `platform_profile`) and vendor libraries (NVML dynamic FFI).
- A first-class, scriptable CLI (`capeit`) for direct terminal control, automation, and headless deployments.
- A fast, modern Slint desktop GUI (`capeit-gui`) for real-time visualization and profile switching.
- A synchronized profile engine that coordinates CPU, GPU, platform thermal modes, and battery health in a unified, safe feedback loop.

---

## 3. Core Principles

### 3.1 CLI-First, GUI-Supported
The CLI and GUI are peer clients to the same privileged management daemon. Every meaningful configuration, monitoring query, and profile transition available in the GUI must have an exact equivalent in the CLI. The GUI does not contain hardware logic.

### 3.2 Dynamic Hardware Discovery & Zero Fake Controls
Systems vary widely:
- Intel Core with Hybrid P/E-cores vs AMD Ryzen APUs.
- NVIDIA GeForce with NVML vs AMD Radeon with DRM sysfs vs Intel Arc.
- Laptops with ACPI `platform_profile` vs desktops with direct Super I/O PWM fan control.

CapeIt dynamically probes available interfaces at startup and reflects exact capability states:
- **Supported & Writable**
- **Supported & Read-Only**
- **Unsupported Hardware**
- **Missing Kernel Interface / Missing Driver**
- **Temporarily Unavailable / Suspended (e.g. dGPU in D3cold)**

No placeholder or fake controls are rendered. If a laptop does not expose battery charge thresholds, the charge slider is omitted from the UI and CLI schema.

### 3.3 Native Implementation First
CapeIt interacts directly with in-kernel Linux subsystems rather than wrapping external CLI binaries:
- Direct sysfs reads/writes for `cpufreq`, `intel_pstate`, `amd_pstate`, and `powercap/intel-rapl`.
- In-process dynamic FFI binding to `libnvidia-ml.so` via `nvml-wrapper` rather than spawning `nvidia-smi` subprocesses.
- Direct Netlink `kobject_uevent` socket monitoring for instantaneous AC/Battery transitions.
- Native `hwmon` and ACPI `platform_profile` control.

External utilities are only used as optional backends when native kernel interfaces are impractical or unsupported.

### 3.4 Laptop-First Design
Laptops present constraints distinct from desktop towers:
- **Shared Thermal Budgets:** Heatpipes are shared between CPU and GPU; thermal runaway in one directly throttles the other.
- **Embedded Controllers (EC):** Cooling fans are governed by closed OEM microcode. Writing raw EC registers without safety boundaries risks hardware bricking and kernel ACPI deadlocks.
- **Hybrid Graphics & RTD3:** Querying a sleeping dGPU wakes it up. CapeIt enforces non-waking pre-flight checks before polling.
- **Battery Preservation:** Sustained 100% state-of-charge under gaming heat causes battery swelling and rapid capacity loss. CapeIt manages charge thresholds (e.g. 80% ceiling) natively.

### 3.5 Absolute Hardware Safety & Reliability
Hardware modifications are privileged and potentially dangerous:
- Input parameters are validated against hardware-defined safe boundaries before transmission to drivers.
- Transactional profile application with automatic rollback restores prior state if an intermediate hardware actuation fails.
- The daemon enforces strict Unix socket credentials (`SO_PEERCRED`), eliminating unauthenticated local root execution.
- CapeIt distinguishes **requested state**, **applied state**, and **empirically observed hardware state**.
