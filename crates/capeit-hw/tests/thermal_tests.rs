use std::fs;
use tempfile::tempdir;

use capeit_core::provider::{HardwareProvider, ThermalProvider};
use capeit_hw::thermal::LinuxThermalProvider;

#[tokio::test]
async fn test_thermal_provider_virtual_mock() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // 1. Setup mock ACPI platform_profile
    let acpi_dir = root.join("sys/firmware/acpi");
    fs::create_dir_all(&acpi_dir).unwrap();
    fs::write(
        acpi_dir.join("platform_profile_choices"),
        "low-power quiet balanced performance\n",
    )
    .unwrap();
    fs::write(acpi_dir.join("platform_profile"), "balanced\n").unwrap();

    // 2. Setup mock hwmon sensors (coretemp) and fans (acer)
    let hwmon0 = root.join("sys/class/hwmon/hwmon0");
    let hwmon1 = root.join("sys/class/hwmon/hwmon1");
    fs::create_dir_all(&hwmon0).unwrap();
    fs::create_dir_all(&hwmon1).unwrap();

    fs::write(hwmon0.join("name"), "coretemp\n").unwrap();
    fs::write(hwmon0.join("temp1_label"), "Package id 0\n").unwrap();
    fs::write(hwmon0.join("temp1_input"), "68000\n").unwrap();
    fs::write(hwmon0.join("temp1_crit"), "100000\n").unwrap();
    fs::write(hwmon0.join("temp2_label"), "Core 0\n").unwrap();
    fs::write(hwmon0.join("temp2_input"), "96000\n").unwrap();
    fs::write(hwmon0.join("temp2_crit"), "95000\n").unwrap();

    fs::write(hwmon1.join("name"), "acer\n").unwrap();
    fs::write(hwmon1.join("fan1_label"), "CPU Fan\n").unwrap();
    fs::write(hwmon1.join("fan1_input"), "2400\n").unwrap();
    fs::write(hwmon1.join("fan2_label"), "GPU Fan\n").unwrap();
    fs::write(hwmon1.join("fan2_input"), "2250\n").unwrap();

    // 3. Probe provider
    let provider =
        LinuxThermalProvider::probe_with_root(root).expect("Thermal probe should succeed");
    assert!(provider.probe().await.unwrap());
    assert_eq!(provider.sensors().len(), 2);
    assert_eq!(provider.fans().len(), 2);

    let desc = provider.descriptor();
    assert_eq!(desc.id, "linux-thermal");

    // 4. Test platform profile reading & switching
    let pp = provider.get_platform_profile().await.unwrap();
    assert!(pp.supported);
    assert_eq!(pp.current, "balanced");
    assert_eq!(
        pp.available,
        vec!["low-power", "quiet", "balanced", "performance"]
    );

    provider.set_platform_profile("performance").await.unwrap();
    assert_eq!(
        fs::read_to_string(acpi_dir.join("platform_profile"))
            .unwrap()
            .trim(),
        "performance"
    );

    // Rejection of invalid profile string
    assert!(provider
        .set_platform_profile("overclock-max")
        .await
        .is_err());

    // 5. Test sensor readings & critical threshold flag
    let readings = provider.get_sensor_readings().await.unwrap();
    assert_eq!(readings.len(), 2);
    assert_eq!(readings[0].label, "Package id 0");
    assert!((readings[0].temp_c - 68.0).abs() < 0.1);
    assert!(!readings[0].is_critical);

    assert_eq!(readings[1].label, "Core 0");
    assert!((readings[1].temp_c - 96.0).abs() < 0.1);
    assert!(readings[1].is_critical);

    // 6. Test fan RPM reading
    let fans = provider.get_fan_devices().await.unwrap();
    assert_eq!(fans.len(), 2);
    assert_eq!(fans[0].label, "CPU Fan");
    assert_eq!(fans[0].current_rpm, 2400);
    assert_eq!(fans[1].label, "GPU Fan");
    assert_eq!(fans[1].current_rpm, 2250);
}

#[tokio::test]
async fn test_thermal_live_host_readonly() {
    if let Ok(thermal) = LinuxThermalProvider::probe() {
        println!("Live Thermal Descriptor: {:?}", thermal.descriptor());
        let pp = thermal.get_platform_profile().await.unwrap();
        println!(
            "Live Platform Profile: current='{}', available={:?}",
            pp.current, pp.available
        );

        let readings = thermal.get_sensor_readings().await.unwrap();
        println!(
            "Live Sensors (count: {}): {:?}",
            readings.len(),
            &readings[..readings.len().min(5)]
        );

        let fans = thermal.get_fan_devices().await.unwrap();
        println!("Live Fans: {:?}", fans);
    }
}

