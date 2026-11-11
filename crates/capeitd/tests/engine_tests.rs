use async_trait::async_trait;
use futures::{SinkExt, StreamExt};
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tempfile::tempdir;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ProfileSet, ThermalProfileConfig,
};
use capeit_core::provider::{
    BatteryProvider, CpuProvider, GpuProvider, HardwareProvider, ProviderDescriptor,
    ThermalProvider,
};
use capeit_core::registry::ProviderRegistry;
use capeit_core::telemetry::{
    BatteryTelemetry, FanDevice, GpuTelemetry, PlatformProfileInfo, SensorReading,
};
use capeit_proto::codec::CapeitClientCodec;
use capeit_proto::messages::{AlertSeverity, ClientMessage, Command, CommandOutput, DaemonMessage};
use capeitd::{
    parse_power_supply_uevent, DaemonServer, ProfileExecutor, ProfileStore, ServerConfig,
};

// ==========================================================================
// Mock Providers for Transactional Rollback & Engine Testing
// ==========================================================================

#[derive(Debug)]
struct MockCpu {
    pub max_freq: Mutex<Option<u32>>,
    pub governor: Mutex<Option<String>>,
    pub epp: Mutex<String>,
    pub turbo: Mutex<bool>,
    pub rapl: Mutex<Option<(u32, u32)>>,
    pub ecores: Mutex<bool>,
}

impl MockCpu {
    fn new(freq: u32, gov: &str, epp: &str) -> Self {
        Self {
            max_freq: Mutex::new(Some(freq)),
            governor: Mutex::new(Some(gov.to_string())),
            epp: Mutex::new(epp.to_string()),
            turbo: Mutex::new(true),
            rapl: Mutex::new(Some((35, 45))),
            ecores: Mutex::new(true),
        }
    }
}

#[async_trait]
impl HardwareProvider for MockCpu {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor::new("mock-cpu", "Mock CPU", vec![])
    }
    async fn probe(&self) -> HardwareResult<bool> {
        Ok(true)
    }
}

#[async_trait]
impl CpuProvider for MockCpu {
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>> {
        Ok(vec![self.max_freq.lock().unwrap().unwrap_or(2400)])
    }
    async fn set_max_frequency(&self, mhz: u32) -> HardwareResult<()> {
        *self.max_freq.lock().unwrap() = Some(mhz);
        Ok(())
    }
    async fn get_max_frequency(&self) -> HardwareResult<Option<u32>> {
        Ok(*self.max_freq.lock().unwrap())
    }
    async fn set_governor(&self, governor: &str) -> HardwareResult<()> {
        *self.governor.lock().unwrap() = Some(governor.to_string());
        Ok(())
    }
    async fn get_governor(&self) -> HardwareResult<Option<String>> {
        Ok(self.governor.lock().unwrap().clone())
    }
    async fn get_energy_performance_preference(&self) -> HardwareResult<String> {
        Ok(self.epp.lock().unwrap().clone())
    }
    async fn set_energy_performance_preference(&self, epp: &str) -> HardwareResult<()> {
        *self.epp.lock().unwrap() = epp.to_string();
        Ok(())
    }
    async fn set_turbo_enabled(&self, enabled: bool) -> HardwareResult<()> {
        *self.turbo.lock().unwrap() = enabled;
        Ok(())
    }
    async fn get_turbo_enabled(&self) -> HardwareResult<Option<bool>> {
        Ok(Some(*self.turbo.lock().unwrap()))
    }
    async fn set_power_limits_watts(&self, pl1: u32, pl2: u32) -> HardwareResult<()> {
        *self.rapl.lock().unwrap() = Some((pl1, pl2));
        Ok(())
    }
    async fn get_power_limits_watts(&self) -> HardwareResult<Option<(u32, u32)>> {
        Ok(*self.rapl.lock().unwrap())
    }
    async fn get_package_power_watts(&self) -> HardwareResult<f32> {
        Ok(25.0)
    }
    async fn set_e_cores_online(&self, enabled: bool) -> HardwareResult<()> {
        *self.ecores.lock().unwrap() = enabled;
        Ok(())
    }
    async fn get_e_cores_online(&self) -> HardwareResult<Option<bool>> {
        Ok(Some(*self.ecores.lock().unwrap()))
    }
}

