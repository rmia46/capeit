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
