# CapeIt 1.0 — IPC Protocol & Wire Framing Specification

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Framing Architecture & Codec

In CapeIt v0.2.8, the IPC layer read raw byte chunks directly into a fixed 16KB stack buffer (`stream.read(&mut buf)`). This approach failed under stream fragmentation, payload coalescing, or JSON messages exceeding 16KB.

CapeIt 1.0 establishes **Length-Delimited Frame Framing** via `tokio_util::codec::LengthDelimitedCodec`:
- **Framing Structure:** Every message is preceded by a **4-byte big-endian unsigned integer** specifying the length of the JSON payload.
- **Max Frame Limit:** Fixed at **1,048,576 bytes (1 MB)**, preventing memory exhaustion attacks while allowing rich hardware telemetry and capability matrices.
- **Bi-Directional Support:** Supports both request-response RPC and pub-sub streaming subscriptions.

```
+-----------------------------------+-----------------------------------+
| 4-Byte Big-Endian Frame Length (N)|      N Bytes of UTF-8 JSON        |
+-----------------------------------+-----------------------------------+
```

---

## 2. Wire Codec Implementation (`capeit-proto`)

```rust
// crates/capeit-proto/src/codec.rs
use bytes::{Bytes, BytesMut};
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};
use crate::error::IpcError;
use crate::messages::{ClientMessage, DaemonMessage};

pub struct CapeitCodec {
    inner: LengthDelimitedCodec,
}

impl CapeitCodec {
    pub fn new() -> Self {
        let inner = LengthDelimitedCodec::builder()
            .max_frame_length(1024 * 1024) // 1 MB ceiling
            .length_field_length(4)
            .new_codec();
        Self { inner }
    }
}

impl Default for CapeitCodec {
    fn default() -> Self { Self::new() }
}

impl Encoder<DaemonMessage> for CapeitCodec {
    type Error = IpcError;

    fn encode(&mut self, item: DaemonMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let json = serde_json::to_vec(&item).map_err(IpcError::Serialization)?;
        self.inner.encode(Bytes::from(json), dst).map_err(IpcError::Io)
    }
}

impl Decoder for CapeitCodec {
    type Item = ClientMessage;
    type Error = IpcError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        match self.inner.decode(src).map_err(IpcError::Io)? {
            Some(frame) => {
                let msg = serde_json::from_slice(&frame).map_err(IpcError::Deserialization)?;
                Ok(Some(msg))
            }
            None => Ok(None),
        }
    }
}
```

---

## 3. Protocol Message Schema

### 3.1 Client Messages
```rust
// crates/capeit-proto/src/messages.rs
use serde::{Deserialize, Serialize};
use capeit_core::profile::PowerProfile;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestEnvelope {
    pub request_id: u64,
    pub command: Command,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClientMessage {
    Request(RequestEnvelope),
}
```

### 3.2 Daemon Messages
```rust
use capeit_core::provider::Capability;
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_core::profile::ProfileSet;

#[derive(Debug, Clone, Serialize, Deserialize)]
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CommandOutput {
    Empty,
    Pong,
    Capabilities(Vec<Capability>),
    Telemetry(TelemetrySnapshot),
    Profiles(ProfileSet),
    ProfileApplied { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AlertSeverity {
    Info,
    Warning,
    CriticalThrottling,
    PowerStateChanged,
}
```

---

## 4. Telemetry Snapshot Wire Model

```rust
// crates/capeit-core/src/telemetry.rs
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelemetrySnapshot {
    pub timestamp_epoch_ms: u64,
    pub uptime_secs: u64,
    pub ac_connected: bool,
    pub active_profile: String,
    pub is_throttled: bool,

    // CPU Metrics
    pub cpu_name: String,
    pub cpu_usage_pct: f32,
    pub cpu_package_temp_c: f32,
    pub cpu_package_power_w: f32,
    pub cpu_frequencies_mhz: Vec<u32>,
    pub cpu_epp: String,
    pub cpu_turbo_enabled: bool,

    // GPU Metrics
    pub gpu_name: String,
    pub gpu_is_active: bool,
    pub gpu_is_suspended: bool,
    pub gpu_temp_c: f32,
    pub gpu_clock_mhz: u32,
    pub gpu_usage_pct: f32,
    pub gpu_power_w: f32,
    pub vram_used_mb: u32,
    pub vram_total_mb: u32,

    // System Memory
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,

    // Fans & Platform
    pub platform_profile: String,
    pub fan_speeds_rpm: Vec<(String, u32)>,

    // Battery
    pub battery_capacity_pct: u8,
    pub battery_power_w: f32,
    pub battery_health_pct: f32,
}
```

---

## 5. Streaming Pub-Sub Flow

```mermaid
sequenceDiagram
    autonumber
    participant GUI as capeit-gui
    participant Daemon as capeitd
    participant Broadcast as tokio::sync::broadcast

    GUI->>Daemon: Send Request(SubscribeTelemetry { interval_ms: 1000 })
    Daemon->>GUI: Send Response(CommandOutput::Empty)
    loop Every 1000ms
        Daemon->>Daemon: Sample Telemetry Snapshot
        Daemon->>Broadcast: Emit TelemetrySnapshot
        Broadcast->>GUI: Frame(DaemonMessage::TelemetryBroadcast(snapshot))
        GUI->>GUI: Render live progress bars
    end
    GUI->>Daemon: Send Request(UnsubscribeTelemetry)
    Daemon->>GUI: Send Response(CommandOutput::Empty)
```