#[derive(Debug)]
struct MockGpu {
    pub should_fail: bool,
    pub locked_clocks: Mutex<Option<(u32, u32)>>,
    pub reset_called: Mutex<bool>,
}

impl MockGpu {
    fn new(should_fail: bool) -> Self {
        Self {
            should_fail,
            locked_clocks: Mutex::new(None),
            reset_called: Mutex::new(false),
        }
    }
}

#[async_trait]
impl HardwareProvider for MockGpu {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor::new("mock-gpu", "Mock GPU", vec![])
    }
    async fn probe(&self) -> HardwareResult<bool> {
        Ok(true)
    }
}

#[async_trait]
impl GpuProvider for MockGpu {
    fn is_suspended(&self) -> bool {
        false
    }
    async fn get_telemetry(&self) -> HardwareResult<GpuTelemetry> {
        Ok(GpuTelemetry::default())
    }
    async fn lock_core_clocks(&self, min_mhz: u32, max_mhz: u32) -> HardwareResult<()> {
        if self.should_fail {
            return Err(HardwareError::DriverError(
                "NVML_ERROR_INVALID_ARGUMENT (Mock rejection)".into(),
            ));
        }
        *self.locked_clocks.lock().unwrap() = Some((min_mhz, max_mhz));
        Ok(())
    }
    async fn reset_clocks(&self) -> HardwareResult<()> {
        *self.reset_called.lock().unwrap() = true;
        *self.locked_clocks.lock().unwrap() = None;
        Ok(())
    }
    async fn set_power_limit_watts(&self, _watts: u32) -> HardwareResult<()> {
        Ok(())
    }
}

#[derive(Debug)]
struct MockThermal {
    pub current_profile: Mutex<String>,
    pub auto_fans: Mutex<Vec<usize>>,
}

impl MockThermal {
    fn new(profile: &str) -> Self {
        Self {
            current_profile: Mutex::new(profile.to_string()),
            auto_fans: Mutex::new(Vec::new()),
        }
    }
}

#[async_trait]
impl HardwareProvider for MockThermal {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor::new("mock-thermal", "Mock Thermal", vec![])
    }
    async fn probe(&self) -> HardwareResult<bool> {
        Ok(true)
    }
}

#[async_trait]
impl ThermalProvider for MockThermal {
    async fn get_sensor_readings(&self) -> HardwareResult<Vec<SensorReading>> {
        Ok(vec![])
    }
    async fn get_platform_profile(&self) -> HardwareResult<PlatformProfileInfo> {
        Ok(PlatformProfileInfo {
            current: self.current_profile.lock().unwrap().clone(),
            available: vec!["balanced".into(), "performance".into(), "quiet".into()],
            supported: true,
        })
    }
    async fn set_platform_profile(&self, profile: &str) -> HardwareResult<()> {
        *self.current_profile.lock().unwrap() = profile.to_string();
        Ok(())
    }
    async fn get_fan_devices(&self) -> HardwareResult<Vec<FanDevice>> {
        Ok(vec![
            FanDevice {
                index: 1,
                label: "CPU Fan".to_string(),
                current_rpm: 2500,
                is_controllable: true,
                pwm_path: None,
                pwm_enable_path: None,
                current_speed_pct: Some(80),
                mode: capeit_core::telemetry::FanMode::Fixed(80),
            },
            FanDevice {
                index: 2,
                label: "GPU Fan".to_string(),
                current_rpm: 2400,
                is_controllable: true,
                pwm_path: None,
                pwm_enable_path: None,
                current_speed_pct: Some(70),
                mode: capeit_core::telemetry::FanMode::Fixed(70),
            },
        ])
    }
    async fn set_fan_auto(&self, fan_index: usize) -> HardwareResult<()> {
        self.auto_fans.lock().unwrap().push(fan_index);
        Ok(())
    }
}

