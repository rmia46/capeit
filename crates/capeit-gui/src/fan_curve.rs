use capeit_core::telemetry::{CurvePoint, FanCurve};
use std::collections::HashMap;

/// State manager for custom interactive fan curve editing and presets.
#[derive(Debug, Clone)]
pub struct FanCurveManager {
    pub points: Vec<CurvePoint>,
    pub selected_idx: usize,
    pub sensor_source: String, // "cpu_package", "gpu_core", "max"
    pub active_preset: String, // "quiet", "balanced", "aggressive", "max", "custom"
    pub saved_curves: HashMap<String, Vec<CurvePoint>>,
}

impl Default for FanCurveManager {
    fn default() -> Self {
        Self::new()
    }
}

impl FanCurveManager {
    pub fn new() -> Self {
        Self {
            points: Self::preset_balanced(),
            selected_idx: 2,
            sensor_source: "cpu_package".to_string(),
            active_preset: "balanced".to_string(),
            saved_curves: HashMap::new(),
        }
    }

    pub fn preset_quiet() -> Vec<CurvePoint> {
        vec![
            CurvePoint::new(40.0, 0),
            CurvePoint::new(55.0, 25),
            CurvePoint::new(70.0, 45),
            CurvePoint::new(82.0, 70),
            CurvePoint::new(95.0, 100),
        ]
    }

    pub fn preset_balanced() -> Vec<CurvePoint> {
        vec![
            CurvePoint::new(35.0, 25),
            CurvePoint::new(50.0, 40),
            CurvePoint::new(65.0, 60),
            CurvePoint::new(80.0, 80),
            CurvePoint::new(92.0, 100),
        ]
    }

    pub fn preset_aggressive() -> Vec<CurvePoint> {
        vec![
            CurvePoint::new(30.0, 40),
            CurvePoint::new(45.0, 60),
            CurvePoint::new(60.0, 80),
            CurvePoint::new(75.0, 95),
            CurvePoint::new(85.0, 100),
        ]
    }

    pub fn preset_max() -> Vec<CurvePoint> {
        vec![
            CurvePoint::new(30.0, 100),
            CurvePoint::new(50.0, 100),
            CurvePoint::new(70.0, 100),
            CurvePoint::new(85.0, 100),
        ]
    }

    /// Selects a standard curve preset.
    pub fn select_preset(&mut self, name: &str) -> Result<(), String> {
        let preset = match name.to_lowercase().as_str() {
            "quiet" => Self::preset_quiet(),
            "balanced" => Self::preset_balanced(),
            "aggressive" => Self::preset_aggressive(),
            "max" => Self::preset_max(),
            _ => return Err(format!("Unknown preset '{name}'")),
        };
        self.points = preset;
        self.selected_idx = (self.points.len() / 2).min(self.points.len() - 1);
        self.active_preset = name.to_lowercase();
        Ok(())
    }

    /// Validates the current fan curve points against hardware safety boundaries.
    pub fn validate(&self) -> Result<(), String> {
        FanCurve::validate_points(&self.points)
    }

    /// Computes piecewise linear interpolation of fan speed for a given temperature
    /// directly over `&self.points` without heap allocation.
    pub fn interpolate_speed(&self, temp_c: f32) -> u8 {
        let Some(first) = self.points.first() else {
            return 0;
        };
        if temp_c <= first.temp_c {
            return first.speed_pct.min(100);
        }
        let last = self.points.last().unwrap();
        if temp_c >= last.temp_c {
            return last.speed_pct.min(100);
        }

        for pair in self.points.windows(2) {
            let p1 = &pair[0];
            let p2 = &pair[1];
            if temp_c >= p1.temp_c && temp_c <= p2.temp_c {
                let range = p2.temp_c - p1.temp_c;
                if range <= 0.001 {
                    return p1.speed_pct.min(100);
                }
                let ratio = (temp_c - p1.temp_c) / range;
                let speed =
                    f32::from(p1.speed_pct) + ratio * (f32::from(p2.speed_pct) - f32::from(p1.speed_pct));
                return (speed.round() as u8).min(100);
            }
        }

        first.speed_pct.min(100)
    }

