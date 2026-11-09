# Research Report: Rust Ecosystem Evaluation for CapeIt 1.0

> **Author:** Agent F (Rust Systems Architect)  
> **Target:** CapeIt 1.0 Architecture Team  

---

## 1. Evaluated Crates & Technical Assessment

| Crate | Version | Evaluation & Role in CapeIt 1.0 | Recommendation |
| :--- | :--- | :--- | :--- |
| **`tokio`** | `1.38+` | Core async runtime for daemon (`capeitd`). Handles IPC Unix listener, broadcast channel, and process signal handlers. | **ADOPT (Mandatory)** |
| **`tokio-util`** | `0.7+` | Provides `LengthDelimitedCodec` and framing traits. Eliminates raw buffer slicing and fragmentation issues. | **ADOPT (Mandatory)** |
| **`nvml-wrapper`** | `0.10+` | Rust dynamic wrapper around `libnvidia-ml.so`. Dynamically binds library via `libloading` at runtime. Safe, fast (15–50µs latency), zero compile-time proprietary dependencies. | **ADOPT (Mandatory)** |
| **`nix`** | `0.29+` | Safe Rust wrappers for Unix system calls. Used for `SO_PEERCRED` caller credential extraction and socket permissions. | **ADOPT (Mandatory)** |
| **`slint`** | `1.16+` | Native, lightweight GUI toolkit. Compiles directly to Rust code with near-zero overhead (~15 MB RSS). | **RETAIN (Mandatory)** |
| **`clap`** | `4.5+` | Derive-based CLI argument parser. Powers the unified `capeit` command hierarchy. | **ADOPT (Mandatory)** |
| **`thiserror`** | `1.0+` | Derives strongly typed, structured error enums across `capeit-core`, `capeit-hw`, and `capeit-proto`. | **ADOPT (Mandatory)** |
| **`tracing`** | `0.1+` | Structured logging and span instrumentation for daemon and CLI diagnostics. | **ADOPT (Mandatory)** |
| **`tokio-udev`** | `0.9+` | Asynchronous Netlink socket listener for `SUBSYSTEM=power_supply` uevents. | **ADOPT (Mandatory)** |
| **`comfy-table`** | `7.1+` | Formats clean, aligned ANSI tables for terminal CLI output. | **ADOPT (CLI)** |
| **`proptest`** | `1.4+` | Property-based testing for hardware safety clamping and codec parsing. | **ADOPT (Test Suite)** |

---

## 2. Crates Evaluated and Rejected

1. **`powercap` (crate):** Unmaintained, inflexible error handling. Direct standard library file reading on `/sys/class/powercap` is simpler, faster, and zero-dependency.
2. **`sysfs-class` / `hwmon` (crates):** Over-abstracted, abandoned, and lack support for modern ACPI `platform_profile` or battery charge thresholds.
3. **`actix-web` / `axum` (for local REST API):** Rejected. Exposing a local HTTP port creates an unnecessary security attack surface and memory bloat compared to a secure Unix Domain Socket with `SO_PEERCRED`.
