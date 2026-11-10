use futures::{SinkExt, StreamExt};
use tempfile::tempdir;
use tokio::net::UnixListener;
use tokio_util::codec::Framed;

use capeit_core::profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ProfileSet, ThermalProfileConfig,
};
use capeit_core::provider::{AccessMode, Capability, CapabilityKind};
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_proto::codec::CapeitCodec;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};

use capeit_gui::bridge::{
    connect_daemon, fetch_capabilities, fetch_profiles, subscribe_telemetry, DebounceTarget,
    TelemetryCache, TrailingDebouncer,
};
use capeit_gui::conversion::{
    build_power_profile, calculate_average_frequency, extract_fan_rpms, format_uptime,
};
use capeit_gui::sys_info::parse_inxi_output;

#[test]
fn test_uptime_formatting() {
    assert_eq!(format_uptime(45), "0m");
    assert_eq!(format_uptime(125), "2m");
    assert_eq!(format_uptime(3660), "1h 1m");
    assert_eq!(format_uptime(90000), "1d 1h 0m");
}

#[test]
fn test_average_frequency_calculation() {
    assert_eq!(calculate_average_frequency(&[]), 0);
    assert_eq!(calculate_average_frequency(&[2400]), 2400);
    assert_eq!(calculate_average_frequency(&[2000, 3000, 4000]), 3000);
    assert_eq!(calculate_average_frequency(&[1200, 1800, 2400, 3600]), 2250);
}

#[test]
fn test_fan_rpms_extraction() {
    let empty_fans = vec![];
    assert_eq!(extract_fan_rpms(&empty_fans), (0, 0));

    let named_fans = vec![
        ("Fan 1 - CPU Fan".to_string(), 2800),
        ("Fan 2 - GPU Fan".to_string(), 3200),
    ];
    assert_eq!(extract_fan_rpms(&named_fans), (2800, 3200));

    let generic_fans = vec![
        ("tachometer_0".to_string(), 1500),
        ("tachometer_1".to_string(), 1800),
    ];
    assert_eq!(extract_fan_rpms(&generic_fans), (1500, 1800));
}

#[test]
fn test_build_power_profile_conversion() {
    let profile = build_power_profile(
        "custom_gaming",
        "Custom high performance profile",
        3500,
        2100,
        55,
        45,
        "performance",
        "performance",
        "Fixed 75%",
    );

    assert_eq!(profile.name, "custom_gaming");
    assert_eq!(profile.description, "Custom high performance profile");
    assert!(!profile.is_system_default);
    assert_eq!(profile.cpu.max_frequency_mhz, Some(3500));
    assert_eq!(profile.cpu.epp.as_deref(), Some("performance"));
    assert_eq!(profile.cpu.pl1_watts, Some(55));
    assert_eq!(profile.cpu.pl2_watts, Some(45));
    assert_eq!(profile.gpu.locked_clock_mhz, Some(2100));
    assert_eq!(
        profile.thermal.platform_profile.as_deref(),
        Some("performance")
    );
    assert_eq!(profile.thermal.fan_speeds.get("0").copied(), Some(75));
}

#[test]
fn test_build_power_profile_zero_unconstrained() {
    let profile = build_power_profile("unconstrained", "No limits", 0, 0, 0, 0, "", "", "Auto");

    assert_eq!(profile.name, "unconstrained");
    assert_eq!(profile.cpu.max_frequency_mhz, None);
    assert_eq!(profile.cpu.pl1_watts, None);
    assert_eq!(profile.cpu.pl2_watts, None);
    assert_eq!(profile.cpu.epp, None);
    assert_eq!(profile.gpu.locked_clock_mhz, None);
    assert_eq!(profile.thermal.platform_profile, None);
}