    /// Returns normalized heights (0.0 to 1.0) for 36 columns across 30°C to 100°C (2°C increments).
    pub fn column_heights(&self) -> Vec<f32> {
        (0..=35)
            .map(|i| {
                let temp = 30.0 + (i as f32) * 2.0;
                (self.interpolate_speed(temp) as f32) / 100.0
            })
            .collect()
    }

    /// Generates SVG `(line_path, area_path)` strings in a `0..70` x `0..100` viewbox
    /// covering 30°C–100°C (X) and 100%–0% (Y, top-down).
    pub fn svg_paths(&self) -> (String, String) {
        if self.points.is_empty() {
            return (String::new(), String::new());
        }

        let first_y = (100.0 - f32::from(self.points[0].speed_pct)).clamp(0.0, 100.0);
        let last_y = (100.0 - f32::from(self.points[self.points.len() - 1].speed_pct)).clamp(0.0, 100.0);

        let mut line = format!("M 0 {first_y:.2}");
        for pt in &self.points {
            let x = (pt.temp_c - 30.0).clamp(0.0, 70.0);
            let y = (100.0 - f32::from(pt.speed_pct)).clamp(0.0, 100.0);
            line.push_str(&format!(" L {x:.2} {y:.2}"));
        }
        line.push_str(&format!(" L 70 {last_y:.2}"));

        let area = format!("{line} L 70 100 L 0 100 Z");
        (line, area)
    }

    /// Finds closest point index to a given (temp, speed) coordinate within hit threshold.
    pub fn find_closest_point(&self, temp: f32, speed: f32) -> Option<usize> {
        let mut closest = None;
        let mut min_dist = f32::MAX;

        for (idx, pt) in self.points.iter().enumerate() {
            // Normalized Euclidean distance
            let dt = (pt.temp_c - temp) / 70.0;
            let ds = (pt.speed_pct as f32 - speed) / 100.0;
            let dist = (dt * dt + ds * ds).sqrt();
            if dist < min_dist {
                min_dist = dist;
                closest = Some(idx);
            }
        }

        // Hit radius: roughly ~10% of canvas dimensions
        if min_dist <= 0.12 {
            closest
        } else {
            None
        }
    }

    /// Drags a point to new (temp, speed) while enforcing temperature order constraints.
    pub fn drag_point(&mut self, idx: usize, raw_temp: f32, raw_speed: f32) {
        if idx >= self.points.len() {
            return;
        }

        let min_t = if idx == 0 {
            30.0
        } else {
            self.points[idx - 1].temp_c + 1.0
        };

        let max_t = if idx + 1 < self.points.len() {
            self.points[idx + 1].temp_c - 1.0
        } else {
            100.0
        };

        let clamped_t = raw_temp.clamp(min_t, max_t);
        let clamped_s = (raw_speed.clamp(0.0, 100.0).round() as u8).min(100);

        self.points[idx] = CurvePoint::new(clamped_t.round(), clamped_s);
        self.selected_idx = idx;
        self.active_preset = "custom".to_string();
    }

    /// Adds a new control point at (temp, speed) and sorts points.
    pub fn add_point(&mut self, temp: f32, speed: u8) -> Result<usize, String> {
        if self.points.len() >= 10 {
            return Err("Cannot add point: maximum of 10 control points reached.".to_string());
        }

        let clamped_t = temp.clamp(30.0, 100.0).round();
        let clamped_s = speed.min(100);

        // Check for duplicate temperature within 1.0°C
        if let Some(existing) = self
            .points
            .iter()
            .find(|p| (p.temp_c - clamped_t).abs() < 1.0)
        {
            return Err(format!(
                "A control point already exists at {:.0}°C ({:.0}%). Points must have distinct temperatures.",
                existing.temp_c, existing.speed_pct
            ));
        }

        self.points.push(CurvePoint::new(clamped_t, clamped_s));
        self.points
            .sort_by(|a, b| a.temp_c.partial_cmp(&b.temp_c).unwrap());

        let new_idx = self
            .points
            .iter()
            .position(|p| (p.temp_c - clamped_t).abs() < 0.1)
            .unwrap_or(0);

        self.selected_idx = new_idx;
        self.active_preset = "custom".to_string();
        Ok(new_idx)
    }

