# CapeIt 1.0 Fan Safety Model & Boundary Enforcement

## 1. Principles of Safe Cooling Control

Thermal management software holds direct authority over hardware cooling actuators. A software fault, runaway feedback loop, or corrupted curve could cause hardware thermal throttling, thermal shutdown, or permanent silicon degradation. CapeIt enforces a defense-in-depth safety architecture spanning IPC authorization, data model constraints, and hardware fail-safes.

## 2. Invariant Safety Constraints

Every fan curve accepted by CapeIt must strictly satisfy the following structural and numerical invariants:

```
+-------------------------------------------------------------------------------+
|                        Fan Curve Invariant Validation Matrix                  |
+-------------------+--------------------+--------------------------------------+
| Constraint        | Boundary Limits    | Failure Behavior                     |
+-------------------+--------------------+--------------------------------------+
| Control Points    | 2 <= N <= 10       | Rejection with descriptive Err       |
| Temperature Range | 30.0°C to 100.0°C  | Rejection with out-of-bounds Err     |
| Speed Duty Cycle  | 0% to 100%         | Clamped or rejected if >100%         |
| Monotonicity      | T_{i+1} > T_i      | Rejection of non-increasing points   |
| Duplicate Temps   | |T_a - T_b| >= 1°C | Rejection of collision points        |
+-------------------+--------------------+--------------------------------------+
```

### 2.1 Point Cardinality (Min 2, Max 10)
- **Minimum 2 Points**: Prevents undefined or degenerate interpolation lines. A curve must define at least a baseline operating point and an elevated thermal ceiling.
- **Maximum 10 Points**: Prevents excessive piecewise evaluation latency, over-fitting, and chaotic oscillating step functions.

### 2.2 Temperature Monotonicity
Temperatures must be strictly ascending ($T_0 < T_1 < \dots < T_{n-1}$).
- Non-monotonic curves produce mathematical ambiguities (multivalued mappings for a single input temperature).
- Duplicate temperature control points are strictly rejected with an explicit error message.

### 2.3 Operating Temperature Bounds (30°C - 100°C)
- Temperatures below 30°C are rejected as anomalous or sub-ambient for air-cooled silicon.
- Temperatures above 100°C exceed Intel/AMD/NVIDIA TjMax specifications, at which hardware internal thermal trip mechanisms take precedence.

## 3. Two-Tier IPC Security & Authorization

Hardware fan mutations are protected by CapeIt's two-tier authorization model:

- **Tier 1 (Read Only)**: Unprivileged user sessions can invoke `Command::GetFans` to query RPM speeds and active curves.
- **Tier 2 (Hardware Mutation)**: Commands modifying fan states (`SetFanSpeed`, `SetFanAuto`, `SetFanCurve`) require authenticated peer credentials matching `root` (UID 0) or membership in the designated administrative group (`wheel` or `sudo`).
- Credentials are cryptographically and kernel-verified at socket handshake using `SO_PEERCRED`.

## 4. Fail-Safe & Auto Restoration Architecture

To guarantee system survivability during abnormal terminations:

1. **Clean Daemon Shutdown**: The daemon catches `SIGINT`, `SIGTERM`, and `cancellation_token` triggers, executing auto restoration across all discovered controllable fans.
2. **Auto Reset on Clear**: Dispatching `Command::SetFanAuto` explicitly purges registered custom curves from daemon state and writes kernel auto-enable flags (`pwmX_enable=2`, Acer WMI `0`).
3. **Hardware Watchdog Compatibility**: If the daemon terminates abruptly without executing cleanup, modern laptop ECs automatically revert to firmware fan curves once host PWM heartbeat updates lapse.