#[derive(Debug)]
struct MockBattery {
    pub ac: Mutex<bool>,
}

impl MockBattery {
    fn new(ac: bool) -> Self {
        Self { ac: Mutex::new(ac) }
    }
}

#[async_trait]
impl HardwareProvider for MockBattery {
    fn descriptor(&self) -> ProviderDescriptor {
        ProviderDescriptor::new("mock-battery", "Mock Battery", vec![])
    }
    async fn probe(&self) -> HardwareResult<bool> {
        Ok(true)
    }
}

#[async_trait]
impl BatteryProvider for MockBattery {
    async fn is_ac_connected(&self) -> HardwareResult<bool> {
        Ok(*self.ac.lock().unwrap())
    }
    async fn get_battery_telemetry(&self) -> HardwareResult<BatteryTelemetry> {
        Ok(BatteryTelemetry::default())
    }
    async fn set_charge_threshold(&self, _stop_pct: u8) -> HardwareResult<()> {
        Ok(())
    }
}

// ==========================================================================
// 1. ProfileStore Tests
// ==========================================================================

#[test]
fn test_store_load_or_create_missing() {
    let dir = tempdir().expect("tempdir");
    let file_path = dir.path().join("profiles.toml");
    let store = ProfileStore::new(&file_path);

    assert!(!file_path.exists());
    let loaded = store.load_or_create().expect("load_or_create");

    assert!(file_path.exists());
    assert_eq!(loaded.default_ac_profile, "balanced");
    assert_eq!(loaded.default_battery_profile, "powersave");
    assert!(loaded.auto_switch_on_power_state);
    assert_eq!(loaded.profiles.len(), 5);

    // Verify reloading reads identical state
    let reloaded = store.load().expect("load");
    assert_eq!(loaded, reloaded);
}

#[test]
fn test_store_atomic_save_and_reload() {
    let dir = tempdir().expect("tempdir");
    let file_path = dir.path().join("sub/dir/profiles.toml");
    let store = ProfileStore::new(&file_path);

    let mut set = ProfileSet::standard_profiles();
    set.default_ac_profile = "gaming".to_string();
    set.default_battery_profile = "silent".to_string();
    set.auto_switch_on_power_state = false;

    let custom = PowerProfile::new("custom_work", "Profile for creative work");
    set.insert(custom);

    store.save(&set).expect("save");

    let loaded = store.load().expect("load");
    assert_eq!(loaded.default_ac_profile, "gaming");
    assert_eq!(loaded.default_battery_profile, "silent");
    assert!(!loaded.auto_switch_on_power_state);
    assert!(loaded.get("custom_work").is_some());
}

// ==========================================================================
// 2. Netlink uevent parser tests
// ==========================================================================

#[test]
fn test_parse_power_supply_uevent_packets() {
    // Valid AC connect packet
    let ac_packet = b"change@/devices/LNXSYSTM:00/power_supply/ACAD\0ACTION=change\0DEVPATH=/devices/LNXSYSTM:00/power_supply/ACAD\0SUBSYSTEM=power_supply\0POWER_SUPPLY_NAME=ACAD\0POWER_SUPPLY_ONLINE=1\0";
    let event = parse_power_supply_uevent(ac_packet).expect("event expected");
    assert_eq!(event.name, "ACAD");
    assert_eq!(event.online, Some(true));

    // Valid Battery disconnect packet
    let bat_packet = b"change@/devices/LNXSYSTM:00/power_supply/ACAD\0ACTION=change\0SUBSYSTEM=power_supply\0POWER_SUPPLY_NAME=AC\0POWER_SUPPLY_ONLINE=0\0";
    let event = parse_power_supply_uevent(bat_packet).expect("event expected");
    assert_eq!(event.name, "AC");
    assert_eq!(event.online, Some(false));

    // Non-power subsystem packet should return None
    let block_packet =
        b"add@/devices/pci0000:00/block/sda\0ACTION=add\0SUBSYSTEM=block\0DEVNAME=sda\0";
    assert!(parse_power_supply_uevent(block_packet).is_none());
}

// ==========================================================================
// 3. Transactional Rollback Tests
// ==========================================================================

