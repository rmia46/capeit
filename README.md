# CapeIt 1.0

> **Modern, laptop-first Linux hardware, power, and thermal management suite.**  
> Native kernel CPU, GPU, fan curve, ACPI platform profile, and battery health controls powered by a secure Rust daemon (`capeitd`), a unified CLI (`capeit`), and a lightweight native Slint desktop GUI (`capeit-gui`).

---

## 1. Overview

**CapeIt 1.0** is built in Rust from the ground up to replace fragmented shell scripts and heavy Electron wrappers. It communicates directly with Linux kernel interfaces (`sysfs`, RAPL, `hwmon` PWM, Acer WMI PredatorSense, ACPI `platform_profile`, power supply sysfs) and NVIDIA NVML while guaranteeing **zero unwanted dGPU wakeups** on hybrid-graphics laptops.

### Key Highlights
- **Interactive Fan Curve Editor:** Real-time vector line graph (`30°C–100°C` vs `0%–100%`) with draggable control points, numerical fine-tuning, per-fan sensor source selection (`CPU Package`, `GPU Core`, `Maximum`), presets, custom saved curves, and safe firmware `Auto` restoration.
- **OEM & Custom Profiles:** Switch between firmware ACPI platform modes (`low-power`, `quiet`, `balanced`, `balanced-performance`, `performance`) or create custom multi-subsystem profiles with transactional rollback and confirmation dialogs.
- **Native Direct Kernel Controls:** CPU frequency ceilings (`cpufreq`), Intel/AMD energy-performance preference (`EPP`), dual RAPL `PL1`/`PL2` power limits, and Intel hybrid E-core hotplugging.
- **Hybrid GPU RTD3 Awareness:** Checks PCI runtime PM state before querying NVML so sleeping discrete GPUs resting in `D3cold` stay asleep (`[SUSPENDED]`).
- **Battery Conservation & AC/Battery Automation:** Hardware `charge_control_end_threshold` limits and automatic udev power-source profile switching.
- **On-Demand Diagnostics:** Service Conflict Doctor (`tlp`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`) and on-demand `inxi` hardware report with one-click clipboard copy.
- **Secure IPC Architecture:** Root daemon (`capeitd`) listening on `/run/capeit/capeit.sock` (`0660`, `root:capeit`) with `SO_PEERCRED` verification and Polkit policy.

---

## 2. Workspace Architecture

```text
capeit/
├── .github/workflows/   # CI checks & automated prebuilt GitHub Release workflow
├── crates/
│   ├── capeit-core      # Domain models, safety validators, fan curve math & profile store
│   ├── capeit-proto     # 4-byte length-delimited framing, IPC commands & Pub-Sub protocol
│   ├── capeit-hw        # Direct Linux providers (sysfs, RAPL, NVML, hwmon, Acer WMI, ACPI)
│   ├── capeitd          # Root systemd daemon with transactional executor & fan watchdog
│   ├── capeit-cli       # Unified headless CLI (`capeit`) with scriptable `--json` output
│   └── capeit-gui       # Lightweight native desktop GUI client built with Slint
├── packaging/           # Distro packaging manifests (Arch PKGBUILD, Fedora .spec, Debian)
├── systemd/             # Systemd service unit, sysusers.conf, and Polkit action policy
├── config/              # Default baseline configuration (`profiles.toml`)
└── assets/              # Scalable SVG logo and XDG desktop launcher
```

---

## 3. Installation

### Option A: Quick Install (Prebuilt Binaries — Recommended)
`install.sh` downloads the latest prebuilt `x86_64` release archive from GitHub Releases, verifies its SHA-256 checksum, installs `capeitd`, `capeit`, and `capeit-gui`, configures the `capeit` group, and enables `capeitd.service`:

```bash
curl -fsSL https://raw.githubusercontent.com/rmia46/capeit/main/install.sh | bash
```

To install a specific release tag:

```bash
curl -fsSL https://raw.githubusercontent.com/rmia46/capeit/main/install.sh | bash -s -- --version v1.0.0
```

### Option B: Compile & Install from Source
If you prefer to build locally or are on a non-`x86_64` architecture:

1. **Install build dependencies:**
   - **Debian / Ubuntu:**
     ```bash
     sudo apt-get update && sudo apt-get install -y \
       clang lld pkg-config libfontconfig1-dev libxkbcommon-dev \
       libwayland-dev libxcb-shape0-dev libxcb-xfixes0-dev \
       libdbus-1-dev libssl-dev libx11-dev libgl1-mesa-dev
     ```
   - **Arch Linux / CachyOS / Manjaro:**
     ```bash
     sudo pacman -S --needed rust clang lld pkgconf fontconfig libxkbcommon wayland libxcb dbus openssl
     ```
   - **Fedora:**
     ```bash
     sudo dnf install -y rust cargo clang lld pkgconf-pkg-config \
       fontconfig-devel libxkbcommon-devel wayland-devel libxcb-devel dbus-devel openssl-devel
     ```
2. **Clone and build with `install.sh --from-source`:**
   ```bash
   git clone https://github.com/rmia46/capeit.git
   cd capeit
   chmod +x install.sh
   ./install.sh --from-source
   ```
   *(Or build manually without installing system-wide: `cargo build --release --workspace`.)*

### Option C: Linux Distribution Packaging
- **Arch Linux (`PKGBUILD`):** `cd packaging/arch && makepkg -si`
- **Fedora (`RPM`):** `rpmbuild -ba packaging/fedora/capeit.spec`
- **Debian / Ubuntu (`DEB`):** `dpkg-buildpackage -us -uc`

### Post-Installation
Log out and back in once after installation so your `capeit` group membership takes effect:

```bash
groups | grep capeit
systemctl status capeitd.service
```

---

## 4. Headless CLI (`capeit`)

All CLI commands support `--json` for scripting:

```bash
# System overview & live telemetry monitor
capeit status
capeit monitor

# Capability & hardware discovery
capeit capabilities
capeit hardware

# Profile management
capeit profile list
capeit profile apply gaming
capeit profile show balanced

# CPU, GPU, thermal & fan controls
capeit cpu set-max 3200
capeit cpu set-epp balance_performance
capeit cpu toggle-ecores --disable

capeit gpu lock-clock --min 1200 --max 1905
capeit gpu reset-clock

capeit thermal set-platform performance
capeit thermal fans
capeit thermal fan-set 1 60
capeit thermal fan-auto 1

# Battery conservation & conflict diagnostics
capeit battery set-threshold 80
capeit doctor
```

---

## 5. Desktop GUI (`capeit-gui`)

Launch from your application menu or run `capeit-gui`:

- **Dashboard:** Live CPU/GPU/RAM vitals, hybrid dGPU `[SUSPENDED]` state detection, and quick OEM platform mode switching.
- **Profiles:** Stock OEM firmware modes + custom multi-subsystem profiles with confirmation prompts on deletion.
- **Fan Control:** Live tachometers, interactive vector line-graph curve editor, fine-tune sliders, sensor source assignment, presets, and firmware auto restore.
- **Manual Tune:** Capability-gated controls for CPU clock ceiling, EPP, RAPL `PL1`/`PL2`, E-cores, and GPU clock/power limits.
- **Battery & Power:** Live charge/discharge telemetry and conservation threshold control.
- **Diagnostics & About:** On-demand Service Conflict Doctor + `inxi` hardware report with clipboard copy.

---

## 6. Safety Boundaries

| Parameter | Allowed Range | Default Fallback |
| :--- | :--- | :--- |
| **CPU Clock** | 800 MHz – 5000 MHz | Hardware maximum |
| **GPU Clock** | 200 MHz – 3500 MHz | Dynamic driver boost |
| **RAPL Power** | 10 W – 150 W | Manufacturer PL1/PL2 |
| **Charge Threshold** | 50% – 100% | 100% (Full charge) |
| **Fan Speed** | 0% – 100% | Firmware Auto |

All profile transitions execute transactionally with automatic rollback on failure, and `capeitd` restores firmware automatic fan control on exit or sensor failure.

---

## 7. License

Dual-licensed under **MIT** or **Apache-2.0**.
