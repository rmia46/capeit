# CapeIt 1.0 — Implementation Start Here

> **Audience:** Future Implementation Agents & Software Engineers  
> **Purpose:** Authoritative onboarding guide, architectural baseline, and initial milestone instructions.  

---

## 1. Agreed Architecture Summary

CapeIt 1.0 is a **modular, laptop-first Linux performance management suite** structured as a 6-crate Cargo virtual workspace:
- `crates/capeit-core`: Hardware provider traits, capability models, safety validators, profile schemas.
- `crates/capeit-hw`: Platform drivers (Linux sysfs, RAPL, NVML dynamic FFI, ACPI `platform_profile`, hwmon, Netlink uevent).
- `crates/capeit-proto`: Length-delimited wire framing codec (`tokio_util::codec::LengthDelimitedCodec`), strongly typed RPC commands, daemon messages, and telemetry models.
- `crates/capeitd`: Privileged background daemon managing security (`SO_PEERCRED`), Unix socket at `/run/capeit/capeit.sock` (mode `0660`), and transactional profile execution.
- `crates/capeit-cli`: Headless `clap`-based CLI utility.
- `crates/capeit-gui`: Slint-based GUI client.

---

## 2. Inviolable Architectural Decisions (Must Not Change Without a New ADR)

Future agents working on implementation **must strictly adhere** to these decisions:
1. **No External CLI Subprocess Execution for Core Controls:** Do not call `cpupower`, `nvidia-smi`, or `intel-undervolt` via `std::process::Command`. Core hardware operations must interact natively with `/sys` and `libnvidia-ml.so` via `nvml-wrapper` (see [ADR 0001](file:///data/rspace/codespace/projects/capeit/docs/ADR/0001-core-architecture.md)).
2. **Zero-Wakeup GPU Polling:** Never query discrete GPU drivers without first verifying `/sys/bus/pci/devices/<BUS>/power/runtime_status`. If `suspended`, return cached/idle stats (`[SUSPENDED]`, 0W, 0 MHz) to preserve battery life (see [ADR 0005](file:///data/rspace/codespace/projects/capeit/docs/ADR/0005-power-and-thermal-safety.md)).
3. **Socket Path and Security:** The daemon socket must reside in `/run/capeit/capeit.sock` with permissions `0660` owned by `root:capeit`. It must never be placed in `/tmp` or created with `0666` permissions. Every client must be authenticated using `SO_PEERCRED` (see [ADR 0004](file:///data/rspace/codespace/projects/capeit/docs/ADR/0004-privilege-model.md)).
4. **Length-Delimited IPC Framing:** All socket traffic must use 4-byte length-delimited framing with a 1 MB ceiling (see [ADR 0003](file:///data/rspace/codespace/projects/capeit/docs/ADR/0003-ipc-design.md)). Raw, un-delimited socket reading is prohibited.
5. **Zero Fake Controls:** Do not render placeholder sliders or controls for unsupported capabilities. If hardware discovery reports a feature as `Unsupported`, it must be omitted from the UI (see [ADR 0002](file:///data/rspace/codespace/projects/capeit/docs/ADR/0002-hardware-provider-model.md)).

---

## 3. Initial Repository Changes Required

Before beginning implementation tasks:
1. Create the `crates/` root directory.
2. Update the root `Cargo.toml` to declare the virtual workspace members:
   ```toml
   [workspace]
   members = [
       "crates/capeit-core",
       "crates/capeit-hw",
       "crates/capeit-proto",
       "crates/capeitd",
       "crates/capeit-cli",
       "crates/capeit-gui",
   ]
   resolver = "2"
   ```
3. Move existing reusable Slint files from `capeit-gui/src/*.slint` into `crates/capeit-gui/src/`.

---

## 4. First Implementation Milestone: Phase 1 (Core & Proto Foundation)

The first development milestone establishes the bedrock data contracts, boundary validators, and wire framing.

### Exact Tasks for the First Implementation Agent:
1. **Initialize `crates/capeit-core`**:
   - Define provider traits in `provider.rs` (`HardwareProvider`, `CpuProvider`, `GpuProvider`, `ThermalProvider`, `BatteryProvider`).
   - Define `Capability`, `CapabilityKind`, and `AccessMode`.
   - Implement `SafeCpuClock` (800–6200 MHz clamping) and `SafeWatts` (10–250W clamping) with unit tests.
   - Define `PowerProfile`, `ProfileSet`, and `TelemetrySnapshot`.
2. **Initialize `crates/capeit-proto`**:
   - Implement `CapeitCodec` using `tokio_util::codec::LengthDelimitedCodec` with 4-byte headers.
   - Define `ClientMessage`, `RequestEnvelope`, `Command`, `DaemonMessage`, and `CommandOutput`.
   - Author roundtrip unit tests in `crates/capeit-proto/tests/codec_tests.rs`.
3. **Verify Milestone:**
   - Execute `cargo test -p capeit-core -p capeit-proto`.
   - Ensure 0 warnings and 100% test pass rate.

---

## 5. Instructions for Future Implementation Agents

- Always work on dedicated feature branches (`feature/phase1-core-proto`, etc.). Never commit directly to `main`.
- Maintain documentation integrity and update `TASKS.md` atomically as milestones transition.
- Verify all code changes against real hardware or virtual sysfs mock harnesses.
- Check associated GitHub issues (e.g. `Fixes #1`) in your commit messages.
