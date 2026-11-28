# CapeIt 1.0 Fan Control Test Verification & Quality Assurance Suite

## 1. Test Strategy Overview

The CapeIt fan control validation suite follows a multi-layer verification pyramid ensuring zero regressions, complete boundary validation, and robust fault handling across unit, component, IPC, and mock-hardware layers.

```
                  +-----------------------------------+
                  |      Full Workspace Testing       |
                  |  `cargo test --workspace`         |
                  +-----------------------------------+
                                    |
          +-------------------------+-------------------------+
          |                         |                         |
          v                         v                         v
+-------------------+     +-------------------+     +-------------------+
|  capeit-core Unit |     |  capeit-hw Sysfs  |     |  capeit-gui Tests |
|  - Invariants     |     |  - hwmon PWM Mock |     |  - Preset loading |
|  - Interpolation  |     |  - Acer WMI Mock  |     |  - Drag bounds    |
|  - Serde roundtrip|     |  - Auto reset     |     |  - Column heights |
+-------------------+     +-------------------+     +-------------------+
                                    |
                                    v
                          +-------------------+
                          |  capeitd IPC Mock |
                          |  - Tier 2 auth    |
                          |  - Reject invalid |
                          |  - Auto clearance |
                          +-------------------+
```

## 2. Test Suites & Coverage Matrix

### 2.1 `capeit-core` Validation Tests ([`telemetry_tests.rs`](file:///data/rspace/codespace/projects/capeit/crates/capeit-core/tests/telemetry_tests.rs))

| Test Case | Scenario / Invariant Verified | Result |
| :--- | :--- | :--- |
| `test_fan_curve_interpolation_and_serde` | Piecewise linear math at boundaries, midpoints, and serialization | Pass |
| `test_fan_curve_validation` (Valid curve) | Standard 3-point valid curve (35°C to 85°C) | Pass |
| `test_fan_curve_validation` (Min points) | Rejection of curves with $<2$ points | Pass |
| `test_fan_curve_validation` (Max points) | Rejection of curves with $>10$ points (tested 11 points) | Pass |
| `test_fan_curve_validation` (Temp low) | Rejection of points below 30.0°C | Pass |
| `test_fan_curve_validation` (Temp high) | Rejection of points above 100.0°C | Pass |
| `test_fan_curve_validation` (Speed high) | Rejection of speed duty cycles $>100\%$ | Pass |
| `test_fan_curve_validation` (Non-monotonic) | Rejection of descending temperature sequences | Pass |
| `test_fan_curve_validation` (Duplicate temp) | Rejection of equal temperatures ($T_a = T_b$) | Pass |

### 2.2 `capeit-gui` Component Tests ([`fan_curve.rs`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/src/fan_curve.rs) & [`gui_tests.rs`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/tests/gui_tests.rs))

| Test Case | Scenario / Invariant Verified | Result |
| :--- | :--- | :--- |
| `test_manager_presets_and_interpolation` | Preset switching (Quiet, Balanced, Aggressive, Max) and clamping | Pass |
| `test_add_and_delete_points` | Dynamic point addition, point sorting, and deletion floor ($\ge 2$) | Pass |
| `test_drag_point_order_preservation` | Dragging clamped against neighboring nodes ($T_{i-1}+1$ to $T_{i+1}-1$) | Pass |
| `test_save_and_load_named_curves` | Persistence and retrieval of named custom user curves | Pass |
| `test_column_heights_calculation` | 36 normalized telemetry bars bounded strictly in $[0.0, 1.0]$ | Pass |
| `test_point_limits_and_numerical_updates` | Enforcing max 10 points on GUI manager and numerical updates | Pass |
| `test_advanced_fan_curve_editor_features` | Comprehensive integration covering all GUI manager features | Pass |

### 2.3 `capeit-hw` Hardware Backend Tests ([`thermal_tests.rs`](file:///data/rspace/codespace/projects/capeit/crates/capeit-hw/tests/thermal_tests.rs))

| Test Case | Scenario / Invariant Verified | Result |
| :--- | :--- | :--- |
| `test_thermal_provider_controllable_hwmon_pwm` | PWM scaling ($0\dots 255$), mode switching (`pwm1_enable=1`), curve registration, and auto clearance (`pwm1_enable=2`, curves count = 0) | Pass |
| `test_thermal_provider_acer_predator_sense` | Acer WMI multi-index comma format (`80,60`), individual auto restore (`0,60`), and interpolation | Pass |

### 2.4 `capeitd` IPC Daemon Tests ([`ipc_tests.rs`](file:///data/rspace/codespace/projects/capeit/crates/capeitd/tests/ipc_tests.rs))

| Test Case | Scenario / Invariant Verified | Result |
| :--- | :--- | :--- |
| `test_fan_commands_over_ipc` | Valid `SetFanCurve` execution | Pass |
| `test_fan_commands_over_ipc` (Speed $>100\%$) | Rejection of manual speeds exceeding $100\%$ | Pass |
| `test_fan_commands_over_ipc` ($<2$ points) | Daemon validation error propagation | Pass |
| `test_fan_commands_over_ipc` ($>10$ points) | Daemon validation error propagation | Pass |
| `test_fan_commands_over_ipc` (Temp $<30^\circ\text{C}$) | Daemon validation error propagation | Pass |
| `test_fan_commands_over_ipc` (Non-monotonic) | Daemon validation error propagation | Pass |
| `test_fan_commands_over_ipc` (Duplicate temps) | Daemon validation error propagation | Pass |
| `test_fan_commands_over_ipc` (`SetFanAuto`) | Restores firmware control and clears active curve | Pass |

## 3. Slider Touch Interaction Verification

The slider runaway defect was verified fixed in [`CyberSlider`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/src/widgets.slint#L238):
- **Mechanism**: The TouchArea spans the full static root dimension ($100\% \times 100\%$) rather than being tethered to the moving thumb handle.
- **Verification**: `self.mouse-x / root.width` produces a strictly bounded $[0.0, 1.0]$ ratio completely decoupled from slider thumb position mutations, eliminating feedback loop runaway.

## 4. Local Execution Commands

To execute all automated verification checks:

```bash
# Run complete test suite across all workspace crates
cargo test --workspace

# Run strict linter checks with zero warnings tolerance
cargo clippy --workspace --all-targets -- -D warnings
```
