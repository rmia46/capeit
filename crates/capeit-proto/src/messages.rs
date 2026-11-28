use capeit_core::profile::{PowerProfile, ProfileSet};
use capeit_core::provider::Capability;
use capeit_core::telemetry::{FanCurve, FanDevice, TelemetrySnapshot};
use serde::{Deserialize, Serialize};

/// Wrapper envelope associating a unique request identifier with a client command.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequestEnvelope {
    pub request_id: u64,
    pub command: Command,
}

impl RequestEnvelope {
    pub fn new(request_id: u64, command: Command) -> Self {
        Self {
            request_id,
            command,
        }
    }
}

/// Commands submitted by unprivileged clients to the root daemon.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum Command {
    // Discovery & Monitoring
    Ping,
    GetCapabilities,
    GetTelemetry,
    SubscribeTelemetry { interval_ms: u32 },
    UnsubscribeTelemetry,

    // Profile Management
    GetProfiles,
    ApplyProfile { name: String },
    SaveProfile(PowerProfile),
    DeleteProfile { name: String },

    // Manual Hardware Overrides
    SetCpuMaxClock { mhz: u32 },
    SetCpuGovernor { governor: String },
    SetCpuEpp { epp: String },
    SetCpuTurbo { enabled: bool },
    SetCpuPowerLimits { pl1_watts: u32, pl2_watts: u32 },
    ToggleECores { enable: bool },

    SetGpuLockedClocks { min_mhz: u32, max_mhz: u32 },
    ResetGpuClocks,
    SetGpuPowerLimit { watts: u32 },

    SetPlatformProfile { profile: String },
    SetBatteryChargeThreshold { stop_pct: u8 },

    // Fan Controls
    GetFans,
    SetFanSpeed { fan_index: usize, speed_pct: u8 },
    SetFanAuto { fan_index: usize },
    SetFanCurve { curve: FanCurve },
}

/// Root framing type for messages transmitted from client to daemon.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ClientMessage {
    Request(RequestEnvelope),
}

impl ClientMessage {
    pub fn request(request_id: u64, command: Command) -> Self {
        Self::Request(RequestEnvelope::new(request_id, command))
    }
}

/// Severity classification for daemon-pushed alert events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertSeverity {
    Info,
    Warning,
    CriticalThrottling,
    PowerStateChanged,
}

/// Result payload returned upon successful command execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum CommandOutput {
    Empty,
    Pong,
    Capabilities(Vec<Capability>),
    Telemetry(TelemetrySnapshot),
    Profiles(ProfileSet),
    ProfileApplied { name: String },
    Fans(Vec<FanDevice>),
}

/// Root framing type for messages transmitted from daemon to client.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum DaemonMessage {
    Response {
        request_id: u64,
        result: Result<CommandOutput, String>,
    },
    TelemetryBroadcast(TelemetrySnapshot),
    SystemEventAlert {
        severity: AlertSeverity,
        title: String,
        details: String,
    },
}

impl DaemonMessage {
    pub fn success(request_id: u64, output: CommandOutput) -> Self {
        Self::Response {
            request_id,
            result: Ok(output),
        }
    }

    pub fn error(request_id: u64, err: impl Into<String>) -> Self {
        Self::Response {
            request_id,
            result: Err(err.into()),
        }
    }
}
