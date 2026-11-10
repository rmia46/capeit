use crate::telemetry::FanCurve;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// CPU operating parameters configured by a profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CpuProfileConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_frequency_mhz: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub governor: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epp: Option<String>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turbo_enabled: Option<bool>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pl1_watts: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pl2_watts: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub e_cores_enabled: Option<bool>,
}

/// GPU operating parameters configured by a profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct GpuProfileConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_clock_mhz: Option<u32>,

    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_limit_watts: Option<u32>,
}

/// Thermal and platform profile parameters configured by a profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct ThermalProfileConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub platform_profile: Option<String>,

    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub fan_curves: HashMap<String, FanCurve>,

    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub fan_speeds: HashMap<String, u8>,
}

/// A compound, synchronized hardware tuning profile.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PowerProfile {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub is_system_default: bool,
    #[serde(default)]
    pub cpu: CpuProfileConfig,
    #[serde(default)]
    pub gpu: GpuProfileConfig,
    #[serde(default)]
    pub thermal: ThermalProfileConfig,
}

impl PowerProfile {
    pub fn new(name: impl Into<String>, description: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            is_system_default: false,
            cpu: CpuProfileConfig::default(),
            gpu: GpuProfileConfig::default(),
            thermal: ThermalProfileConfig::default(),
        }
    }
}

/// Global profile repository and automated switching rules.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProfileSet {
    pub default_ac_profile: String,
    pub default_battery_profile: String,
    pub auto_switch_on_power_state: bool,
    pub profiles: HashMap<String, PowerProfile>,
}

impl Default for ProfileSet {
    fn default() -> Self {
        Self::standard_profiles()
    }
}

impl ProfileSet {
    /// Generates the five standard pre-calibrated baseline profiles for CapeIt.
    pub fn standard_profiles() -> Self {
        let mut profiles = HashMap::new();

        // 1. Powersave Profile
        profiles.insert(
            "powersave".to_string(),
            PowerProfile {
                name: "powersave".to_string(),
                description: "Maximum battery preservation and low acoustic footprint".to_string(),
                is_system_default: true,
                cpu: CpuProfileConfig {
                    max_frequency_mhz: Some(1300),
                    governor: Some("powersave".to_string()),
                    epp: Some("power".to_string()),
                    turbo_enabled: Some(false),
                    pl1_watts: Some(25),
                    pl2_watts: Some(25),
                    e_cores_enabled: Some(true),
                },
                gpu: GpuProfileConfig {
                    locked_clock_mhz: Some(210),
                    power_limit_watts: None,
                },
                thermal: ThermalProfileConfig {
                    platform_profile: Some("low-power".to_string()),
                    ..Default::default()
                },
            },
        );

        // 2. Balanced Profile
        profiles.insert(
            "balanced".to_string(),
            PowerProfile {
                name: "balanced".to_string(),
                description:
                    "Standard daily computing balance between responsiveness and efficiency"
                        .to_string(),
                is_system_default: true,
                cpu: CpuProfileConfig {
                    max_frequency_mhz: Some(2400),
                    governor: Some("powersave".to_string()),
                    epp: Some("balance_performance".to_string()),
                    turbo_enabled: Some(true),
                    pl1_watts: Some(35),
                    pl2_watts: Some(30),
                    e_cores_enabled: Some(true),
                },
                gpu: GpuProfileConfig {
                    locked_clock_mhz: None,
                    power_limit_watts: None,
                },
                thermal: ThermalProfileConfig {
                    platform_profile: Some("balanced".to_string()),
                    ..Default::default()
                },
            },
        );

        // 3. Silent Profile
        profiles.insert(
            "silent".to_string(),
            PowerProfile {
                name: "silent".to_string(),
                description: "Acoustic optimization for library and quiet environments".to_string(),
                is_system_default: true,
                cpu: CpuProfileConfig {
                    max_frequency_mhz: Some(2000),
                    governor: Some("powersave".to_string()),
                    epp: Some("balance_power".to_string()),
                    turbo_enabled: Some(false),
                    pl1_watts: Some(30),
                    pl2_watts: Some(25),
                    e_cores_enabled: Some(true),
                },
                gpu: GpuProfileConfig {
                    locked_clock_mhz: Some(1200),
                    power_limit_watts: None,
                },
                thermal: ThermalProfileConfig {
                    platform_profile: Some("quiet".to_string()),
                    ..Default::default()
                },
            },
        );

        // 4. Gaming Profile
        profiles.insert(
            "gaming".to_string(),
            PowerProfile {
                name: "gaming".to_string(),
                description:
                    "High sustained frame rates with locked GPU clock to eliminate stutter"
                        .to_string(),
                is_system_default: true,
                cpu: CpuProfileConfig {
                    max_frequency_mhz: Some(3200),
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
                    platform_profile: Some("balanced-performance".to_string()),
                    ..Default::default()
                },
            },
        );

        // 5. Performance Profile
        profiles.insert(
            "performance".to_string(),
            PowerProfile {
                name: "performance".to_string(),
                description: "Unconstrained hardware headroom with maximum cooling capability"
                    .to_string(),
                is_system_default: true,
                cpu: CpuProfileConfig {
                    max_frequency_mhz: None,
                    governor: Some("performance".to_string()),
                    epp: Some("performance".to_string()),
                    turbo_enabled: Some(true),
                    pl1_watts: None,
                    pl2_watts: None,
                    e_cores_enabled: Some(true),
                },
                gpu: GpuProfileConfig {
                    locked_clock_mhz: None,
                    power_limit_watts: None,
                },
                thermal: ThermalProfileConfig {
                    platform_profile: Some("performance".to_string()),
                    ..Default::default()
                },
            },
        );

        Self {
            default_ac_profile: "balanced".to_string(),
            default_battery_profile: "powersave".to_string(),
            auto_switch_on_power_state: true,
            profiles,
        }
    }

    /// Retrieve profile by name.
    pub fn get(&self, name: &str) -> Option<&PowerProfile> {
        self.profiles.get(name)
    }

    /// Insert or update a profile.
    pub fn insert(&mut self, profile: PowerProfile) {
        self.profiles.insert(profile.name.clone(), profile);
    }

    /// Remove a profile by name.
    pub fn remove(&mut self, name: &str) -> Option<PowerProfile> {
        self.profiles.remove(name)
    }
}
