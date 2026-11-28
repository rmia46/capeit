# Research Report: Existing Linux Hardware Management Ecosystem

> **Author:** Agent E (Ecosystem Analyst)  
> **Target:** CapeIt 1.0 Architecture Team  

---

## 1. Comparative Analysis Matrix

| Project | Language / Stack | Architecture | IPC Mechanism | Scope | Strengths | Weaknesses |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **LACT** | Rust (Daemon + GTK GUI + CLI) | Daemon / Client | UDS (`/run/lactd.sock`) + JSON-RPC | AMD GPUs exclusively | Minimal footprint (<15 MB daemon); dynamic capability discovery; safe Polkit auth | Limited exclusively to AMD GPUs; no CPU or laptop thermal controls |
| **CoolerControl** | Rust (Daemon) + Vue/Tauri (GUI) | Daemon / Webview | HTTP REST Server (`127.0.0.1:11987`) | Fans, AIO liquid coolers, hwmon | Sophisticated fan curve math (hysteresis, multi-sensor inputs) | Open local HTTP port creates attack surface; webview GUI consumes memory |
| **TUXEDO Control Center (TCC)** | Node.js (Daemon) + Electron (GUI) + C++ | Daemon / Client | Local socket + D-Bus | Full laptop scope (CPU, GPU, fans, battery) | Comprehensive laptop tuning; battery charge thresholds; profile switching | Severe memory bloat (>300 MB); continuous V8 overhead; coupled to out-of-tree DKMS drivers |
| **TuxClocker** | C++ / Qt5 | Monolithic GUI + D-Bus | D-Bus helper | Desktop GPUs (NVIDIA/AMD) | Clean multi-vendor GPU overclocking | Dependent on X11 `XNVCtrl`; broken on modern Wayland sessions |
| **auto-cpufreq** | Python | Monolithic Daemon | Internal state | CPU governor & EPP switching | Automated AC $\leftrightarrow$ Battery switching based on load heuristics | Continuous Python polling wakeups block CPU deep C-states; no GPU/battery features |
| **TLP** | Shell / Perl | Event-driven scripts | File triggers | Battery, PCIe ASPM, CPU scaling | Extremely low resource footprint; reliable udev power switching | No live telemetry; no GUI; manual text configuration; no discrete GPU control |
| **power-profiles-daemon (ppd)** | C | Daemon (systemd) | D-Bus (`net.hadess.PowerProfiles`) | ACPI `platform_profile` | Official GNOME/KDE upstream standard; OEM calibrated | Coarse 3-mode presets; zero fine-grained clock, power, or GPU control |
| **NBFC-Linux** | C | Daemon + CLI | UDS | Laptop fan control via EC registers | Overcomes missing hwmon drivers on unsupported laptops | High risk of kernel ACPI lockups; blocked by Secure Boot |

---

## 2. Resolving the Three-Way Conflict (TLP vs ppd vs auto-cpufreq)

When two or more of these utilities run simultaneously, they execute continuous writes to the exact same kernel sysfs nodes (`scaling_governor`, `energy_performance_preference`, and `platform_profile`). This causes write thrashing, elevated CPU power draw, and erratic throttling.

### CapeIt 1.0 Strategy:
1. **Diagnostic Conflict Auditor (`capeit doctor`):** Queries systemd over D-Bus to detect if `tlp.service`, `auto-cpufreq.service`, or `power-profiles-daemon.service` are active.
2. **Coexistence Modes:**
   - **Standalone Mode (Default):** CapeIt takes complete ownership of CPU, GPU, platform thermals, and battery thresholds. Prompts user to mask competing services.
   - **Hybrid Mode:** CapeIt synchronizes with `power-profiles-daemon` over D-Bus (`net.hadess.PowerProfiles`), keeping the desktop battery slider aligned while managing GPU clock locks and RAPL TDP limits independently.

---

## 3. CapeIt 1.0 Competitive Differentiation

1. **Unified Laptop Scope:** Coordinates CPU package power (RAPL), GPU clock locking (NVML), platform thermal curves, and battery conservation in a single synchronized feedback loop.
2. **Pure Native Rust (Zero Bloat):** Root daemon `capeitd` (~10 MB RSS), native Slint GUI `capeit-gui` (~15 MB, zero webviews), and dedicated CLI `capeit`.
3. **Native Kernel Sysfs & FFI:** No subprocess shelling to `cpupower`, `nvidia-smi`, or `intel-undervolt`.
4. **Zero Fake Controls:** Strict dynamic discovery renders only verified operational controls.
5. **Event-Driven Automation:** Real-time Netlink uevent listener executes instantaneous AC $\leftrightarrow$ Battery transitions without periodic polling overhead.
