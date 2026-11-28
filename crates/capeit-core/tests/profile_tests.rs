use capeit_core::profile::{
    CpuProfileConfig, GpuProfileConfig, PowerProfile, ProfileSet, ThermalProfileConfig,
};

#[test]
fn test_standard_profiles() {
    let set = ProfileSet::standard_profiles();

    assert_eq!(set.default_ac_profile, "balanced");
    assert_eq!(set.default_battery_profile, "powersave");
    assert!(set.auto_switch_on_power_state);

    // Verify 5 standard profiles exist
    assert!(set.get("powersave").is_some());
    assert!(set.get("balanced").is_some());
    assert!(set.get("silent").is_some());
    assert!(set.get("gaming").is_some());
    assert!(set.get("performance").is_some());

    // Check powersave settings
    let powersave = set.get("powersave").unwrap();
    assert_eq!(powersave.cpu.max_frequency_mhz, Some(1300));
    assert_eq!(powersave.cpu.epp.as_deref(), Some("power"));
    assert_eq!(powersave.cpu.pl1_watts, Some(25));
    assert_eq!(powersave.gpu.locked_clock_mhz, Some(210));
    assert_eq!(
        powersave.thermal.platform_profile.as_deref(),
        Some("low-power")
    );

    // Check gaming settings
    let gaming = set.get("gaming").unwrap();
    assert_eq!(gaming.cpu.max_frequency_mhz, Some(3200));
    assert_eq!(gaming.cpu.epp.as_deref(), Some("performance"));
    assert_eq!(gaming.gpu.locked_clock_mhz, Some(1905));
    assert_eq!(
        gaming.thermal.platform_profile.as_deref(),
        Some("balanced-performance")
    );
}

#[test]
fn test_profile_set_mutations() {
    let mut set = ProfileSet::standard_profiles();

    let custom = PowerProfile {
        name: "custom_eco".to_string(),
        description: "Custom ultra low power".to_string(),
        is_system_default: false,
        cpu: CpuProfileConfig {
            max_frequency_mhz: Some(1000),
            governor: Some("powersave".to_string()),
            epp: Some("power".to_string()),
            turbo_enabled: Some(false),
            pl1_watts: Some(15),
            pl2_watts: Some(15),
            e_cores_enabled: Some(true),
        },
        gpu: GpuProfileConfig::default(),
        thermal: ThermalProfileConfig::default(),
    };

    set.insert(custom.clone());
    assert_eq!(set.get("custom_eco"), Some(&custom));

    let removed = set.remove("custom_eco");
    assert_eq!(removed, Some(custom));
    assert!(set.get("custom_eco").is_none());
}

#[test]
fn test_profile_serialization_roundtrip() {
    let set = ProfileSet::standard_profiles();

    let json = serde_json::to_string(&set).expect("json serialize");
    let deserialized: ProfileSet = serde_json::from_str(&json).expect("json deserialize");

    assert_eq!(set, deserialized);
}