    /// Deletes a control point by index. Curve must maintain >= 2 points.
    pub fn delete_point(&mut self, idx: usize) -> Result<(), String> {
        if self.points.len() <= 2 {
            return Err(
                "Cannot delete point: a valid fan curve must have at least 2 control points."
                    .to_string(),
            );
        }
        if idx >= self.points.len() {
            return Err("Selected point index is out of range.".to_string());
        }

        self.points.remove(idx);
        self.selected_idx = self.selected_idx.min(self.points.len() - 1);
        self.active_preset = "custom".to_string();
        Ok(())
    }

    /// Updates temperature and speed for the selected point.
    pub fn update_selected_point(&mut self, temp: f32, speed: u8) -> Result<(), String> {
        let idx = self.selected_idx;
        if idx >= self.points.len() {
            return Err("No point currently selected.".to_string());
        }

        let clamped_t = temp.clamp(30.0, 100.0);
        let clamped_s = speed.min(100);

        if idx > 0 && clamped_t <= self.points[idx - 1].temp_c {
            return Err(format!(
                "Temperature {:.0}°C must be strictly greater than preceding point ({:.0}°C).",
                clamped_t,
                self.points[idx - 1].temp_c
            ));
        }
        if idx + 1 < self.points.len() && clamped_t >= self.points[idx + 1].temp_c {
            return Err(format!(
                "Temperature {:.0}°C must be strictly less than succeeding point ({:.0}°C).",
                clamped_t,
                self.points[idx + 1].temp_c
            ));
        }

        self.points[idx] = CurvePoint::new(clamped_t.round(), clamped_s);
        self.active_preset = "custom".to_string();
        Ok(())
    }

