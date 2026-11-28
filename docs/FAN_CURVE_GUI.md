# CapeIt 1.0 Fan Curve GUI & Visual Architecture

## 1. Overview

The CapeIt graphical interface is built with [Slint](https://slint.dev/) and provides a hardware-accelerated, cyber-styled fan curve tuning dashboard. It is designed for low CPU overhead and high responsive precision.

## 2. Interactive Curve Editor Components

```
+--------------------------------------------------------------------------------+
| [PRESETS] (•) Quiet  ( ) Balanced  ( ) Aggressive  ( ) Max  | [Source: CPU v]  |
+--------------------------------------------------------------------------------+
|                                                                                |
| 100% |                                               o (92°C, 100%)            |
|      |                                    o (80°C, 80%)                        |
|  60% |                         o (65°C, 60%)                                   |
|      |              o (50°C, 40%)                                              |
|  25% |   o (35°C, 25%)                                                         |
|   0% +----------------------------------------------------------------------   |
|         30°C   40°C   50°C   60°C   70°C   80°C   90°C   100°C                 |
|                                                                                |
|  [||||||||||||||||||||||||||||||||||||||||||||||||||||||||||||||] 36-Col Bar   |
+--------------------------------------------------------------------------------+
| POINT 3 CONTROLS:                                                              |
| Target Temp: [-1] [=========O========] [+1] [ 65 ] °C                          |
| Fan Speed:   [-5] [===============O==] [+5] [ 60 ] %   [Save] [Apply] [Auto]   |
+--------------------------------------------------------------------------------+
```

### 2.1 36-Column Response Histogram
- Spans 30°C to 100°C in uniform 2.0°C increments.
- Calculated via [`FanCurveManager::column_heights`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/src/fan_curve.rs#L106).
- Renders pre-interpolated bar heights dynamically using lightweight Slint layout rectangles, bypassing costly per-frame canvas vector path rendering.

### 2.2 Interactive Graph Nodes & Hit Testing
- Normalized Euclidean hit testing in [`FanCurveManager::find_closest_point`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/src/fan_curve.rs#L116) selects nodes within ~12% radial canvas bounds.
- Node dragging dynamically clamps temperatures between predecessor ($T_{i-1} + 1^\circ\text{C}$) and successor ($T_{i+1} - 1^\circ\text{C}$) to guarantee strictly increasing monotonicity at all times.

## 3. The `CyberSlider` Touch Interaction Fix

### 3.1 Prior Defect: Runaway Feedback Loop
In naive Slint slider implementations, placing the event listener on the sliding thumb or binding relative coordinate deltas to a shifting handle produces positive feedback:
1. User clicks or drags handle slightly to the right.
2. Value updates, causing handle `x` position to move right.
3. Next mouse delta measures distance relative to the *moved* handle or recalculates against shifted local coordinates.
4. The thumb instantly accelerates and jumps to `maximum` (100%).

### 3.2 Implemented Resolution
[`CyberSlider`](file:///data/rspace/codespace/projects/capeit/crates/capeit-gui/src/widgets.slint#L238) anchors a static `TouchArea` covering the entire widget bounding box (`width: 100%`, `height: 100%`):

```slint
touch := TouchArea {
    enabled: root.enabled;
    width: 100%;
    height: 100%;

    pointer-event(event) => {
        if (event.button == PointerEventButton.left && event.kind == PointerEventKind.down && root.enabled) {
            let ratio = Math.max(0.0, Math.min(1.0, self.mouse-x / root.width));
            root.value = root.minimum + ratio * (root.maximum - root.minimum);
            root.changed(root.value);
        }
    }

    moved => {
        if (self.pressed && root.enabled) {
            let ratio = Math.max(0.0, Math.min(1.0, self.mouse-x / root.width));
            root.value = root.minimum + ratio * (root.maximum - root.minimum);
            root.changed(root.value);
        }
    }
}
```

- **Invariant Reference Frame**: `self.mouse-x` is measured against `root.width`, which never moves during value updates.
- **Immediate Precision Snapping**: Clicking anywhere along the track evaluates `ratio = mouse-x / root.width` cleanly.
- **Zero Runaway or Oscillation**: Dragging tracks the cursor with 1:1 tactile responsiveness.

## 4. Multi-Modal Control Matrix

Users can adjust selected control points through four synchronized control channels:
1. **Direct Canvas Drag**: Visual dragging with auto-clamping.
2. **CyberSlider**: Smooth continuous touch and drag adjustment.
3. **Step Buttons**: `[-1]`/`[+1]` for temperature; `[-5]`/`[+5]` for speed.
4. **Direct LineEdit**: Keyboard entry with input validation on `accepted`.

## 5. Preset Profiles

| Preset | Point Count | Profile Characteristics |
| :--- | :--- | :--- |
| **Quiet** | 5 | Zero-RPM below 40°C; gentle ramp to preserve acoustics. |
| **Balanced** | 5 | 25% idle duty cycle, 50% at 57.5°C, 100% at 92°C. |
| **Aggressive** | 5 | 40% idle duty cycle, early steep ramp reaching 100% at 85°C. |
| **Max Cooling** | 4 | 100% fixed duty cycle across all operating temperatures. |
| **Custom** | 2–10 | User-defined points saved locally in named user configurations. |