#[test]
fn test_inxi_parsing() {
    let mock_inxi = r#"
System:
  Kernel: 6.8.0-45-generic arch: x86_64 bits: 64
  Desktop: GNOME v: 46.0 Distro: Ubuntu 24.04 LTS
Machine:
  Type: Laptop System: Acer product: Predator PHN16-72 v: V1.05
CPU:
  Info: 14-Core (6-mt/8-st) model: 14th Gen Intel Core i5-14500HX bits: 64
Graphics:
  Device-1: Intel Raptor Lake-S UHD Graphics driver: i915
  Device-2: NVIDIA AD107M [GeForce RTX 4050 Max-Q / Mobile] vendor: Acer model: RTX 4050 driver: nvidia
Info:
  Memory: total: 32 GiB note: est. available: 31.06 GiB
"#;

    let parsed = parse_inxi_output(mock_inxi, "");
    assert_eq!(parsed.kernel, "6.8.0-45-generic");
    assert_eq!(parsed.desktop, "GNOME v: 46.0");
    assert_eq!(parsed.distro, "Ubuntu 24.04 LTS");
    assert_eq!(parsed.model, "Predator PHN16-72");
    assert_eq!(parsed.cpu, "14th Gen Intel Core i5-14500HX");
    assert!(parsed.gpu.contains("RTX 4050"));
    assert_eq!(parsed.ram, "32 GiB");
}

#[tokio::test]
async fn test_ipc_client_bridge_mock_server() {
    let dir = tempdir().expect("tempdir");
    let socket_path = dir.path().join("mock_gui.sock");

    let listener = UnixListener::bind(&socket_path).expect("bind mock socket");

    // Spawn mock daemon server
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut server = Framed::new(stream, CapeitCodec::new());

            while let Some(Ok(ClientMessage::Request(req))) = server.next().await {
                match req.command {
                    Command::GetCapabilities => {
                        let caps = vec![
                            Capability::new(
                                CapabilityKind::CpuMaxFrequency,
                                AccessMode::ReadWrite,
                                "CPU Max",
                            ),
                            Capability::new(
                                CapabilityKind::BatteryChargeThreshold,
                                AccessMode::ReadWrite,
                                "Charge Stop",
                            ),
                            Capability::new(
                                CapabilityKind::PlatformProfile,
                                AccessMode::ReadWrite,
                                "ACPI Platform Profile",
                            ),
                        ];
                        let _ = server
                            .send(DaemonMessage::Response {
                                request_id: req.request_id,
                                result: Ok(CommandOutput::Capabilities(caps)),
                            })
                            .await;
                    }
                    Command::GetProfiles => {
                        let mut set = ProfileSet::default();
                        set.profiles.insert(
                            "gaming".to_string(),
                            PowerProfile {
                                name: "gaming".to_string(),
                                description: "Gaming mode".to_string(),
                                is_system_default: true,
                                cpu: CpuProfileConfig {
                                    max_frequency_mhz: Some(3400),
                                    governor: Some("performance".to_string()),
                                    epp: Some("performance".to_string()),
                                    turbo_enabled: Some(true),
                                    pl1_watts: Some(45),
                                    pl2_watts: Some(40),
                                    e_cores_enabled: Some(true),
                                },
                                gpu: GpuProfileConfig {
                                    locked_clock_mhz: Some(1905),
                                    power_limit_watts: None,
                                },
                                thermal: ThermalProfileConfig {
                                    platform_profile: Some("performance".to_string()),
                                    ..Default::default()
                                },
                            },
                        );
                        let _ = server
                            .send(DaemonMessage::Response {
                                request_id: req.request_id,
                                result: Ok(CommandOutput::Profiles(set)),
                            })
                            .await;
                    }
                    Command::SubscribeTelemetry { .. } => {
                        let _ = server
                            .send(DaemonMessage::Response {
                                request_id: req.request_id,
                                result: Ok(CommandOutput::Empty),
                            })
                            .await;

                        // Broadcast a test telemetry frame
                        let snapshot = TelemetrySnapshot {
                            cpu_name: "Test Intel CPU".to_string(),
                            cpu_usage_pct: 18.5,
                            cpu_package_temp_c: 54.0,
                            cpu_package_power_w: 28.3,
                            cpu_frequencies_mhz: vec![2400, 2400, 3200, 3200],
                            cpu_epp: "balance_performance".to_string(),
                            gpu_name: "NVIDIA RTX 4050".to_string(),
                            gpu_is_suspended: true,
                            ram_used_gb: 8.5,
                            ram_total_gb: 32.0,
                            ac_connected: true,
                            active_profile: "balanced".to_string(),
                            platform_profile: "balanced".to_string(),
                            battery_capacity_pct: 80,
                            battery_health_pct: 98.5,
                            battery_power_w: 0.0,
                            fan_speeds_rpm: vec![
                                ("CPU Fan".to_string(), 2100),
                                ("GPU Fan".to_string(), 0),
                            ],
                            ..Default::default()
                        };
                        let _ = server
                            .send(DaemonMessage::TelemetryBroadcast(snapshot))
                            .await;
                    }
                    _ => {}
                }
            }
        }
    });

    // Test client bridge
    let mut client = connect_daemon(&socket_path)
        .await
        .expect("connect to mock socket");

    // 1. Fetch Capabilities
    let caps = fetch_capabilities(&mut client, 1)
        .await
        .expect("fetch capabilities");
    assert_eq!(caps.len(), 3);
    assert!(caps
        .iter()
        .any(|c| c.kind == CapabilityKind::BatteryChargeThreshold));
    assert!(caps
        .iter()
        .any(|c| c.kind == CapabilityKind::PlatformProfile));

    // 2. Fetch Profiles
    let profiles = fetch_profiles(&mut client, 2)
        .await
        .expect("fetch profiles");
    assert!(profiles.profiles.contains_key("gaming"));

    // 3. Subscribe Telemetry
    subscribe_telemetry(&mut client, 3, 1000)
        .await
        .expect("subscribe telemetry");

    // 4. Receive streaming broadcast
    match client.next().await {
        Some(Ok(DaemonMessage::TelemetryBroadcast(snapshot))) => {
            assert_eq!(snapshot.cpu_name, "Test Intel CPU");
            assert!(snapshot.gpu_is_suspended);
            assert_eq!(snapshot.fan_speeds_rpm.len(), 2);
            let (cpu_fan, gpu_fan) = extract_fan_rpms(&snapshot.fan_speeds_rpm);
            assert_eq!(cpu_fan, 2100);
            assert_eq!(gpu_fan, 0);
            assert_eq!(
                calculate_average_frequency(&snapshot.cpu_frequencies_mhz),
                2800
            );
        }
        other => panic!("Expected TelemetryBroadcast frame, got {other:?}"),
    }
}