#[tokio::test]
async fn test_thermal_provider_controllable_hwmon_pwm() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let hwmon0 = root.join("sys/class/hwmon/hwmon0");
    fs::create_dir_all(&hwmon0).unwrap();
    fs::write(hwmon0.join("name"), "nct6775\n").unwrap();
    fs::write(hwmon0.join("fan1_label"), "Chassis Fan 1\n").unwrap();
    fs::write(hwmon0.join("fan1_input"), "1500\n").unwrap();
    fs::write(hwmon0.join("pwm1"), "128\n").unwrap();
    fs::write(hwmon0.join("pwm1_enable"), "2\n").unwrap();

    let provider = LinuxThermalProvider::probe_with_root(root).unwrap();
    let desc = provider.descriptor();
    assert!(desc
        .capabilities
        .iter()
        .any(|c| c.kind == capeit_core::provider::CapabilityKind::FanSpeedControl));
    assert!(desc
        .capabilities
        .iter()
        .any(|c| c.kind == capeit_core::provider::CapabilityKind::FanCurveControl));

    let fans = provider.get_fan_devices().await.unwrap();
    assert_eq!(fans.len(), 1);
    assert!(fans[0].is_controllable);
    assert_eq!(fans[0].mode, capeit_core::telemetry::FanMode::Auto);

    // Set fan speed to 50%
    provider.set_fan_speed(1, 50).await.unwrap();
    assert_eq!(fs::read_to_string(hwmon0.join("pwm1_enable")).unwrap().trim(), "1");
    assert_eq!(fs::read_to_string(hwmon0.join("pwm1")).unwrap().trim(), "127");

    let fans = provider.get_fan_devices().await.unwrap();
    assert_eq!(fans[0].mode, capeit_core::telemetry::FanMode::Fixed(49)); // 127 * 100 / 255 = 49

    // Register fan curve
    let curve = capeit_core::telemetry::FanCurve::new(
        "1",
        "cpu_package",
        vec![
            capeit_core::telemetry::CurvePoint::new(40.0, 30),
            capeit_core::telemetry::CurvePoint::new(80.0, 90),
        ],
        2.0,
    );
    provider.set_fan_curve(&curve).await.unwrap();
    let curves = provider.get_fan_curves().await.unwrap();
    assert_eq!(curves.len(), 1);
    assert_eq!(curves[0].fan_id, "1");

    // Set fan auto - verifies curve is cleared from registered curves
    provider.set_fan_auto(1).await.unwrap();
    assert_eq!(fs::read_to_string(hwmon0.join("pwm1_enable")).unwrap().trim(), "2");
    let curves_after = provider.get_fan_curves().await.unwrap();
    assert_eq!(curves_after.len(), 0);
}

#[tokio::test]
async fn test_thermal_provider_acer_predator_sense() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let predator_dir = root.join("sys/devices/platform/acer-wmi/predator_sense");
    fs::create_dir_all(&predator_dir).unwrap();
    fs::write(predator_dir.join("fan_speed"), "0,0\n").unwrap();

    let hwmon0 = root.join("sys/class/hwmon/hwmon0");
    fs::create_dir_all(&hwmon0).unwrap();
    fs::write(hwmon0.join("name"), "acer\n").unwrap();
    fs::write(hwmon0.join("fan1_label"), "CPU Fan\n").unwrap();
    fs::write(hwmon0.join("fan1_input"), "2500\n").unwrap();
    fs::write(hwmon0.join("fan2_label"), "GPU Fan\n").unwrap();
    fs::write(hwmon0.join("fan2_input"), "2400\n").unwrap();

    let provider = LinuxThermalProvider::probe_with_root(root).unwrap();
    let fans = provider.get_fan_devices().await.unwrap();
    assert_eq!(fans.len(), 2);
    assert!(fans[0].is_controllable);
    assert!(fans[1].is_controllable);
    assert_eq!(fans[0].mode, capeit_core::telemetry::FanMode::Auto);

    // Set CPU fan to 80%
    provider.set_fan_speed(1, 80).await.unwrap();
    assert_eq!(fs::read_to_string(predator_dir.join("fan_speed")).unwrap().trim(), "80,0");

    // Set GPU fan to 60%
    provider.set_fan_speed(2, 60).await.unwrap();
    assert_eq!(fs::read_to_string(predator_dir.join("fan_speed")).unwrap().trim(), "80,60");

    let fans = provider.get_fan_devices().await.unwrap();
    assert_eq!(fans[0].mode, capeit_core::telemetry::FanMode::Fixed(80));
    assert_eq!(fans[1].mode, capeit_core::telemetry::FanMode::Fixed(60));

    // Restore CPU fan to auto
    provider.set_fan_auto(1).await.unwrap();
    assert_eq!(fs::read_to_string(predator_dir.join("fan_speed")).unwrap().trim(), "0,60");

    // Restore GPU fan to auto: verifies that "0,0\n" is written when all fans are in auto
    provider.set_fan_auto(2).await.unwrap();
    assert_eq!(fs::read_to_string(predator_dir.join("fan_speed")).unwrap().trim(), "0,0");

    // Piecewise linear interpolation helper
    use capeit_core::telemetry::{CurvePoint, FanCurve};
    use capeit_hw::thermal::interpolate_fan_speed;

    let curve = FanCurve::new(
        "cpu_fan",
        "cpu_package",
        vec![
            CurvePoint::new(45.0, 30),
            CurvePoint::new(75.0, 90),
        ],
        1.0,
    );
    assert_eq!(interpolate_fan_speed(&curve, 60.0), 60);
}
