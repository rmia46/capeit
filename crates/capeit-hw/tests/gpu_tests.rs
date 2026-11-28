use std::fs;
use tempfile::tempdir;

use capeit_core::provider::{GpuProvider, HardwareProvider};
use capeit_hw::gpu::{
    check_pci_runtime_status, AmdGpuProvider, CompositeGpuProvider, IntelGpuProvider,
    NvidiaGpuProvider,
};

#[test]
fn test_check_pci_runtime_status() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let pci_path = root.join("sys/bus/pci/devices/0000:01:00.0/power");
    fs::create_dir_all(&pci_path).unwrap();

    fs::write(pci_path.join("runtime_status"), "suspended\n").unwrap();
    assert!(check_pci_runtime_status(root, "0000:01:00.0"));
    assert!(check_pci_runtime_status(root, "00000000:01:00.0"));

    fs::write(pci_path.join("runtime_status"), "active\n").unwrap();
    assert!(!check_pci_runtime_status(root, "0000:01:00.0"));
}

#[tokio::test]
async fn test_nvidia_gpu_provider_suspended_telemetry() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let pci_path = root.join("sys/bus/pci/devices/0000:01:00.0/power");
    fs::create_dir_all(&pci_path).unwrap();
    fs::write(pci_path.join("runtime_status"), "suspended\n").unwrap();

    let provider =
        NvidiaGpuProvider::probe_with_bus_id_and_root(root.to_path_buf(), "0000:01:00.0")
            .expect("Probe should succeed");

    assert!(provider.is_suspended());

    let telem = provider.get_telemetry().await.unwrap();
    assert_eq!(telem.vendor, "NVIDIA");
    assert!(!telem.is_active);
    assert!(telem.is_suspended);
    assert_eq!(telem.clock_mhz, 0);
    assert_eq!(telem.power_w, 0.0);
}

#[tokio::test]
async fn test_amd_gpu_provider_virtual_mock() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let card_dir = root.join("sys/class/drm/card0");
    let device_dir = card_dir.join("device");
    let hwmon_dir = device_dir.join("hwmon/hwmon1");
    fs::create_dir_all(&hwmon_dir).unwrap();

    fs::write(device_dir.join("vendor"), "0x1002\n").unwrap();
    fs::write(device_dir.join("product_name"), "AMD Radeon RX 6800M\n").unwrap();
    fs::write(
        device_dir.join("power_dpm_force_performance_level"),
        "auto\n",
    )
    .unwrap();
    fs::write(device_dir.join("gpu_busy_percent"), "35\n").unwrap();
    fs::write(device_dir.join("mem_info_vram_used"), "1073741824\n").unwrap(); // 1 GB
    fs::write(device_dir.join("mem_info_vram_total"), "8589934592\n").unwrap(); // 8 GB

    fs::write(hwmon_dir.join("temp1_input"), "58000\n").unwrap();
    fs::write(hwmon_dir.join("power1_average"), "45000000\n").unwrap();
    fs::write(hwmon_dir.join("power1_cap"), "100000000\n").unwrap();
    fs::write(hwmon_dir.join("freq1_input"), "1500000000\n").unwrap();

    let provider = AmdGpuProvider::probe_with_root(root).expect("Probe AMD should succeed");
    assert!(provider.probe().await.unwrap());
    assert!(!provider.is_suspended());

    let telem = provider.get_telemetry().await.unwrap();
    assert_eq!(telem.vendor, "AMD");
    assert_eq!(telem.name, "AMD Radeon RX 6800M");
    assert_eq!(telem.clock_mhz, 1500);
    assert!((telem.core_temp_c - 58.0).abs() < 0.1);
    assert!((telem.power_w - 45.0).abs() < 0.1);
    assert_eq!(telem.vram_used_mb, 1024);
    assert_eq!(telem.vram_total_mb, 8192);

    // Test locking clocks / performance level
    provider.lock_core_clocks(2000, 2200).await.unwrap();
    assert_eq!(
        fs::read_to_string(device_dir.join("power_dpm_force_performance_level"))
            .unwrap()
            .trim(),
        "high"
    );

    provider.reset_clocks().await.unwrap();
    assert_eq!(
        fs::read_to_string(device_dir.join("power_dpm_force_performance_level"))
            .unwrap()
            .trim(),
        "auto"
    );

    // Test setting power limit (120 Watts)
    provider.set_power_limit_watts(120).await.unwrap();
    assert_eq!(
        fs::read_to_string(hwmon_dir.join("power1_cap"))
            .unwrap()
            .trim(),
        "120000000"
    );
}

