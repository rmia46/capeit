# CapeIt

CapeIt is a Linux hardware and thermal control tool for laptops. It gives you a desktop GUI and a CLI to monitor temps, switch power profiles, tune CPU/GPU limits, and set custom fan curves without messing with sysfs paths or terminal scripts every time.

## Features
- View real-time CPU, GPU, RAM, fan RPM, and battery stats.
- Switch between stock OEM firmware profiles (`low-power`, `quiet`, `balanced`, `performance`) or create your own custom profiles.
- Edit fan curves with a line graph (drag points, pick a temperature sensor, save presets, or switch back to firmware Auto).
- Manually adjust CPU max clock, EPP, RAPL power limits (PL1/PL2), E-cores, GPU clocks/power, and battery charge thresholds.
- Run on-demand system diagnostics (`inxi` + service conflict check for `tlp`, `power-profiles-daemon`, `auto-cpufreq`, `tuned`) and copy the report.

## How it works
CapeIt has three main binaries:
1. **capeitd**: A background service (daemon) running as root. It talks directly to the kernel (`sysfs`, RAPL, `hwmon`, ACPI `platform_profile`, Acer WMI) and NVIDIA NVML over a Unix socket (`/run/capeit/capeit.sock`), without waking up a sleeping dGPU.
2. **capeit-gui**: The desktop window built with Slint. It connects to `capeitd` and lets you control everything visually.
3. **capeit**: A CLI tool if you prefer the terminal or want `--json` output for scripts.

## Installation

### Prebuilt binaries (recommended)
You don't need to compile anything locally. The install script downloads the latest prebuilt `x86_64` release from GitHub, sets up the `capeit` group, and enables the `capeitd` systemd service:

```bash
curl -fsSL https://raw.githubusercontent.com/rmia46/capeit/main/install.sh | bash
```

To install a specific release version:

```bash
curl -fsSL https://raw.githubusercontent.com/rmia46/capeit/main/install.sh | bash -s -- --version v1.0.0
```

Log out and back in once after installing so your `capeit` group membership takes effect.

### Building from source
If you want to compile it yourself (or you're not on `x86_64`), you'll need Rust (>= 1.75) and the Slint/Linux build libraries:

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

Then clone the repo and run the installer with `--from-source`:

```bash
git clone https://github.com/rmia46/capeit.git
cd capeit
chmod +x install.sh
./install.sh --from-source
```

If you just want to build without installing system-wide:

```bash
cargo build --release --workspace
```

### Distro packages
Manifests are also included under `packaging/`:
- **Arch:** `cd packaging/arch && makepkg -si`
- **Fedora:** `rpmbuild -ba packaging/fedora/capeit.spec`
- **Debian / Ubuntu:** `dpkg-buildpackage -us -uc`

## CLI usage
```bash
capeit status
capeit monitor
capeit profile list
capeit profile apply gaming
capeit cpu set-max 3200
capeit gpu lock-clock --min 1200 --max 1905
capeit thermal fans
capeit thermal fan-set 1 60
capeit thermal fan-auto 1
capeit battery set-threshold 80
capeit doctor
```

## Safety
`capeitd` enforces hardcoded limits so a bad slider value or script can't push things out of bounds:
- CPU Clock: 800 MHz to 5000 MHz
- GPU Clock: 200 MHz to 3500 MHz
- Power Limits: 10 W to 150 W
- Battery Charge Threshold: 50% to 100%
- Fan Speed: 0% to 100% (restores firmware Auto on exit or sensor failure)

## License
MIT / Apache-2.0
