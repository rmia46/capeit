# CapeIt — Agent Guidelines & Repository Overview

## 1. Project Overview
**CapeIt** (v0.2.8) is a Linux hardware and thermal management suite written in Rust using Slint GUI. It provides a root-level daemon (`capeitd`) communicating over Unix Domain Sockets with a client GUI (`capeit-gui`) to monitor hardware sensors and enforce CPU/GPU/thermal operating profiles.

## 2. Workspace Structure
- **[`capeit-common`](file:///data/rspace/codespace/projects/capeit/capeit-common)**: Shared IPC message protocol (`Action`, `DaemonResponse`) and domain data types (`Telemetry`, `PowerProfile`, `ThermalProfile`, `Config`).
- **[`capeitd`](file:///data/rspace/codespace/projects/capeit/capeitd)**: Systemd root daemon that reads telemetry (`/proc`, `sysfs`, `nvidia-smi`) and executes power/thermal limits (`cpupower`, `nvidia-smi`, `intel-undervolt`).
- **[`capeit-gui`](file:///data/rspace/codespace/projects/capeit/capeit-gui)**: Slint-based user interface displaying telemetry bars, profile selectors, system specs (`inxi`), and manual controls.
- **`gmode`**: Standalone bash utility script for CLI profile/clock adjustments.
- **`install.sh`**: System-level installation script configuring binaries, systemd service, desktop entry, and icons.

## 3. Build & Test Commands
- **Check entire workspace**: `cargo check --workspace`
- **Build debug**: `cargo build --workspace`
- **Build release**: `cargo build --release`
- **Run test suite**: `cargo test --workspace`
- **Run daemon (requires root or socket write access)**: `cargo run -p capeitd`
- **Run GUI**: `cargo run -p capeit-gui`

## 4. Key Conventions & Safety Rules
- **Branching**: All work must occur on dedicated branches (`feature/...`, `fix/...`, `refactor/...`). Never commit directly to `main`.
- **IPC Stability**: `Telemetry` and IPC structures use `#[serde(default)]` to preserve backward compatibility across GUI/daemon versions.
- **Hardware Safety Limits**: Any hardware modifications in `capeitd` must respect safety boundaries (CPU clock 800–5000 MHz, GPU 200–3500 MHz, power 10–150 W, thermal offset max 20°C).
- **Socket Permissions**: `/tmp/capeit.sock` is initialized with mode `0o666` so unprivileged GUI clients can communicate with the root daemon.
- **Telemetry UI**: Slint UI avoids CPU-heavy continuous canvas/vector drawing in favor of lightweight `MiniStat` progress bars and periodic 1s polling.
