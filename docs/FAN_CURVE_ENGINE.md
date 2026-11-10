# CapeIt 1.0 Fan Curve Engine Specification

## 1. Mathematical Formulation

The CapeIt fan curve engine computes target cooling fan duty cycles using piecewise linear interpolation across an ordered set of control points:

$$\mathcal{P} = \{ (T_0, S_0), (T_1, S_1), \dots, (T_{n-1}, S_{n-1}) \}$$

where $2 \le n \le 10$, $30^\circ\text{C} \le T_i \le 100^\circ\text{C}$, $0\% \le S_i \le 100\%$, and $T_i < T_{i+1}$.

### 1.1 Interpolation Function

For an evaluated sensor temperature $T$:

$$S(T) = \begin{cases} 
S_0 & \text{if } T \le T_0 \\
S_{n-1} & \text{if } T \ge T_{n-1} \\
\operatorname{round}\left(S_i + \frac{T - T_i}{T_{i+1} - T_i} \cdot (S_{i+1} - S_i)\right) & \text{if } T_i \le T \le T_{i+1}
\end{cases}$$

All interpolated outputs are clamped to $[0, 100]$ to guarantee valid PWM duty cycles.

## 2. Sensor Sources & Aggregation

Custom fan curves can bind to different sensor inputs via the `sensor_source` parameter:

| Sensor Source Key | Description | Implementation Source |
| :--- | :--- | :--- |
| `cpu_package` | Intel/AMD CPU Package Temperature | `coretemp` / `k10temp` / `zenpower` hwmon |
| `gpu_core` | Dedicated GPU Junction/Edge Temperature | NVIDIA NVML / AMD `amdgpu` sysfs |
| `max` | Maximum observed temperature across all monitored hardware zones | Dynamic computation: $\max(T_\text{CPU}, T_\text{GPU}, \dots)$ |

## 3. Hysteresis & Rapid Transition Damping

To prevent mechanical fan oscillation and acoustic stutter around inflection points, the engine incorporates a configurable temperature hysteresis $\Delta T_\text{hyst}$ (default 2.0°C).

- Fan duty cycle increases immediately upon temperature elevation.
- Fan duty cycle reductions are deferred until the measured temperature drops below $T - \Delta T_\text{hyst}$.

## 4. Sampling & Actuation Loop

The runtime daemon executes curve evaluation on a lightweight asynchronous timer loop (default 1000ms):
1. Read current temperature from the bound `sensor_source`.
2. Compute $S(T)$ using [`FanCurve::interpolate_speed`](file:///data/rspace/codespace/projects/capeit/crates/capeit-core/src/telemetry.rs#L67).
3. If $|S(T) - S_\text{current}| \ge 2\%$, dispatch PWM duty cycle update to the hardware provider.
4. Broadcast updated RPM and duty cycle in telemetry stream.
