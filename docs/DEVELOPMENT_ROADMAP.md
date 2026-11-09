# CapeIt 1.0 — Phased Development Roadmap

> **Target Version:** 1.0.0  
> **Status:** Approved Implementation Roadmap  
> **Author:** CapeIt Architecture Team  

---

## 1. Roadmap Overview & Phasing Strategy

The development of CapeIt 1.0 is organized into **six sequential, dependency-aware phases**.
Each phase delivers an independently testable vertical milestone. Future coding agents must execute tasks in strict dependency order.

```mermaid
flowchart TD
    P1["Phase 1: Workspace Restructuring & Proto Contract"] --> P2["Phase 2: Secure Daemon Foundation & IPC Server"]
    P2 --> P3["Phase 3: Native Hardware Providers (capeit-hw)"]
    P3 --> P4["Phase 4: Profile Engine, Safety Gates & Automation"]
    P4 --> P5["Phase 5: Unified CLI (capeit) & Conflict Doctor"]
    P5 --> P6["Phase 6: Slint GUI Integration, Packaging & 1.0 Release"]
```

---

## 2. Phase Breakdown & Deliverables

### Phase 1: Workspace Restructuring & Proto Contract
- **Objective:** Establish the virtual Cargo workspace, domain models, wire framing codec, and test scaffolding.
- **Scope:**
  - Create `crates/` directory layout: `capeit-core`, `capeit-hw`, `capeit-proto`, `capeitd`, `capeit-cli`, `capeit-gui`.
  - Implement `capeit-core`: Provider traits (`CpuProvider`, `GpuProvider`, `ThermalProvider`, `BatteryProvider`), capability reflection enums, safety validators (`SafeCpuClock`, `SafeWatts`), and profile schemas.
  - Implement `capeit-proto`: Length-delimited framing codec (`LengthDelimitedCodec`), client `Command` enums, daemon `DaemonMessage` enums, and `TelemetrySnapshot`.
  - Implement unit test suite for codec roundtrips and safety clamping.
- **Prerequisites:** None.
- **Acceptance Criteria:**
  - `cargo check --workspace` and `cargo test --workspace` pass cleanly.
  - Zero compiler warnings.
  - 100% test coverage on wire framing and boundary validation.

---

### Phase 2: Secure Daemon Foundation & IPC Server
- **Objective:** Build the secure background daemon architecture with `SO_PEERCRED` validation, streaming pub-sub, and systemd integration.
- **Scope:**
  - Implement `capeitd` Unix Domain Socket server at `/run/capeit/capeit.sock` (permissions `0660`, owner `root:capeit`).
  - Implement kernel peer credential extraction (`SO_PEERCRED`) on incoming connections.
  - Implement Tokio broadcast channel for streaming telemetry to subscribed clients.
  - Implement systemd service definition (`systemd/capeitd.service`), `sysusers.d`, and Polkit policy definition.
  - Build ephemeral socket integration test harness.
- **Prerequisites:** Phase 1.
- **Acceptance Criteria:**
  - Daemon successfully starts, binds `/run/capeit/capeit.sock`, and rejects unprivileged callers outside the `capeit` group.
  - Multi-client subscription test confirms concurrent streaming without socket drops.

---

### Phase 3: Native Hardware Providers (`capeit-hw`)
- **Objective:** Implement in-kernel drivers for CPU, GPU, thermals, and battery without external process dependencies.
- **Scope:**
  - `LinuxCpuProvider`: Direct sysfs cpufreq scaling, EPP hint setter, Turbo toggling, dual-RAPL powercap (MSR + MMIO) enforcement, live package power metering via `energy_uj`, and Intel Hybrid E-core hotplugging.
  - `NvidiaGpuProvider`: PCI `runtime_status` pre-flight check (RTD3 non-waking sleep state machine), dynamic `libnvidia-ml.so` FFI via `nvml-wrapper`, locked clock control (`nvmlDeviceSetGpuLockedClocks`), and TGP power capping.
  - `AmdGpuProvider` & `IntelGpuProvider`: DRM sysfs and hwmon controls.
  - `LinuxThermalProvider`: ACPI `platform_profile` discovery and actuation, `POLLPRI` hotkey file polling, and hwmon fan speed tachometer reading.
  - `LinuxBatteryProvider`: Dynamic Mains AC detection, battery telemetry and health calculation, `charge_control_end_threshold` support, and Netlink `kobject_uevent` listener.
- **Prerequisites:** Phase 2.
- **Acceptance Criteria:**
  - Tested on the reference laptop (**Acer Predator Helios Neo 16 / 14500HX / RTX 4050 Mobile**):
    - CPU frequency scales cleanly via sysfs.
    - PL1/PL2 power envelopes update in `powercap`.
    - Sleeping NVIDIA GPU remains in D3cold during telemetry polling.
    - ACPI platform profile switches smoothly across all 5 OEM modes.
    - Fans report RPM from `hwmon4`.

---

### Phase 4: Profile Engine, Safety Gates & Automation
- **Objective:** Build the transactional profile executor, persistent TOML storage, and automated power state switcher.
- **Scope:**
  - Implement `ProfileExecutor` in `capeitd` with atomic rollback stack: if an actuation fails, previous hardware parameters are restored.
  - Implement persistent profile store in `/etc/capeit/profiles.toml` using atomic tempfile renaming.
  - Wire the Netlink uevent listener to trigger automatic profile switching on AC $\leftrightarrow$ Battery transitions.
  - Enforce boot profile automatically upon daemon startup.
- **Prerequisites:** Phase 3.
- **Acceptance Criteria:**
  - Unplugging AC cord triggers automatic transition to battery profile within 100ms.
  - Simulated GPU failure during profile application restores CPU frequencies and power limits without crash.

---

### Phase 5: Unified CLI (`capeit`) & Conflict Doctor
- **Objective:** Deliver the headless `clap`-based CLI utility, deprecating legacy `gmode`.
- **Scope:**
  - Build `capeit` binary implementing commands: `status`, `monitor`, `hardware`, `capabilities`, `profile`, `cpu`, `gpu`, `thermal`, `battery`, and `doctor`.
  - Implement `capeit doctor`: service conflict auditor inspecting running systemd services (`TLP`, `auto-cpufreq`, `power-profiles-daemon`).
  - Add `--json` flag to all diagnostic and status commands for scripting.
  - Deprecate and remove legacy `gmode` shell script.
- **Prerequisites:** Phase 4.
- **Acceptance Criteria:**
  - `capeit status` outputs clean, structured ANSI tables.
  - `capeit status --json` emits valid JSON.
  - `capeit doctor` successfully detects competing daemons.

---

### Phase 6: Slint GUI Integration, Packaging & 1.0 Release
- **Objective:** Connect the Slint desktop interface to the new proto crate, finalize packaging, and prepare release artifacts.
- **Scope:**
  - Update `capeit-gui` to communicate with `capeit-proto` over `/run/capeit/capeit.sock`.
  - Connect UI sliders and toggles to the validated IPC commands.
  - Render explicit `[SUSPENDED]` visual state when hybrid dGPU is asleep in D3cold.
  - Connect real-time streaming telemetry to Slint UI state properties.
  - Finalize Arch Linux (`PKGBUILD`), Fedora (`capeit.spec`), and Debian packaging assets.
  - Update root `README.md` and complete integration verification.
- **Prerequisites:** Phase 5.
- **Acceptance Criteria:**
  - Full end-to-end user workflow: Launching `capeit-gui`, adjusting sliders, switching profiles, unplugging charger, verifying zero UI freezes or memory leaks (<20 MB GUI RAM).
