use capeit_core::telemetry::{
    BatteryTelemetry, FanDevice, GpuTelemetry, PlatformProfileInfo, SensorReading,
    TelemetrySnapshot,
};

#[test]
fn test_telemetry_snapshot_serde_roundtrip() {
    let snapshot = TelemetrySnapshot {
        timestamp_epoch_ms: 1716000000000,
        uptime_secs: 3600,
        ac_connected: true,
        active_profile: "balanced".to_string(),
        is_throttled: false,
        cpu_name: "Intel Core i5-14500HX".to_string(),
        cpu_usage_pct: 12.5,
        cpu_package_temp_c: 48.0,
        cpu_package_power_w: 24.8,
        cpu_frequencies_mhz: vec![2400, 2400, 2400, 2400],
        cpu_epp: "balance_performance".to_string(),
        cpu_turbo_enabled: true,
        gpu_name: "NVIDIA GeForce RTX 4050 Max-Q".to_string(),
        gpu_is_active: false,
        gpu_is_suspended: true,
        gpu_temp_c: 0.0,
        gpu_clock_mhz: 0,
        gpu_usage_pct: 0.0,
        gpu_power_w: 0.0,
        vram_used_mb: 0,
        vram_total_mb: 6144,
        ram_used_gb: 4.8,
        ram_total_gb: 16.0,
        platform_profile: "balanced".to_string(),
        available_platform_profiles: vec![
            "quiet".to_string(),
            "balanced".to_string(),
            "performance".to_string(),
        ],
        fan_speeds_rpm: vec![("CPU Fan".to_string(), 2100), ("GPU Fan".to_string(), 0)],
        battery_capacity_pct: 85,
        battery_power_w: 0.0,
        battery_health_pct: 98.5,
        battery_cycle_count: 142,
        battery_charge_threshold: Some(80),
    };

    let json = serde_json::to_string(&snapshot).expect("serialize snapshot");
    let deserialized: TelemetrySnapshot =
        serde_json::from_str(&json).expect("deserialize snapshot");

    assert_eq!(snapshot, deserialized);
}

#[test]
fn test_subsystem_telemetry_defaults() {
    let gpu = GpuTelemetry::default();
    assert_eq!(gpu.clock_mhz, 0);
    assert!(!gpu.is_active);

    let bat = BatteryTelemetry::default();
    assert_eq!(bat.capacity_pct, 0);

    let fan = FanDevice {
        index: 0,
        label: "Processor Cooler".to_string(),
        current_rpm: 2500,
        is_controllable: true,
        ..Default::default()
    };
    assert_eq!(fan.current_rpm, 2500);

    let sensor = SensorReading::new("Package id 0", 55.5, false);
    assert_eq!(sensor.temp_c, 55.5);

    let platform = PlatformProfileInfo {
        current: "balanced".to_string(),
        available: vec![
            "low-power".to_string(),
            "balanced".to_string(),
            "performance".to_string(),
        ],
        supported: true,
    };
    assert_eq!(platform.available.len(), 3);
}

#[test]
fn test_fan_curve_interpolation_and_serde() {
    use capeit_core::telemetry::{CurvePoint, FanCurve, FanMode};

    let curve = FanCurve::new(
        "fan1",
        "cpu_package",
        vec![
            CurvePoint::new(40.0, 20),
            CurvePoint::new(60.0, 50),
            CurvePoint::new(80.0, 100),
        ],
        2.0,
    );

    // Below lowest point
    assert_eq!(curve.interpolate_speed(30.0), 20);
    // Exact point
    assert_eq!(curve.interpolate_speed(40.0), 20);
    // Interpolated midpoint (50C is halfway between 40C:20% and 60C:50% -> 35%)
    assert_eq!(curve.interpolate_speed(50.0), 35);
    // Exact midpoint
    assert_eq!(curve.interpolate_speed(60.0), 50);
    // Interpolated 70C (halfway between 60C:50% and 80C:100% -> 75%)
    assert_eq!(curve.interpolate_speed(70.0), 75);
    // Above highest point
    assert_eq!(curve.interpolate_speed(95.0), 100);

    // Serde roundtrip
    let json = serde_json::to_string(&curve).unwrap();
    let deserialized: FanCurve = serde_json::from_str(&json).unwrap();
    assert_eq!(curve, deserialized);

    // FanMode
    assert_eq!(FanMode::default(), FanMode::Auto);
}

#[test]
fn test_fan_curve_validation() {
    use capeit_core::telemetry::{CurvePoint, FanCurve};

    // Valid curve
    let valid_curve = FanCurve::new(
        "1",
        "cpu_package",
        vec![
            CurvePoint::new(35.0, 20),
            CurvePoint::new(55.0, 50),
            CurvePoint::new(85.0, 100),
        ],
        2.0,
    );
    assert!(valid_curve.validate().is_ok());

    // Invalid: less than 2 points
    let one_pt = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(50.0, 50)],
        2.0,
    );
    assert!(one_pt.validate().is_err());

    // Invalid: temp < 30
    let temp_low = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(25.0, 20), CurvePoint::new(60.0, 50)],
        2.0,
    );
    assert!(temp_low.validate().is_err());

    // Invalid: temp > 100
    let temp_high = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(40.0, 20), CurvePoint::new(105.0, 100)],
        2.0,
    );
    assert!(temp_high.validate().is_err());

    // Invalid: speed > 100
    let speed_high = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(40.0, 20), CurvePoint::new(80.0, 105)],
        2.0,
    );
    assert!(speed_high.validate().is_err());

    // Invalid: non-increasing temperatures
    let non_increasing = FanCurve::new(
        "1",
        "cpu_package",
        vec![
            CurvePoint::new(40.0, 20),
            CurvePoint::new(60.0, 50),
            CurvePoint::new(55.0, 70),
        ],
        2.0,
    );
    assert!(non_increasing.validate().is_err());

    // Invalid: equal temperatures
    let equal_temps = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(40.0, 20), CurvePoint::new(40.0, 50)],
        2.0,
    );
    assert!(equal_temps.validate().is_err());

    // Invalid: more than 10 points
    let eleven_pts = FanCurve::new(
        "1",
        "cpu_package",
        (30..=40)
            .map(|t| CurvePoint::new(t as f32 * 2.0, 50))
            .collect(),
        2.0,
    );
    assert_eq!(eleven_pts.points.len(), 11);
    assert!(eleven_pts.validate().is_err());
}