    /// Saves current curve under a custom name.
    pub fn save_named_curve(&mut self, name: &str) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Curve profile name cannot be empty.".to_string());
        }
        self.validate()?;
        self.saved_curves
            .insert(trimmed.to_string(), self.points.clone());
        self.active_preset = trimmed.to_lowercase();
        Ok(())
    }

    /// Loads a saved named curve.
    pub fn load_named_curve(&mut self, name: &str) -> Result<(), String> {
        let trimmed = name.trim();
        if let Some(pts) = self.saved_curves.get(trimmed) {
            self.points = pts.clone();
            self.selected_idx = (self.points.len() / 2).min(self.points.len() - 1);
            self.active_preset = trimmed.to_lowercase();
            Ok(())
        } else {
            Err(format!("Saved curve '{trimmed}' not found."))
        }
    }

    /// Converts to proto `FanCurve` message for transmission to daemon.
    pub fn to_proto_fan_curve(&self, fan_id: &str) -> FanCurve {
        FanCurve::new(fan_id, &self.sensor_source, self.points.clone(), 2.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_manager_presets_and_interpolation() {
        let mut mgr = FanCurveManager::new();
        assert_eq!(mgr.active_preset, "balanced");
        assert!(mgr.validate().is_ok());

        // Test clamping below lowest point
        assert_eq!(mgr.interpolate_speed(25.0), 25);
        // Test clamping above highest point
        assert_eq!(mgr.interpolate_speed(98.0), 100);

        // Switch to Quiet preset
        mgr.select_preset("quiet").unwrap();
        assert_eq!(mgr.active_preset, "quiet");
        assert_eq!(mgr.interpolate_speed(35.0), 0);
        assert_eq!(mgr.interpolate_speed(98.0), 100);

        // Switch to Aggressive preset
        mgr.select_preset("aggressive").unwrap();
        assert_eq!(mgr.active_preset, "aggressive");
        assert_eq!(mgr.interpolate_speed(30.0), 40);

        // Switch to Max preset
        mgr.select_preset("max").unwrap();
        assert_eq!(mgr.interpolate_speed(40.0), 100);
    }

    #[test]
    fn test_add_and_delete_points() {
        let mut mgr = FanCurveManager::new();
        let initial_count = mgr.points.len();

        // Add a point at 72°C, 75%
        let new_idx = mgr.add_point(72.0, 75).unwrap();
        assert_eq!(mgr.points.len(), initial_count + 1);
        assert_eq!(mgr.selected_idx, new_idx);
        assert_eq!(mgr.points[new_idx].temp_c, 72.0);
        assert_eq!(mgr.points[new_idx].speed_pct, 75);

        // Reject duplicate near existing temperature
        assert!(mgr.add_point(72.2, 80).is_err());

        // Delete point
        mgr.delete_point(new_idx).unwrap();
        assert_eq!(mgr.points.len(), initial_count);

        // Reduce down to minimum 2 points
        while mgr.points.len() > 2 {
            mgr.delete_point(0).unwrap();
        }
        assert_eq!(mgr.points.len(), 2);

        // Reject deletion below 2 points
        assert!(mgr.delete_point(0).is_err());
    }

    #[test]
    fn test_drag_point_order_preservation() {
        let mut mgr = FanCurveManager::new();
        // Points: 35, 50, 65, 80, 92
        // Try dragging point 1 (50°C) higher than point 2 (65°C)
        mgr.drag_point(1, 70.0, 50.0);
        // It must be clamped to at most point 2 - 1.0 = 64°C
        assert_eq!(mgr.points[1].temp_c, 64.0);
        assert!(mgr.validate().is_ok());

        // Try dragging point 1 lower than point 0 (35°C)
        mgr.drag_point(1, 30.0, 50.0);
        // Clamped to at least point 0 + 1.0 = 36°C
        assert_eq!(mgr.points[1].temp_c, 36.0);
        assert!(mgr.validate().is_ok());
    }

    #[test]
    fn test_save_and_load_named_curves() {
        let mut mgr = FanCurveManager::new();
        mgr.add_point(62.0, 55).unwrap();
        mgr.save_named_curve("My Custom Gaming Curve").unwrap();
        assert!(mgr.saved_curves.contains_key("My Custom Gaming Curve"));

        // Switch to Max
        mgr.select_preset("max").unwrap();
        assert_eq!(mgr.interpolate_speed(50.0), 100);

        // Reload saved curve
        mgr.load_named_curve("My Custom Gaming Curve").unwrap();
        assert!(mgr.points.iter().any(|p| p.temp_c == 62.0));
    }

    #[test]
    fn test_column_heights_calculation() {
        let mgr = FanCurveManager::new();
        let heights = mgr.column_heights();
        assert_eq!(heights.len(), 36);
        for h in heights {
            assert!((0.0..=1.0).contains(&h));
        }
    }

    #[test]
    fn test_svg_paths_generation() {
        let mgr = FanCurveManager::new();
        let (line, area) = mgr.svg_paths();
        assert!(line.starts_with("M 0 75.00"));
        assert!(line.contains("L 5.00 75.00"));
        assert!(line.ends_with("L 70 0.00"));
        assert!(area.starts_with(&line));
        assert!(area.ends_with("L 70 100 L 0 100 Z"));
    }

    #[test]
    fn test_point_limits_and_numerical_updates() {
        let mut mgr = FanCurveManager::new();
        // Balanced starts with 5 points: 35, 50, 65, 80, 92
        assert_eq!(mgr.points.len(), 5);

        // Add 5 more points -> reaches max 10
        mgr.add_point(40.0, 30).unwrap();
        mgr.add_point(45.0, 35).unwrap();
        mgr.add_point(55.0, 45).unwrap();
        mgr.add_point(60.0, 50).unwrap();
        mgr.add_point(70.0, 65).unwrap();
        assert_eq!(mgr.points.len(), 10);
        assert!(mgr.validate().is_ok());

        // Attempting to add 11th point must fail
        let err = mgr.add_point(75.0, 70);
        assert!(err.is_err());
        assert!(err.unwrap_err().contains("maximum of 10"));

        // Test numerical update of selected point
        mgr.selected_idx = 1; // point between 35 and 45
        assert!(mgr.update_selected_point(42.0, 33).is_ok());
        assert_eq!(mgr.points[1].temp_c, 42.0);
        assert_eq!(mgr.points[1].speed_pct, 33);

        // Attempt invalid update: violating monotonicity with preceding point
        assert!(mgr.update_selected_point(34.0, 33).is_err());
        // Attempt invalid update: violating monotonicity with succeeding point
        assert!(mgr.update_selected_point(46.0, 33).is_err());
    }
}