#[tokio::test]
async fn test_transactional_rollback_on_gpu_failure() {
    let mock_cpu = Arc::new(MockCpu::new(2400, "powersave", "balance_performance"));
    let mock_gpu = Arc::new(MockGpu::new(true)); // Gpu fails on clock lock!
    let mock_thermal = Arc::new(MockThermal::new("balanced"));

    let registry = Arc::new(ProviderRegistry {
        cpu: Some(mock_cpu.clone()),
        gpu: Some(mock_gpu.clone()),
        thermal: Some(mock_thermal.clone()),
        battery: None,
    });

    let executor = ProfileExecutor::new(registry);

    // Profile specifying changes across CPU, thermal, and GPU
    let profile = PowerProfile {
        name: "test_gaming".to_string(),
        description: "Gaming test".to_string(),
        is_system_default: false,
        cpu: CpuProfileConfig {
            max_frequency_mhz: Some(3800),
            governor: Some("performance".to_string()),
            epp: Some("performance".to_string()),
            turbo_enabled: Some(true),
            pl1_watts: Some(55),
            pl2_watts: Some(65),
            e_cores_enabled: Some(true),
        },
        gpu: GpuProfileConfig {
            locked_clock_mhz: Some(1950), // Will fail!
            power_limit_watts: None,
        },
        thermal: ThermalProfileConfig {
            platform_profile: Some("performance".to_string()),
            ..Default::default()
        },
    };

    let result = executor.apply_profile_transactional(&profile).await;
    assert!(
        result.is_err(),
        "Expected transaction to fail due to GPU clock lock rejection"
    );

    // Verify CPU governor was reverted
    assert_eq!(
        mock_cpu.governor.lock().unwrap().as_deref(),
        Some("powersave"),
        "CPU governor should be rolled back to powersave"
    );

    // Verify CPU max frequency was reverted
    assert_eq!(
        *mock_cpu.max_freq.lock().unwrap(),
        Some(2400),
        "CPU max frequency should be rolled back to 2400 MHz"
    );

    // Verify CPU EPP was reverted
    assert_eq!(
        *mock_cpu.epp.lock().unwrap(),
        "balance_performance",
        "CPU EPP should be rolled back to balance_performance"
    );

    // Verify Thermal platform profile was reverted
    assert_eq!(
        *mock_thermal.current_profile.lock().unwrap(),
        "balanced",
        "Thermal platform profile should be rolled back to balanced"
    );
}

#[tokio::test]
async fn test_transaction_commits_when_all_succeed() {
    let mock_cpu = Arc::new(MockCpu::new(2400, "powersave", "balance_performance"));
    let mock_gpu = Arc::new(MockGpu::new(false)); // GPU succeeds
    let mock_thermal = Arc::new(MockThermal::new("balanced"));

    let registry = Arc::new(ProviderRegistry {
        cpu: Some(mock_cpu.clone()),
        gpu: Some(mock_gpu.clone()),
        thermal: Some(mock_thermal.clone()),
        battery: None,
    });

    let executor = ProfileExecutor::new(registry);

    let profile = PowerProfile {
        name: "test_commit".to_string(),
        description: "Commit test".to_string(),
        is_system_default: false,
        cpu: CpuProfileConfig {
            max_frequency_mhz: Some(3200),
            governor: Some("performance".to_string()),
            epp: Some("performance".to_string()),
            turbo_enabled: Some(true),
            pl1_watts: Some(45),
            pl2_watts: Some(50),
            e_cores_enabled: Some(true),
        },
        gpu: GpuProfileConfig {
            locked_clock_mhz: Some(1800),
            power_limit_watts: None,
        },
        thermal: ThermalProfileConfig {
            platform_profile: Some("performance".to_string()),
            ..Default::default()
        },
    };

    let result = executor.apply_profile_transactional(&profile).await;
    assert!(result.is_ok(), "Expected transaction to commit cleanly");

    // Verify new settings persist
    assert_eq!(
        mock_cpu.governor.lock().unwrap().as_deref(),
        Some("performance")
    );
    assert_eq!(*mock_cpu.max_freq.lock().unwrap(), Some(3200));
    assert_eq!(*mock_cpu.epp.lock().unwrap(), "performance");
    assert_eq!(*mock_thermal.current_profile.lock().unwrap(), "performance");
    assert_eq!(*mock_gpu.locked_clocks.lock().unwrap(), Some((1800, 1800)));
    // Fans should be automatically restored to auto when profile has no fan overrides
    assert_eq!(*mock_thermal.auto_fans.lock().unwrap(), vec![1, 2]);
}

