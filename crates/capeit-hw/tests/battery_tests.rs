use std::fs;
use tempfile::tempdir;

use capeit_core::provider::{BatteryProvider, HardwareProvider};
use capeit_hw::battery::LinuxBatteryProvider;

#[tokio::test]
async fn test_battery_provider_virtual_mock() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // 1. Setup mock AC adapter: ACAD (type=Mains, online=1)
    let acad_dir = root.join("sys/class/power_supply/ACAD");
    fs::create_dir_all(&acad_dir).unwrap();
    fs::write(acad_dir.join("type"), "Mains\n").unwrap();
    fs::write(acad_dir.join("online"), "1\n").unwrap();

    // 2. Setup mock Battery: BAT1
    let bat_dir = root.join("sys/class/power_supply/BAT1");
    fs::create_dir_all(&bat_dir).unwrap();
    fs::write(bat_dir.join("type"), "Battery\n").unwrap();
    fs::write(bat_dir.join("status"), "Charging\n").unwrap();
    fs::write(bat_dir.join("capacity"), "80\n").unwrap();
    fs::write(bat_dir.join("charge_full"), "4500000\n").unwrap();
    fs::write(bat_dir.join("charge_full_design"), "5000000\n").unwrap();
    fs::write(bat_dir.join("power_now"), "18500000\n").unwrap(); // 18.5 W
    fs::write(bat_dir.join("cycle_count"), "42\n").unwrap();
    fs::write(bat_dir.join("charge_control_end_threshold"), "80\n").unwrap();

    // 3. Probe provider
    let provider =
        LinuxBatteryProvider::probe_with_root(root).expect("Battery probe should succeed");
    assert!(provider.probe().await.unwrap());
    assert_eq!(provider.ac_paths().len(), 1);
    assert!(provider.bat_path().is_some());
    assert!(provider.charge_threshold_path().is_some());

    let desc = provider.descriptor();
    assert_eq!(desc.id, "linux-battery");
    assert_eq!(desc.capabilities.len(), 1);

    // 4. Test AC connected state
    assert!(provider.is_ac_connected().await.unwrap());

    // Disconnect AC
    fs::write(acad_dir.join("online"), "0\n").unwrap();
    assert!(!provider.is_ac_connected().await.unwrap());

    // 5. Test battery telemetry
    let telem = provider.get_battery_telemetry().await.unwrap();
    assert!(telem.present);
    assert_eq!(telem.status, "Charging");
    assert_eq!(telem.capacity_pct, 80);
    assert!((telem.power_w - 18.5).abs() < 0.1);
    assert!((telem.health_pct - 90.0).abs() < 0.1); // 4500000 / 5000000 * 100
    assert_eq!(telem.cycle_count, 42);
    assert_eq!(telem.charge_threshold_end, Some(80));
    assert!(telem.supports_charge_control);

    // 6. Test charge threshold writing & clamping
    provider.set_charge_threshold(60).await.unwrap();
    assert_eq!(
        fs::read_to_string(bat_dir.join("charge_control_end_threshold"))
            .unwrap()
            .trim(),
        "60"
    );

    // Clamps below 20 up to 20
    provider.set_charge_threshold(10).await.unwrap();
    assert_eq!(
        fs::read_to_string(bat_dir.join("charge_control_end_threshold"))
            .unwrap()
            .trim(),
        "20"
    );

    // Clamps above 100 down to 100
    provider.set_charge_threshold(120).await.unwrap();
    assert_eq!(
        fs::read_to_string(bat_dir.join("charge_control_end_threshold"))
            .unwrap()
            .trim(),
        "100"
    );
}

#[tokio::test]
async fn test_battery_live_host_readonly() {
    if let Ok(battery) = LinuxBatteryProvider::probe() {
        println!("Live Battery Descriptor: {:?}", battery.descriptor());
        let ac_online = battery.is_ac_connected().await.unwrap();
        println!("Live AC Connected: {}", ac_online);

        let telem = battery.get_battery_telemetry().await.unwrap();
        println!("Live Battery Telemetry: {:?}", telem);
    }
}