#[tokio::test]
async fn test_intel_gpu_provider_virtual_mock() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    let card_dir = root.join("sys/class/drm/card1");
    let device_dir = card_dir.join("device");
    fs::create_dir_all(&device_dir).unwrap();

    fs::write(device_dir.join("vendor"), "0x8086\n").unwrap();
    fs::write(
        device_dir.join("product_name"),
        "Intel Raptor Lake UHD Graphics\n",
    )
    .unwrap();
    fs::write(card_dir.join("gt_max_freq_mhz"), "1550\n").unwrap();
    fs::write(card_dir.join("gt_act_freq_mhz"), "800\n").unwrap();
    fs::write(card_dir.join("gt_RP0_freq_mhz"), "1550\n").unwrap();
    fs::write(card_dir.join("gt_min_freq_mhz"), "300\n").unwrap();

    let provider = IntelGpuProvider::probe_with_root(root).expect("Probe Intel should succeed");
    assert!(provider.probe().await.unwrap());
    assert!(!provider.is_suspended());

    let telem = provider.get_telemetry().await.unwrap();
    assert_eq!(telem.vendor, "Intel");
    assert_eq!(telem.clock_mhz, 800);

    // Lock max frequency to 1100 MHz
    provider.lock_core_clocks(400, 1100).await.unwrap();
    assert_eq!(
        fs::read_to_string(card_dir.join("gt_max_freq_mhz"))
            .unwrap()
            .trim(),
        "1100"
    );

    // Reset clocks back to RP0
    provider.reset_clocks().await.unwrap();
    assert_eq!(
        fs::read_to_string(card_dir.join("gt_max_freq_mhz"))
            .unwrap()
            .trim(),
        "1550"
    );
}

#[tokio::test]
async fn test_composite_gpu_provider_delegation() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // Create Intel iGPU
    let card_intel = root.join("sys/class/drm/card0");
    fs::create_dir_all(card_intel.join("device")).unwrap();
    fs::write(card_intel.join("device/vendor"), "0x8086\n").unwrap();
    fs::write(card_intel.join("gt_max_freq_mhz"), "1500\n").unwrap();
    fs::write(card_intel.join("gt_act_freq_mhz"), "600\n").unwrap();

    // Create NVIDIA dGPU PCI node (suspended)
    let pci_nvidia = root.join("sys/bus/pci/devices/0000:01:00.0");
    fs::create_dir_all(pci_nvidia.join("power")).unwrap();
    fs::write(pci_nvidia.join("vendor"), "0x10de\n").unwrap();
    fs::write(pci_nvidia.join("power/runtime_status"), "suspended\n").unwrap();

    let composite =
        CompositeGpuProvider::probe_with_root(root).expect("Composite probe should succeed");
    assert!(composite.is_suspended());
    let telem = composite.get_telemetry().await.unwrap();
    assert_eq!(telem.vendor, "NVIDIA");
    assert!(telem.is_suspended);
    assert_eq!(telem.clock_mhz, 0);

    assert!(composite.secondary().is_some());
    let i_telem = composite
        .secondary()
        .unwrap()
        .get_telemetry()
        .await
        .unwrap();
    assert_eq!(i_telem.vendor, "Intel");
    assert_eq!(i_telem.clock_mhz, 600);
}

#[tokio::test]
async fn test_gpu_live_host_readonly() {
    if let Ok(gpu) = CompositeGpuProvider::probe() {
        println!("Live GPU primary descriptor: {:?}", gpu.descriptor());
        println!("Live GPU suspended status: {}", gpu.is_suspended());
        let telem = gpu.get_telemetry().await.unwrap();
        println!("Live GPU telemetry: {:?}", telem);
    }
}
