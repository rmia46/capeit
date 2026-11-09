# CapeIt 1.0

> **Modular, laptop-first Linux hardware and thermal management suite.**  
> Native in-kernel CPU, GPU, platform thermal profile, and battery health controls powered by a secure Rust daemon, a unified CLI, and a lightweight Slint desktop GUI.

---

## 1. Overview

**CapeIt 1.0** provides fine-grained, laptop-first hardware management on modern Linux distributions. Designed from the ground up to replace fragmented shell scripts and heavy Electron wrappers, CapeIt communicates natively with Linux kernel subsystems (`sysfs`, RAPL, ACPI `platform_profile`, power supply sysfs) and NVIDIA NVML while guaranteeing **zero unwanted dGPU wakeups** in hybrid graphics laptops.

### Key Highlights
- **Native Direct Kernel Controls:** CPU frequency scaling (`cpufreq`), Intel/AMD energy-performance preference (`EPP`), dual RAPL PL1/PL2 power limits, Intel hybrid E-core scaling, and dynamic ACPI platform profiles.
- **Hybrid GPU RTD3 Awareness:** Reads `/sys/bus/pci/devices/.../power/runtime_status` before querying NVML to prevent waking sleeping discrete GPUs resting in D3cold.
- **Battery Health Conservation:** Configures hardware-level charge termination thresholds (`charge_control_end_threshold`) to prolong battery lifespan.
- **Secure Architecture:** Privileged daemon (`capeitd`) communicating over length-delimited Unix Domain Sockets with Polkit group authorization (`capeit` group).
- **Zero Fake Controls:** GUI and CLI dynamically gate controls based on kernel/hardware capability discovery.
- **Conflict Doctor:** Automated auditor detecting conflicting background daemons (`TLP`, `power-profiles-daemon`, `auto-cpufreq`).

---

## 2. Workspace Architecture

CapeIt is organized into six synchronized, specialized Rust crates:

```
capeit/
├── crates/
│   ├── capeit-core      # Domain types, capability model, transactional engine & safety bounds
│   ├── capeit-proto     # 4-byte length-delimited framing, IPC contracts & Pub-Sub protocol
│   ├── capeit-hw        # Direct Linux hardware providers (sysfs, RAPL, NVML, ACPI, battery)
│   ├── capeitd          # Root systemd background daemon with Polkit peer authorization
│   ├── capeit-cli       # Unified headless CLI binary (`capeit`) with scriptable JSON output
│   └── capeit-gui       # Lightweight native desktop GUI client built with Slint
├── packaging/           # Distro packaging manifests (Arch PKGBUILD, Fedora .spec, Debian)
├── systemd/             # Systemd service unit, sysusers.conf, and Polkit action policy
├── config/              # Standard pre-calibrated baseline profiles (`profiles.toml`)
└── assets/              # Scalable SVG logo and XDG desktop launcher
```

---

## 3. Installation

### Quick Install (Automated Script)
The root `install.sh` script compiles release binaries, configures system permissions, and sets up systemd:

```bash
git clone https://github.com/rmia46/capeit.git
cd capeit
chmod +x install.sh
sudo ./install.sh
```

### Linux Distribution Packaging

#### Arch Linux / Manjaro / CachyOS (AUR)
```bash
cd packaging/arch
makepkg -si
```

#### Fedora / RHEL 9+ (RPM)
```bash
rpmbuild -ba packaging/fedora/capeit.spec
```

#### Debian / Ubuntu (DEB)
```bash
dpkg-buildpackage -us -uc
```

### Post-Installation Setup
Add your regular user to the `capeit` group to manage hardware without typing `sudo` passwords:

```bash
sudo usermod -aG capeit $USER
sudo systemctl enable --now capeitd.service
```

Log out and back in for the group membership to take effect.

---

## 4. Headless CLI Usage (`capeit`)

The `capeit` command provides complete hardware management with optional scriptable `--json` output.

```bash
# Display system overview and active telemetry
capeit status

# Real-time console telemetry monitor
capeit monitor

# Hardware capability discovery
capeit capabilities
capeit hardware

# Hardware Profile Management
capeit profile list
capeit profile apply gaming
capeit profile show balanced

# Fine-grained Hardware Controls
capeit cpu set-max 3200
capeit cpu set-epp performance
capeit cpu toggle-ecores --disable

capeit gpu lock-clock --min 1200 --max 1905
capeit gpu reset-clock

capeit thermal set-platform performance
capeit battery set-threshold 80

# Diagnostic Conflict Doctor
capeit doctor
```

---

## 5. Desktop GUI (`capeit-gui`)

The Slint-based GUI connects to `capeitd` via `/run/capeit/capeit.sock` with streaming 1s Pub-Sub telemetry broadcasts:

- **Dashboard:** Real-time gauges for CPU utilization, package temperature, package wattage, clock speeds, and RAM.
- **Sleeping dGPU State:** Explicit `[SUSPENDED (D3cold)]` card state with 0.0 W draw when the discrete GPU is powered down.
- **Acoustics & Fans:** Dual tachometer fan speed monitoring (CPU and GPU RPM).
- **Profiles View:** One-click switching between standard profiles (`powersave`, `balanced`, `silent`, `gaming`, `performance`) and custom profile creator.
- **Manual Tuning:** Dynamic capability-gated sliders for frequency ceilings, E-core hotplugging, and ACPI platform modes.
- **Battery & Power:** Live discharge rates, health %, and charge conservation threshold slider.
- **Diagnostics:** Full `inxi` hardware specification explorer and background conflict report.

Launch the GUI from your application launcher or terminal:
```bash
capeit-gui
```

---

## 6. Safety Boundaries

All hardware parameter adjustments are bounded by strict kernel-level and daemon-enforced safety validators:

| Parameter | Allowed Range | Default Fallback |
| :--- | :--- | :--- |
| **CPU Clock** | 800 MHz – 5000 MHz | Hardware maximum |
| **GPU Clock** | 200 MHz – 3500 MHz | Dynamic driver boost |
| **RAPL Power** | 10 W – 150 W | Manufacturer PL1/PL2 |
| **Charge Threshold** | 50% – 100% | 100% (Fully charged) |

All profile transitions are applied through a transactional executor with automatic rollback if any sub-operation fails.

---

## 7. License

Distributed under the **MIT License**. See `LICENSE` for details.
