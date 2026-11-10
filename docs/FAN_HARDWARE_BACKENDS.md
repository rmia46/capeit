# CapeIt 1.0 Fan Hardware Backends & Driver Integration

## 1. Hardware Abstraction Layer

The cooling backend in CapeIt is encapsulated by [`LinuxThermalProvider`](file:///data/rspace/codespace/projects/capeit/crates/capeit-hw/src/thermal.rs), implementing the [`ThermalProvider`](file:///data/rspace/codespace/projects/capeit/crates/capeit-core/src/provider.rs) trait. The provider auto-detects and binds to available kernel fan control interfaces.

```
                      +-----------------------------+
                      |     LinuxThermalProvider    |
                      +-----------------------------+
                                     |
               +---------------------+---------------------+
               |                                           |
               v                                           v
+-------------------------------+           +-------------------------------+
|     Standard Linux hwmon      |           |    Vendor Platform WMI        |
|  - `/sys/class/hwmon/hwmon*`  |           |  - Acer PredatorSense WMI     |
|  - `fanX_input` (RPM)         |           |  - Acer NitroSense WMI        |
|  - `pwmX` (0..255)            |           |  - `linuwu_sense` Driver      |
|  - `pwmX_enable` (1=man, 2=au)|           |  - `fan_speed` multi-index node|
+-------------------------------+           +-------------------------------+
```

## 2. Standard Linux hwmon Interface

Standard desktop motherboards and server platforms expose fan controls via `sysfs` hwmon:

### 2.1 Sensor Discovery
- RPM readouts are read from `/sys/class/hwmon/hwmon*/fan{i}_input`.
- Fan labels are resolved from `/sys/class/hwmon/hwmon*/fan{i}_label` or derived from device driver name.

### 2.2 PWM Actuation
- **Control Node**: `/sys/class/hwmon/hwmon*/pwm{i}`.
- **Value Scale**: Integer values between $0$ and $255$.
  - Translation: $\text{PWM} = \left\lfloor \frac{\text{speed\_pct} \times 255}{100} \right\rfloor$.
- **Mode Toggle Node**: `/sys/class/hwmon/hwmon*/pwm{i}_enable`.
  - `1`: Manual control (required before writing target `pwm{i}`).
  - `2`: Automatic firmware thermal control.

## 3. Vendor WMI Platforms (Acer PredatorSense / NitroSense)

Many modern gaming laptops do not expose standard `hwmon` PWM controls, instead utilizing ACPI/WMI methods managed by platform drivers.

### 3.1 Supported Sysfs Nodes
CapeIt checks for vendor nodes in priority order:
1. `/sys/devices/platform/acer-wmi/predator_sense/fan_speed`
2. `/sys/devices/platform/acer-wmi/nitro_sense/fan_speed`
3. `/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/predator_sense/fan_speed`
4. `/sys/module/linuwu_sense/drivers/platform:acer-wmi/acer-wmi/nitro_sense/fan_speed`

### 3.2 Multi-Fan Protocol
Vendor `fan_speed` sysfs nodes communicate via comma-delimited percentage duty cycles:
- Format: `<cpu_speed_pct>,<gpu_speed_pct>` (e.g. `80,60`).
- Setting a slot to `0` restores automatic firmware management for that specific fan.
- Non-zero values ($1$ to $100$) engage direct hardware PWM override.

## 4. Error Handling & Fallback Behavior

1. **Permission Denied (`EACCES`)**: Occurs if `capeitd` runs without `CAP_SYS_ADMIN` or root privileges. Handled via standardized error propagation over IPC.
2. **Missing Enable Node**: When a fan has `pwmX` but no `pwmX_enable`, `set_fan_auto` returns `HardwareError::Unsupported` rather than failing silently.
3. **Emergency Auto Restoration**: On daemon shutdown or SIGINT/SIGTERM, `capeitd` automatically invokes `set_fan_auto` across all controllable devices to prevent thermal runaway.