#[test]
fn test_app_window_initialization_and_properties() {
    let ui = capeit_gui::AppWindow::new().expect("initialize AppWindow");

    // Telemetry defaults & setters
    ui.set_cpu_name("AMD Ryzen 7 7840HS".into());
    assert_eq!(ui.get_cpu_name(), "AMD Ryzen 7 7840HS");

    ui.set_gpu_is_suspended(true);
    assert!(ui.get_gpu_is_suspended());

    ui.set_battery_capacity(85);
    assert_eq!(ui.get_battery_capacity(), 85);

    ui.set_battery_cycle_count(142);
    assert_eq!(ui.get_battery_cycle_count(), 142);

    // Dynamic gating flags
    ui.set_supports_cpu_power_limits(true);
    assert!(ui.get_supports_cpu_power_limits());

    ui.set_supports_cpu_epp(true);
    assert!(ui.get_supports_cpu_epp());

    ui.set_supports_gpu_power_limit(true);
    assert!(ui.get_supports_gpu_power_limit());

    // Navigation side
    ui.set_active_side(2);
    assert_eq!(ui.get_active_side(), 2);
}

#[test]
fn test_telemetry_cache_diffing_and_coalescing() {
    let mut cache = TelemetryCache::new();

    let snap1 = TelemetrySnapshot {
        cpu_name: "Intel Core i5-14500HX".to_string(),
        cpu_usage_pct: 12.0,
        cpu_package_temp_c: 48.0,
        cpu_package_power_w: 25.0,
        cpu_frequencies_mhz: vec![2400, 2400, 2400, 2400],
        cpu_epp: "balance_performance".to_string(),
        gpu_name: "NVIDIA RTX 4050".to_string(),
        gpu_is_suspended: false,
        gpu_temp_c: 42.0,
        gpu_clock_mhz: 1800,
        gpu_usage_pct: 0.0,
        gpu_power_w: 15.0,
        vram_used_mb: 512,
        vram_total_mb: 6144,
        fan_speeds_rpm: vec![("CPU Fan".to_string(), 2000), ("GPU Fan".to_string(), 1800)],
        ram_used_gb: 8.0,
        ram_total_gb: 32.0,
        uptime_secs: 120,
        ac_connected: true,
        active_profile: "balanced".to_string(),
        platform_profile: "balanced".to_string(),
        is_throttled: false,
        battery_capacity_pct: 85,
        battery_health_pct: 99.0,
        battery_power_w: 0.0,
        battery_cycle_count: 142,
        battery_charge_threshold: Some(80),
        ..Default::default()
    };

    // First snapshot: initial load, everything changed
    let diff1 = cache.diff(&snap1);
    assert!(diff1.has_changes());
    assert!(diff1.cpu_name);
    assert!(diff1.cpu_temp);
    assert!(diff1.gpu_clock);
    cache.update(&snap1);

    // Identical snapshot: no changes should be dispatched
    let snap2 = snap1.clone();
    let diff2 = cache.diff(&snap2);
    assert!(!diff2.has_changes());
    assert!(!diff2.cpu_name);
    assert!(!diff2.cpu_usage);
    assert!(!diff2.cpu_clock);
    assert!(!diff2.gpu_clock);

    // Minimal jitter below noise thresholds: no change
    let mut snap3 = snap1.clone();
    snap3.cpu_usage_pct += 0.04; // within 0.1 delta threshold
    snap3.cpu_package_power_w += 0.02; // within 0.05 threshold
    let diff3 = cache.diff(&snap3);
    assert!(!diff3.has_changes());

    // Significant update: temperature & GPU clocks changed
    let mut snap4 = snap1.clone();
    snap4.cpu_package_temp_c = 65.0;
    snap4.gpu_clock_mhz = 2100;
    snap4.battery_cycle_count = 150;
    snap4.battery_charge_threshold = Some(60);
    let diff4 = cache.diff(&snap4);
    assert!(diff4.has_changes());
    assert!(diff4.cpu_temp);
    assert!(diff4.gpu_clock);
    assert!(diff4.battery_cycle_count);
    assert!(diff4.battery_charge_threshold);
    assert!(!diff4.cpu_name);
    assert!(!diff4.ram_used);
    assert!(!diff4.ac_connected);
    cache.update(&snap4);

    // Dynamic UI apply if window can be initialized in this process/thread
    if let Ok(ui) = capeit_gui::AppWindow::new() {
        TelemetryCache::apply_diff_to_ui(&ui, &snap4, &diff4);
        assert_eq!(ui.get_cpu_temp(), 65.0);
        assert_eq!(ui.get_gpu_clock(), 2100);
        assert_eq!(ui.get_battery_cycle_count(), 150);
        assert_eq!(ui.get_battery_charge_threshold(), 60);
    }
}

