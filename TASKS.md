# CapeIt 1.0 — Active Tasks & Milestone Tracker

| Phase / Issue | Task Description | Status | Assignee / Role | Target Deliverable |
| :--- | :--- | :--- | :--- | :--- |
| **[#1](https://github.com/rmia46/capeit/issues/1)** | **Phase 1: Workspace Restructuring & Proto Contract**<br>• Setup 6-crate virtual workspace<br>• Define provider traits in `capeit-core`<br>• Implement `CapeitCodec` (4-byte length-delimited framing) in `capeit-proto`<br>• Property-based tests for safety validators | `DONE` | Senior Developer / Rust Systems Architect | `crates/capeit-core`, `crates/capeit-proto` |
| **[#2](https://github.com/rmia46/capeit/issues/2)** | **Phase 2: Secure Daemon Foundation & Length-Delimited IPC Server**<br>• Relocate socket to `/run/capeit/capeit.sock` (mode `0660`, `root:capeit`)<br>• Implement `SO_PEERCRED` caller authentication<br>• Implement streaming Pub-Sub broadcast channel<br>• systemd service hardening and Polkit policy | `DONE` | Senior Developer / Security Engineer | `crates/capeitd`, `systemd/capeitd.service` |
| **[#3](https://github.com/rmia46/capeit/issues/3)** | **Phase 3: Native Hardware Providers (capeit-hw)**<br>• Linux CPU provider (sysfs cpufreq, EPP, dual RAPL, E-core hotplug)<br>• NVIDIA GPU provider (non-waking RTD3 check, `nvml-wrapper` FFI)<br>• AMD/Intel GPU providers<br>• Linux thermal provider (ACPI `platform_profile`, `POLLPRI` hotkey syncing)<br>• Linux battery provider (dynamic Mains AC, charge thresholds) | `DONE` | Senior Developer / Linux Hardware Specialist | `crates/capeit-hw` |
| **[#4](https://github.com/rmia46/capeit/issues/4)** | **Phase 4: Profile & Policy Engine, Safety Gates & Automated Switching**<br>• Transactional `ProfileExecutor` with automated rollback stack<br>• Persistent `/etc/capeit/profiles.toml` store with atomic file writes<br>• Netlink `kobject_uevent` AC/Battery automated switching<br>• Boot profile enforcement | `DONE` | Senior Developer | `crates/capeitd/src/engine` |
| **[#5](https://github.com/rmia46/capeit/issues/5)** | **Phase 5: Unified Headless CLI (capeit) & Conflict Doctor**<br>• Build `capeit` CLI with `clap`<br>• Commands: `status`, `monitor`, `hardware`, `profile`, `cpu`, `gpu`, `thermal`, `battery`<br>• Scriptable `--json` output<br>• Diagnostic conflict auditor (`capeit doctor`)<br>• Deprecate legacy `gmode` Bash script | `DONE` | Senior Developer / Tooling Specialist | `crates/capeit-cli` |
| **[#6](https://github.com/rmia46/capeit/issues/6)** | **Phase 6: Slint Desktop GUI Integration, Packaging & 1.0 Release**<br>• Connect Slint GUI to streaming proto client<br>• Implement explicit `[SUSPENDED]` visual state for sleeping hybrid dGPU<br>• Dynamic capability gating ("Zero Fake Controls")<br>• Arch (`PKGBUILD`), Fedora (`.spec`), and Debian packaging<br>• Full verification & 1.0 release | `DONE` | Senior Developer / QA Engineer | `crates/capeit-gui`, packaging scripts |
| **[#7](https://github.com/rmia46/capeit/issues/7)** | **Phase 7: Generalized Fan Curve & Speed Control Engine**<br>• `FanCurve`, `CurvePoint`, and `FanDevice` domain models in `capeit-core`<br>• Linear interpolation with safety clamp (0–100%) and hysteresis dampening<br>• Multi-driver fan backends (Desktop hwmon PWM + Laptop Acer WMI PredatorSense)<br>• Daemon closed-loop active curve temperature tracking and emergency fail-safe watchdog<br>• CLI controls (`capeit thermal fans`, `fan-set`, `fan-auto`)<br>• Slint GUI Manual Tune acoustics card with live tachometer and speed slider | `DONE` | Senior Developer / Hardware Architect | Workspace crates |

---

## Completed Planning Milestones
- [x] Comprehensive repository audit of CapeIt v0.2.8 ([Agent A Report](file:///data/rspace/codespace/projects/capeit/docs/research/EXISTING_PROJECTS.md))
- [x] Linux native CPU management research ([Agent B Report](file:///data/rspace/codespace/projects/capeit/docs/CPU_MANAGEMENT.md))
- [x] Linux GPU management and RTD3 battery research ([Agent C Report](file:///data/rspace/codespace/projects/capeit/docs/GPU_MANAGEMENT.md))
- [x] Laptop thermal subsystem, EC safety, and battery research ([Agent D Report](file:///data/rspace/codespace/projects/capeit/docs/THERMAL_AND_FAN_MANAGEMENT.md))
- [x] Ecosystem & competitor benchmark analysis ([Agent E Report](file:///data/rspace/codespace/projects/capeit/docs/research/EXISTING_PROJECTS.md))
- [x] Rust architecture, security model, and packaging specification ([Agent F Report](file:///data/rspace/codespace/projects/capeit/docs/ARCHITECTURE.md))
- [x] Physical validation on reference laptop (Acer Predator Helios Neo 16 / 14500HX / RTX 4050 / Linux 7.3)
- [x] Complete documentation suite authored in `docs/` (22 comprehensive files)
- [x] Implementation roadmap formalized in GitHub Issues (#1–#6)