// ==========================================================================
// 4. Boot Profile Enforcement Test
// ==========================================================================

#[tokio::test]
async fn test_boot_profile_enforcement_ac_vs_battery() {
    let dir = tempdir().expect("tempdir");
    let socket_path = dir.path().join("boot_test.sock");
    let profiles_path = dir.path().join("profiles.toml");

    let mock_cpu = Arc::new(MockCpu::new(2400, "powersave", "balance_performance"));
    let mock_battery = Arc::new(MockBattery::new(false)); // On battery!

    let registry = Arc::new(ProviderRegistry {
        cpu: Some(mock_cpu.clone()),
        gpu: None,
        thermal: None,
        battery: Some(mock_battery.clone()),
    });

    let config = ServerConfig::new(&socket_path)
        .with_profiles_path(&profiles_path)
        .with_registry(registry)
        .with_telemetry_interval(Duration::from_millis(100));

    let server = DaemonServer::new(config);
    let cancel = server.cancellation_token();

    let server_handle = tokio::spawn(async move {
        let _ = server.run().await;
    });

    // Wait until socket is ready
    for _ in 0..50 {
        if socket_path.exists() && UnixStream::connect(&socket_path).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let mut client = Framed::new(stream, CapeitClientCodec::new());

    // Query telemetry to check active profile
    client
        .send(ClientMessage::request(1, Command::GetTelemetry))
        .await
        .expect("Send");
    let resp = client.next().await.expect("Resp").expect("Codec");

    match resp {
        DaemonMessage::Response {
            request_id,
            result: Ok(CommandOutput::Telemetry(telem)),
        } => {
            assert_eq!(request_id, 1);
            // On battery power, boot profile enforcement should have chosen "powersave"
            assert_eq!(
                telem.active_profile, "powersave",
                "Boot profile enforcement should apply default_battery_profile ('powersave')"
            );
            assert!(!telem.ac_connected);
        }
        other => panic!("Unexpected response: {:?}", other),
    }

    cancel.cancel();
    let _ = server_handle.await;
}

// ==========================================================================
// 5. Ephemeral Socket Profile Ops & Real-Time Power Alerts
// ==========================================================================

#[tokio::test]
async fn test_ephemeral_socket_profile_ops_and_power_notifications() {
    let dir = tempdir().expect("tempdir");
    let socket_path = dir.path().join("power_test.sock");
    let profiles_path = dir.path().join("profiles.toml");

    let mock_cpu = Arc::new(MockCpu::new(2400, "powersave", "balance_performance"));
    let mock_battery = Arc::new(MockBattery::new(true)); // AC connected initially

    let registry = Arc::new(ProviderRegistry {
        cpu: Some(mock_cpu.clone()),
        gpu: None,
        thermal: None,
        battery: Some(mock_battery.clone()),
    });

    let current_gid = nix::unistd::getgid();
    let current_group_name = nix::unistd::Group::from_gid(current_gid)
        .ok()
        .flatten()
        .map(|g| g.name)
        .unwrap_or_else(|| "current_user_group".to_string());

    let config = ServerConfig::new(&socket_path)
        .with_profiles_path(&profiles_path)
        .with_registry(registry)
        .with_authorized_group(current_group_name)
        .with_telemetry_interval(Duration::from_millis(50));

    let server = DaemonServer::new(config);
    let state = server.state();
    let cancel = server.cancellation_token();

    let server_handle = tokio::spawn(async move {
        let _ = server.run().await;
    });

    // Wait until socket is ready
    for _ in 0..50 {
        if socket_path.exists() && UnixStream::connect(&socket_path).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let mut client = Framed::new(stream, CapeitClientCodec::new());

    // 1. GetProfiles
    client
        .send(ClientMessage::request(10, Command::GetProfiles))
        .await
        .expect("Send");
    let resp = client.next().await.expect("Resp").expect("Codec");
    match resp {
        DaemonMessage::Response {
            request_id,
            result: Ok(CommandOutput::Profiles(p)),
        } => {
            assert_eq!(request_id, 10);
            assert!(p.get("balanced").is_some());
            assert!(p.get("powersave").is_some());
        }
        other => panic!("Unexpected GetProfiles response: {:?}", other),
    }

    // 2. SaveProfile
    let mut custom = PowerProfile::new("workstation", "High productivity profile");
    custom.cpu.max_frequency_mhz = Some(3500);
    client
        .send(ClientMessage::request(11, Command::SaveProfile(custom)))
        .await
        .expect("Send");
    let resp = client.next().await.expect("Resp").expect("Codec");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 11,
            result: Ok(CommandOutput::Empty),
        }
    );

    // Verify it was saved to persistent store on disk
    let store = ProfileStore::new(&profiles_path);
    let reloaded = store.load().expect("load from disk");
    assert!(
        reloaded.get("workstation").is_some(),
        "Custom profile should be persisted on disk"
    );

    // 3. ApplyProfile ("workstation")
    client
        .send(ClientMessage::request(
            12,
            Command::ApplyProfile {
                name: "workstation".to_string(),
            },
        ))
        .await
        .expect("Send");
    let resp = client.next().await.expect("Resp").expect("Codec");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 12,
            result: Ok(CommandOutput::ProfileApplied {
                name: "workstation".to_string()
            }),
        }
    );
    assert_eq!(*state.active_profile.read().await, "workstation");

    // 4. Test Automated Power State Transition & Alert Broadcast
    // Wait until power_notifier is registered
    let mut notifier_opt = None;
    for _ in 0..20 {
        if let Some(n) = state.power_notifier.read().await.clone() {
            notifier_opt = Some(n);
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let notifier = notifier_opt.expect("Notifier should be initialized");

    // Update mock battery to false (discharging) and trigger notification
    *mock_battery.ac.lock().unwrap() = false;
    notifier.notify_online(false).await;

    // Client should receive SystemEventAlert over the socket
    let alert_frame = tokio::time::timeout(Duration::from_millis(800), client.next())
        .await
        .expect("Timeout waiting for power state alert")
        .expect("Stream closed")
        .expect("Codec error");

    match alert_frame {
        DaemonMessage::SystemEventAlert {
            severity,
            title,
            details: _,
        } => {
            assert_eq!(severity, AlertSeverity::PowerStateChanged);
            assert!(title.contains("Battery"));
        }
        other => panic!("Expected SystemEventAlert, got {:?}", other),
    }

    // Verify active profile was automatically switched to default_battery_profile ("powersave")
    assert_eq!(
        *state.active_profile.read().await,
        "powersave",
        "Auto-switching should apply powersave profile on battery"
    );

    // Re-plug AC: trigger notification online=true
    *mock_battery.ac.lock().unwrap() = true;
    notifier.notify_online(true).await;

    let alert_frame2 = tokio::time::timeout(Duration::from_millis(800), client.next())
        .await
        .expect("Timeout waiting for AC connect alert")
        .expect("Stream closed")
        .expect("Codec error");

    match alert_frame2 {
        DaemonMessage::SystemEventAlert {
            severity,
            title,
            details: _,
        } => {
            assert_eq!(severity, AlertSeverity::PowerStateChanged);
            assert!(title.contains("AC"));
        }
        other => panic!("Expected SystemEventAlert, got {:?}", other),
    }

    // Verify active profile was automatically switched back to default_ac_profile ("balanced")
    assert_eq!(
        *state.active_profile.read().await,
        "balanced",
        "Auto-switching should restore balanced profile on AC"
    );

    cancel.cancel();
    let _ = server_handle.await;
}
