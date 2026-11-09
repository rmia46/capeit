# ADR 0001: Core Workspace & Multi-Crate Architecture

## Status
Accepted

## Context
CapeIt v0.2.8 was organized into three crates (`capeit-common`, `capeitd`, `capeit-gui`) with a standalone Bash script (`gmode`). `capeit-common` combined wire serialization, domain models, and UI data representations. Hardware access was tightly coupled to synchronous CLI subprocess calls (`cpupower`, `nvidia-smi`, `intel-undervolt`) inside the daemon's async loop.

## Decision
Refactor CapeIt 1.0 into a 6-crate virtual workspace:
1. `capeit-core`: Pure hardware abstraction traits, capability models, safety validators, and profile schemas. (Zero I/O or platform C dependencies).
2. `capeit-hw`: Platform-specific drivers (Linux sysfs, RAPL, NVML dynamic FFI, ACPI platform_profile, hwmon, Netlink uevent).
3. `capeit-proto`: Length-delimited wire codec (`LengthDelimitedCodec`), strongly typed RPC commands, daemon messages, and telemetry models.
4. `capeitd`: Privileged background daemon managing security, Unix domain sockets, and transactional profile execution.
5. `capeit-cli`: Fast, scriptable headless CLI built with `clap`.
6. `capeit-gui`: Desktop user interface built with `Slint`.

## Consequences
- **Positive:** Clear separation of concerns; mockable hardware drivers; CLI and GUI share identical core and proto layers; zero code duplication between CLI and GUI.
- **Negative:** Requires initial workspace restructuring and dependency configuration across the virtual workspace.
