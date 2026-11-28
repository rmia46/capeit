# CapeIt 1.0 Documentation Suite

Welcome to the **CapeIt 1.0** architectural specification and engineering blueprint directory. This documentation suite serves as the single source of truth for the implementation of the CapeIt Linux laptop performance management system.

---

## 1. Recommended Reading Order

For engineers, maintainers, and autonomous coding agents onboarding to the CapeIt 1.0 project, follow this recommended sequence:

1. **Start Here:**
   - [docs/IMPLEMENTATION_START_HERE.md](file:///data/rspace/codespace/projects/capeit/docs/IMPLEMENTATION_START_HERE.md) — Initial tasks, workspace restructuring, inviolable architectural invariants, and milestone 1 instructions.
2. **Vision & Requirements:**
   - [docs/VISION.md](file:///data/rspace/codespace/projects/capeit/docs/VISION.md) — Product philosophy, problem statement, and guiding design principles.
   - [docs/REQUIREMENTS.md](file:///data/rspace/codespace/projects/capeit/docs/REQUIREMENTS.md) — Complete functional (FR) and non-functional (NFR) technical requirements.
3. **Architecture & Foundation:**
   - [docs/ARCHITECTURE.md](file:///data/rspace/codespace/projects/capeit/docs/ARCHITECTURE.md) — System topology, crate decomposition, component lifecycles, and sequence flows.
   - [docs/HARDWARE_ABSTRACTION.md](file:///data/rspace/codespace/projects/capeit/docs/HARDWARE_ABSTRACTION.md) — Provider trait design (`CpuProvider`, `GpuProvider`, `ThermalProvider`, `BatteryProvider`).
   - [docs/CAPABILITY_MODEL.md](file:///data/rspace/codespace/projects/capeit/docs/CAPABILITY_MODEL.md) — Dynamic discovery state machine, "Zero Fake Controls" philosophy, and sample discovery report.
   - [docs/HARDWARE_SUPPORT_MATRIX.md](file:///data/rspace/codespace/projects/capeit/docs/HARDWARE_SUPPORT_MATRIX.md) — Empirical hardware support matrix (Intel 8th-14th Gen, AMD Zen, NVIDIA, AMD Radeon, Intel Arc).
4. **Subsystem Specifications:**
   - [docs/CPU_MANAGEMENT.md](file:///data/rspace/codespace/projects/capeit/docs/CPU_MANAGEMENT.md) — Native `cpufreq`, EPP, dual-RAPL powercap limits, and Intel Hybrid E-core hotplugging.
   - [docs/GPU_MANAGEMENT.md](file:///data/rspace/codespace/projects/capeit/docs/GPU_MANAGEMENT.md) — In-process NVML FFI, locked clocks, TGP power caps, and RTD3 non-waking battery protection.
   - [docs/THERMAL_AND_FAN_MANAGEMENT.md](file:///data/rspace/codespace/projects/capeit/docs/THERMAL_AND_FAN_MANAGEMENT.md) — ACPI `platform_profile`, `POLLPRI` hotkey syncing, `hwmon` sensor/fan classification.
   - [docs/POWER_AND_BATTERY.md](file:///data/rspace/codespace/projects/capeit/docs/POWER_AND_BATTERY.md) — Dynamic Mains AC detection, battery health telemetry, charge thresholds, and Netlink uevent transitions.
5. **Security, Transport & Execution:**
   - [docs/SECURITY_MODEL.md](file:///data/rspace/codespace/projects/capeit/docs/SECURITY_MODEL.md) — `SO_PEERCRED` authentication, `/run/capeit/capeit.sock` permissions, Polkit, and systemd sandboxing.
   - [docs/IPC_PROTOCOL.md](file:///data/rspace/codespace/projects/capeit/docs/IPC_PROTOCOL.md) — 4-byte length-delimited framing codec, RPC commands, and pub-sub streaming.
   - [docs/PROFILE_ENGINE.md](file:///data/rspace/codespace/projects/capeit/docs/PROFILE_ENGINE.md) — Compound profile schemas, atomic rollback on failure, and boot profile enforcement.
   - [docs/TELEMETRY_AND_DIAGNOSTICS.md](file:///data/rspace/codespace/projects/capeit/docs/TELEMETRY_AND_DIAGNOSTICS.md) — Zero-allocation sysfs reader and evidence-based throttling diagnostics.
6. **Interfaces, Testing & Delivery:**
   - [docs/CLI_SPECIFICATION.md](file:///data/rspace/codespace/projects/capeit/docs/CLI_SPECIFICATION.md) — Unified `capeit` CLI hierarchy, ANSI tables, `--json`, and `capeit doctor`.
   - [docs/GUI_SPECIFICATION.md](file:///data/rspace/codespace/projects/capeit/docs/GUI_SPECIFICATION.md) — Retaining Slint toolkit, screen layouts, and non-blocking streaming integration.
   - [docs/TESTING_STRATEGY.md](file:///data/rspace/codespace/projects/capeit/docs/TESTING_STRATEGY.md) — Three-tier test pyramid: property-based tests, virtual sysfs mocks, and ephemeral socket harnesses.
   - [docs/DEPENDENCY_MANAGEMENT.md](file:///data/rspace/codespace/projects/capeit/docs/DEPENDENCY_MANAGEMENT.md) — Native-first dependency tiers and distribution package detection.
   - [docs/PACKAGING_AND_INSTALLATION.md](file:///data/rspace/codespace/projects/capeit/docs/PACKAGING_AND_INSTALLATION.md) — Arch Linux `PKGBUILD`, Fedora `.spec`, and Debian package rules.
   - [docs/DEVELOPMENT_ROADMAP.md](file:///data/rspace/codespace/projects/capeit/docs/DEVELOPMENT_ROADMAP.md) — 6-phase implementation roadmap and milestone definitions.

---

## 2. Architectural Decision Records (ADRs)

Key architectural decisions are documented in the [ADR/](file:///data/rspace/codespace/projects/capeit/docs/ADR) directory:
- [ADR 0001: Core Workspace & Multi-Crate Architecture](file:///data/rspace/codespace/projects/capeit/docs/ADR/0001-core-architecture.md)
- [ADR 0002: Dynamic Hardware Provider Registration & Capability Reflection](file:///data/rspace/codespace/projects/capeit/docs/ADR/0002-hardware-provider-model.md)
- [ADR 0003: IPC Transport, Framing & Streaming Pub-Sub](file:///data/rspace/codespace/projects/capeit/docs/ADR/0003-ipc-design.md)
- [ADR 0004: Privilege Model, Peer Authentication & Socket Security](file:///data/rspace/codespace/projects/capeit/docs/ADR/0004-privilege-model.md)
- [ADR 0005: Laptop Power Optimization & Thermal Safety Safeguards](file:///data/rspace/codespace/projects/capeit/docs/ADR/0005-power-and-thermal-safety.md)

---

## 3. Background Research Reports

In-depth technical investigations are located in the [research/](file:///data/rspace/codespace/projects/capeit/docs/research) directory:
- [research/EXISTING_PROJECTS.md](file:///data/rspace/codespace/projects/capeit/docs/research/EXISTING_PROJECTS.md) — Benchmark comparison against LACT, CoolerControl, TCC, TLP, ppd, and auto-cpufreq.
- [research/LINUX_HARDWARE_INTERFACES.md](file:///data/rspace/codespace/projects/capeit/docs/research/LINUX_HARDWARE_INTERFACES.md) — Comprehensive sysfs paths, RAPL powercap, and RTD3 low-power states.
- [research/RUST_ECOSYSTEM.md](file:///data/rspace/codespace/projects/capeit/docs/research/RUST_ECOSYSTEM.md) — Evaluation of Rust libraries (`nvml-wrapper`, `nix`, `tokio`, `slint`, `clap`).
- [research/RESEARCH_REFERENCES.md](file:///data/rspace/codespace/projects/capeit/docs/research/RESEARCH_REFERENCES.md) — Primary kernel documentation, vendor APIs, and upstream repositories.
