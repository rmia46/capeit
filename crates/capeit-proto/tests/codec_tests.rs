use bytes::{BufMut, BytesMut};
use capeit_core::profile::ProfileSet;
use capeit_core::provider::{AccessMode, Capability, CapabilityKind};
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_proto::codec::{CapeitClientCodec, CapeitCodec, MAX_FRAME_LENGTH};
use capeit_proto::error::IpcError;
use capeit_proto::messages::{
    AlertSeverity, ClientMessage, Command, CommandOutput, DaemonMessage, RequestEnvelope,
};
use tokio_util::codec::{Decoder, Encoder};

#[test]
fn test_client_message_roundtrip() {
    let mut server_codec = CapeitCodec::new();
    let mut client_codec = CapeitClientCodec::new();

    let commands = vec![
        Command::Ping,
        Command::GetCapabilities,
        Command::GetTelemetry,
        Command::SubscribeTelemetry { interval_ms: 1000 },
        Command::UnsubscribeTelemetry,
        Command::GetProfiles,
        Command::ApplyProfile {
            name: "gaming".to_string(),
        },
        Command::SetCpuMaxClock { mhz: 3200 },
        Command::SetCpuGovernor {
            governor: "performance".to_string(),
        },
        Command::SetCpuPowerLimits {
            pl1_watts: 45,
            pl2_watts: 40,
        },
        Command::SetGpuLockedClocks {
            min_mhz: 1200,
            max_mhz: 1905,
        },
        Command::ResetGpuClocks,
        Command::SetPlatformProfile {
            profile: "performance".to_string(),
        },
        Command::SetBatteryChargeThreshold { stop_pct: 80 },
    ];

    for (idx, cmd) in commands.into_iter().enumerate() {
        let msg = ClientMessage::Request(RequestEnvelope::new(idx as u64, cmd));

        let mut buf = BytesMut::new();
        client_codec
            .encode(msg.clone(), &mut buf)
            .expect("client encode");

        // Length header must be 4 bytes
        assert!(buf.len() > 4);

        let decoded = server_codec.decode(&mut buf).expect("server decode");
        assert_eq!(decoded, Some(msg));
        assert!(buf.is_empty());
    }
}

#[test]
fn test_daemon_message_roundtrip() {
    let mut server_codec = CapeitCodec::new();
    let mut client_codec = CapeitClientCodec::new();

    let messages = vec![
        DaemonMessage::Response {
            request_id: 1,
            result: Ok(CommandOutput::Pong),
        },
        DaemonMessage::Response {
            request_id: 2,
            result: Ok(CommandOutput::Capabilities(vec![
                Capability::new(
                    CapabilityKind::CpuMaxFrequency,
                    AccessMode::ReadWrite,
                    "CPU Max Frequency",
                ),
                Capability::new(
                    CapabilityKind::PlatformProfile,
                    AccessMode::ReadWrite,
                    "ACPI Platform Profile",
                ),
            ])),
        },
        DaemonMessage::Response {
            request_id: 3,
            result: Ok(CommandOutput::Profiles(ProfileSet::standard_profiles())),
        },
        DaemonMessage::Response {
            request_id: 4,
            result: Err("Hardware actuation failed: permission denied".to_string()),
        },
        DaemonMessage::TelemetryBroadcast(TelemetrySnapshot {
            cpu_name: "Intel Core i5-14500HX".to_string(),
            cpu_usage_pct: 22.4,
            gpu_is_suspended: true,
            ..Default::default()
        }),
        DaemonMessage::SystemEventAlert {
            severity: AlertSeverity::CriticalThrottling,
            title: "Thermal Throttle Active".to_string(),
            details: "Core temperature reached 98C".to_string(),
        },
    ];

    for msg in messages {
        let mut buf = BytesMut::new();
        server_codec
            .encode(msg.clone(), &mut buf)
            .expect("server encode");

        assert!(buf.len() > 4);

        let decoded = client_codec.decode(&mut buf).expect("client decode");
        assert_eq!(decoded, Some(msg));
        assert!(buf.is_empty());
    }
}