#[tokio::test]
async fn test_trailing_debouncer_coalescing() {
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Command>(32);

    let debouncer = TrailingDebouncer::new(
        tx,
        DebounceTarget::CpuMaxClock,
        std::time::Duration::from_millis(50),
    );

    // Rapidly dispatch multiple slider events (as when dragging)
    for mhz in [2400, 2600, 2800, 3000, 3200] {
        debouncer.dispatch(Command::SetCpuMaxClock { mhz });
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }

    // Wait for debounce period (50ms) to settle
    tokio::time::sleep(std::time::Duration::from_millis(80)).await;

    // Only the final trailing edge (3200 MHz) should have been dispatched over channel
    let received = rx.try_recv().expect("expected one debounced command");
    match received {
        Command::SetCpuMaxClock { mhz } => assert_eq!(mhz, 3200),
        other => panic!("Unexpected command received: {other:?}"),
    }

    // Ensure no additional commands are lingering in the queue
    assert!(
        rx.try_recv().is_err(),
        "channel should be empty after trailing edge"
    );
}

#[test]
fn test_advanced_fan_curve_editor_features() {
    use capeit_gui::fan_curve::FanCurveManager;

    let mut mgr = FanCurveManager::new();

    // 1. Initial State: Balanced preset
    assert_eq!(mgr.active_preset, "balanced");
    assert_eq!(mgr.sensor_source, "cpu_package");
    assert!(mgr.validate().is_ok());
    assert_eq!(mgr.points.len(), 5);

    // 2. Piecewise linear interpolation clamping
    // Below lowest point (35°C, 25%)
    assert_eq!(mgr.interpolate_speed(20.0), 25);
    // Exact point (50°C, 40%)
    assert_eq!(mgr.interpolate_speed(50.0), 40);
    // Linear midpoint between 50°C (40%) and 65°C (60%) -> 57.5°C is halfway -> 50%
    assert_eq!(mgr.interpolate_speed(57.5), 50);
    // Above highest point (92°C, 100%)
    assert_eq!(mgr.interpolate_speed(98.0), 100);

    // 3. Sensor source assignment
    mgr.sensor_source = "gpu_core".to_string();
    assert_eq!(mgr.sensor_source, "gpu_core");
    mgr.sensor_source = "max".to_string();
    assert_eq!(mgr.sensor_source, "max");

    // 4. Add Point via numerical inputs
    let new_idx = mgr.add_point(72.0, 75).expect("valid point addition");
    assert_eq!(mgr.points.len(), 6);
    assert_eq!(mgr.points[new_idx].temp_c, 72.0);
    assert_eq!(mgr.points[new_idx].speed_pct, 75);
    assert!(mgr.validate().is_ok());

    // 5. Drag point with neighbor clamping
    // Point at index 1 is 50°C. Point 0 is 35°C, point 2 is 65°C.
    // Try dragging point 1 below point 0
    mgr.drag_point(1, 20.0, 50.0);
    assert_eq!(mgr.points[1].temp_c, 36.0); // clamped to point 0 + 1.0
    // Try dragging point 1 above point 2
    mgr.drag_point(1, 80.0, 50.0);
    assert_eq!(mgr.points[1].temp_c, 64.0); // clamped to point 2 - 1.0

    // 6. Delete point down to minimum 2 points
    while mgr.points.len() > 2 {
        mgr.delete_point(0).expect("delete point");
    }
    assert_eq!(mgr.points.len(), 2);
    // Deleting below 2 points must fail
    assert!(mgr.delete_point(0).is_err());

    // 7. Presets: Quiet, Balanced, Aggressive, Max
    mgr.select_preset("quiet").unwrap();
    assert_eq!(mgr.active_preset, "quiet");
    assert_eq!(mgr.points[0].speed_pct, 0); // Zero-RPM

    mgr.select_preset("aggressive").unwrap();
    assert_eq!(mgr.active_preset, "aggressive");
    assert_eq!(mgr.points[0].speed_pct, 40);

    mgr.select_preset("max").unwrap();
    assert_eq!(mgr.active_preset, "max");
    assert_eq!(mgr.interpolate_speed(40.0), 100);

    // 8. Custom curve naming & saving
    mgr.select_preset("balanced").unwrap();
    mgr.add_point(60.0, 50).unwrap();
    mgr.save_named_curve("My Silent RTX Curve").unwrap();
    assert!(mgr.saved_curves.contains_key("My Silent RTX Curve"));

    mgr.select_preset("max").unwrap();
    assert_eq!(mgr.interpolate_speed(30.0), 100);

    mgr.load_named_curve("My Silent RTX Curve").unwrap();
    assert_eq!(mgr.active_preset, "my silent rtx curve");
    assert!(mgr.points.iter().any(|p| p.temp_c == 60.0));

    // 9. Proto conversion
    let proto_curve = mgr.to_proto_fan_curve("2");
    assert_eq!(proto_curve.fan_id, "2");
    assert_eq!(proto_curve.sensor_source, "max");
    assert!(proto_curve.validate().is_ok());
}