#[test]
fn test_partial_and_fragmented_frame_decoding() {
    let mut server_codec = CapeitCodec::new();
    let msg = ClientMessage::request(
        42,
        Command::ApplyProfile {
            name: "performance".to_string(),
        },
    );

    let mut full_buf = BytesMut::new();
    server_codec
        .encode(msg.clone(), &mut full_buf)
        .expect("encode");

    let full_bytes = full_buf.to_vec();
    let mut stream_buf = BytesMut::new();

    // 1. Deliver header byte by byte (first 4 bytes)
    for &byte in &full_bytes[..4] {
        stream_buf.put_u8(byte);
        let res = server_codec
            .decode(&mut stream_buf)
            .expect("decode partial header");
        assert_eq!(res, None, "Must not decode until full frame is available");
    }

    // 2. Deliver body in fragments of 3 bytes
    for chunk in full_bytes[4..full_bytes.len() - 1].chunks(3) {
        stream_buf.extend_from_slice(chunk);
        let res = server_codec
            .decode(&mut stream_buf)
            .expect("decode partial body");
        assert_eq!(res, None, "Must not decode until entire body has arrived");
    }

    // 3. Deliver the final remaining byte
    stream_buf.put_u8(*full_bytes.last().unwrap());
    let res = server_codec
        .decode(&mut stream_buf)
        .expect("decode completed frame");
    assert_eq!(res, Some(msg));
    assert!(stream_buf.is_empty());
}

#[test]
fn test_coalesced_frames_handling() {
    let mut server_codec = CapeitCodec::new();

    let msg1 = ClientMessage::request(1, Command::Ping);
    let msg2 = ClientMessage::request(2, Command::GetCapabilities);
    let msg3 = ClientMessage::request(3, Command::SetCpuTurbo { enabled: true });

    let mut combined_buf = BytesMut::new();
    server_codec
        .encode(msg1.clone(), &mut combined_buf)
        .expect("encode 1");
    server_codec
        .encode(msg2.clone(), &mut combined_buf)
        .expect("encode 2");
    server_codec
        .encode(msg3.clone(), &mut combined_buf)
        .expect("encode 3");

    // Decoding sequence from the single buffer
    let decoded1 = server_codec.decode(&mut combined_buf).expect("decode 1");
    assert_eq!(decoded1, Some(msg1));

    let decoded2 = server_codec.decode(&mut combined_buf).expect("decode 2");
    assert_eq!(decoded2, Some(msg2));

    let decoded3 = server_codec.decode(&mut combined_buf).expect("decode 3");
    assert_eq!(decoded3, Some(msg3));

    let decoded4 = server_codec
        .decode(&mut combined_buf)
        .expect("decode empty");
    assert_eq!(decoded4, None);
    assert!(combined_buf.is_empty());
}

#[test]
fn test_max_frame_length_rejection() {
    let mut server_codec = CapeitCodec::new();
    let mut buf = BytesMut::new();

    // Fabricate a frame header that claims 1 MB + 1 byte
    let oversized_len = (MAX_FRAME_LENGTH + 1) as u32;
    buf.put_u32(oversized_len);
    // Provide a few bytes of payload
    buf.put_slice(&[0u8; 16]);

    let res = server_codec.decode(&mut buf);
    assert!(res.is_err(), "Must reject frames exceeding 1 MB limit");
    match res.unwrap_err() {
        IpcError::Io(err) => {
            assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        }
        other => panic!("Expected IpcError::Io with InvalidData, got {:?}", other),
    }
}

#[test]
fn test_malformed_json_error() {
    let mut server_codec = CapeitCodec::new();
    let mut buf = BytesMut::new();

    let corrupt_payload = b"{ not valid json syntax }";
    buf.put_u32(corrupt_payload.len() as u32);
    buf.put_slice(corrupt_payload);

    let res = server_codec.decode(&mut buf);
    assert!(res.is_err());
    match res.unwrap_err() {
        IpcError::Deserialization(_) => {}
        other => panic!("Expected IpcError::Deserialization, got {:?}", other),
    }
}
