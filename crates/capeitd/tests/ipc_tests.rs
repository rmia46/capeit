use futures::{SinkExt, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tempfile::tempdir;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use capeit_core::profile::PowerProfile;
use capeit_proto::codec::CapeitClientCodec;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};
use capeitd::{authenticate_peer, DaemonServer, ServerConfig};

/// Helper to launch an ephemeral daemon instance and return socket path and cancel token.
async fn spawn_test_server(
    telemetry_interval: Duration,
    authorized_group: Option<String>,
) -> (
    tempfile::TempDir,
    std::path::PathBuf,
    tokio_util::sync::CancellationToken,
    tokio::task::JoinHandle<()>,
) {
    let dir = tempdir().expect("Failed to create temporary directory");
    let socket_path = dir.path().join("test_capeit.sock");

    let mut config = ServerConfig::new(&socket_path).with_telemetry_interval(telemetry_interval);

    if let Some(group) = authorized_group {
        config = config.with_authorized_group(group);
    }

    let server = DaemonServer::new(config);
    let cancel_token = server.cancellation_token();

    let server_handle = tokio::spawn(async move {
        let _ = server.run().await;
    });

    // Wait until socket file is created and listening
    for _ in 0..50 {
        if socket_path.exists() && UnixStream::connect(&socket_path).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    (dir, socket_path, cancel_token, server_handle)
}

#[tokio::test]
async fn test_daemon_lifecycle_ephemeral_socket() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(100), None).await;

    assert!(
        socket_path.exists(),
        "Socket should exist when server is running"
    );

    // Connect to ensure server accepts connections
    let stream = UnixStream::connect(&socket_path).await;
    assert!(stream.is_ok(), "Client should be able to connect to server");
    drop(stream);

    // Cancel server
    cancel_token.cancel();
    let _ = server_handle.await;

    // Verify socket file was cleaned up
    assert!(
        !socket_path.exists(),
        "Socket file should be removed on server shutdown"
    );
}

#[tokio::test]
async fn test_ping_pong_and_read_queries() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(100), None).await;

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let mut client = Framed::new(stream, CapeitClientCodec::new());

    // 1. Test Ping -> Pong
    client
        .send(ClientMessage::request(1, Command::Ping))
        .await
        .expect("Failed to send Ping");

    let resp = client
        .next()
        .await
        .expect("No response received")
        .expect("Framing error");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 1,
            result: Ok(CommandOutput::Pong),
        }
    );

    // 2. Test GetCapabilities
    client
        .send(ClientMessage::request(2, Command::GetCapabilities))
        .await
        .expect("Failed to send GetCapabilities");

    let resp = client
        .next()
        .await
        .expect("No response received")
        .expect("Framing error");
    match resp {
        DaemonMessage::Response {
            request_id,
            result: Ok(CommandOutput::Capabilities(caps)),
        } => {
            assert_eq!(request_id, 2);
            assert!(!caps.is_empty(), "Capabilities should not be empty");
        }
        other => panic!("Unexpected response to GetCapabilities: {:?}", other),
    }

    // 3. Test GetTelemetry
    client
        .send(ClientMessage::request(3, Command::GetTelemetry))
        .await
        .expect("Failed to send GetTelemetry");

    let resp = client
        .next()
        .await
        .expect("No response received")
        .expect("Framing error");
    match resp {
        DaemonMessage::Response {
            request_id,
            result: Ok(CommandOutput::Telemetry(telem)),
        } => {
            assert_eq!(request_id, 3);
            assert_eq!(telem.active_profile, "balanced");
            assert!(telem.timestamp_epoch_ms > 0);
        }
        other => panic!("Unexpected response to GetTelemetry: {:?}", other),
    }

    // 4. Test GetProfiles
    client
        .send(ClientMessage::request(4, Command::GetProfiles))
        .await
        .expect("Failed to send GetProfiles");

    let resp = client
        .next()
        .await
        .expect("No response received")
        .expect("Framing error");
    match resp {
        DaemonMessage::Response {
            request_id,
            result: Ok(CommandOutput::Profiles(profiles)),
        } => {
            assert_eq!(request_id, 4);
            assert!(profiles.get("powersave").is_some());
            assert!(profiles.get("balanced").is_some());
            assert!(profiles.get("gaming").is_some());
        }
        other => panic!("Unexpected response to GetProfiles: {:?}", other),
    }

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_subscribe_telemetry_streaming() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(30), None).await;

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let mut client = Framed::new(stream, CapeitClientCodec::new());

    // Subscribe to telemetry
    client
        .send(ClientMessage::request(
            10,
            Command::SubscribeTelemetry { interval_ms: 30 },
        ))
        .await
        .expect("Failed to send SubscribeTelemetry");

    // First frame must be acknowledgement response
    let ack = client
        .next()
        .await
        .expect("No response")
        .expect("Framing error");
    assert_eq!(
        ack,
        DaemonMessage::Response {
            request_id: 10,
            result: Ok(CommandOutput::Empty),
        }
    );

    // Next frames should be streaming TelemetryBroadcast messages
    let mut received_broadcasts = 0;
    for _ in 0..3 {
        let frame = tokio::time::timeout(Duration::from_millis(500), client.next())
            .await
            .expect("Timeout waiting for telemetry broadcast")
            .expect("Stream closed prematurely")
            .expect("Codec error");

        match frame {
            DaemonMessage::TelemetryBroadcast(snapshot) => {
                assert_eq!(snapshot.active_profile, "balanced");
                assert!(snapshot.timestamp_epoch_ms > 0);
                received_broadcasts += 1;
            }
            other => panic!("Expected TelemetryBroadcast, got {:?}", other),
        }
    }
    assert_eq!(received_broadcasts, 3);

    // Unsubscribe from telemetry
    client
        .send(ClientMessage::request(11, Command::UnsubscribeTelemetry))
        .await
        .expect("Failed to send UnsubscribeTelemetry");

    let mut unsub_ack = client
        .next()
        .await
        .expect("No response")
        .expect("Framing error");
    while matches!(unsub_ack, DaemonMessage::TelemetryBroadcast(_)) {
        unsub_ack = client
            .next()
            .await
            .expect("No response")
            .expect("Framing error");
    }
    assert_eq!(
        unsub_ack,
        DaemonMessage::Response {
            request_id: 11,
            result: Ok(CommandOutput::Empty),
        }
    );

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_multi_client_concurrent_subscriptions() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(30), None).await;

    let socket_path_arc = Arc::new(socket_path);
    let mut client_handles = Vec::new();

    // Spawn 4 concurrent subscribers
    for client_id in 0..4 {
        let path = socket_path_arc.clone();
        let handle = tokio::spawn(async move {
            let stream = UnixStream::connect(&*path)
                .await
                .expect("Failed to connect");
            let mut client = Framed::new(stream, CapeitClientCodec::new());

            client
                .send(ClientMessage::request(
                    client_id,
                    Command::SubscribeTelemetry { interval_ms: 30 },
                ))
                .await
                .expect("Failed to send Subscribe");

            let ack = client.next().await.expect("No ack").expect("Codec error");
            assert!(
                matches!(ack, DaemonMessage::Response { request_id, result: Ok(CommandOutput::Empty) } if request_id == client_id)
            );

            // Receive at least 3 broadcasts
            for _ in 0..3 {
                let frame = tokio::time::timeout(Duration::from_millis(600), client.next())
                    .await
                    .expect("Timeout waiting for broadcast")
                    .expect("Closed")
                    .expect("Codec error");

                match frame {
                    DaemonMessage::TelemetryBroadcast(snapshot) => {
                        assert!(!snapshot.cpu_name.is_empty());
                    }
                    other => panic!(
                        "Client {} expected TelemetryBroadcast, got {:?}",
                        client_id, other
                    ),
                }
            }
        });
        client_handles.push(handle);
    }

    // Await all clients to finish receiving broadcasts
    for handle in client_handles {
        handle.await.expect("Client task failed");
    }

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_so_peercred_extraction_over_socket() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(100), None).await;

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let peer = authenticate_peer(&stream).expect("Failed to extract peer credentials");

    let current_pid = std::process::id() as i32;
    let current_uid = nix::unistd::getuid().as_raw();
    let current_gid = nix::unistd::getgid().as_raw();

    assert_eq!(peer.pid, current_pid);
    assert_eq!(peer.uid, current_uid);
    assert_eq!(peer.gid, current_gid);

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_tier2_authorization_and_safety_validation() {
    let current_gid = nix::unistd::getgid();
    let current_group_name = nix::unistd::Group::from_gid(current_gid)
        .ok()
        .flatten()
        .map(|g| g.name)
        .unwrap_or_else(|| "current_user_group".to_string());

    // 1. Authorized server: configured with current user's group
    let (_dir1, socket_path1, cancel1, handle1) =
        spawn_test_server(Duration::from_millis(100), Some(current_group_name.clone())).await;

    let stream1 = UnixStream::connect(&socket_path1)
        .await
        .expect("Failed to connect");
    let mut client1 = Framed::new(stream1, CapeitClientCodec::new());

    // Valid CPU clock limit (3000 MHz within [800, 6200])
    client1
        .send(ClientMessage::request(
            100,
            Command::SetCpuMaxClock { mhz: 3000 },
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 100,
            result: Ok(CommandOutput::Empty),
        }
    );

    // Invalid CPU clock limit (100 MHz below 800 MHz minimum) -> boundary validation error
    client1
        .send(ClientMessage::request(
            101,
            Command::SetCpuMaxClock { mhz: 100 },
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    match resp {
        DaemonMessage::Response {
            request_id: 101,
            result: Err(err),
        } => {
            assert!(err.contains("CPU clock validation error"));
        }
        other => panic!("Expected validation error, got {:?}", other),
    }

    // Apply valid profile
    client1
        .send(ClientMessage::request(
            102,
            Command::ApplyProfile {
                name: "gaming".to_string(),
            },
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 102,
            result: Ok(CommandOutput::ProfileApplied {
                name: "gaming".to_string()
            }),
        }
    );

    // Apply nonexistent profile
    client1
        .send(ClientMessage::request(
            103,
            Command::ApplyProfile {
                name: "nonexistent".to_string(),
            },
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    match resp {
        DaemonMessage::Response {
            request_id: 103,
            result: Err(err),
        } => {
            assert!(err.contains("not found"));
        }
        other => panic!("Expected not found error, got {:?}", other),
    }

    // Save and delete profile
    let custom_profile = PowerProfile::new("custom_test", "Custom test profile");
    client1
        .send(ClientMessage::request(
            104,
            Command::SaveProfile(custom_profile),
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 104,
            result: Ok(CommandOutput::Empty),
        }
    );

    client1
        .send(ClientMessage::request(
            105,
            Command::DeleteProfile {
                name: "custom_test".to_string(),
            },
        ))
        .await
        .expect("Send failed");
    let resp = client1.next().await.expect("No resp").expect("Codec err");
    assert_eq!(
        resp,
        DaemonMessage::Response {
            request_id: 105,
            result: Ok(CommandOutput::Empty),
        }
    );

    cancel1.cancel();
    let _ = handle1.await;

    // 2. Unauthorized server: configured with a fictitious group
    // (Only runs rejection check if test process is non-root)
    if !nix::unistd::getuid().is_root() {
        let (_dir2, socket_path2, cancel2, handle2) = spawn_test_server(
            Duration::from_millis(100),
            Some("definitely_nonexistent_group_xyz".to_string()),
        )
        .await;

        let stream2 = UnixStream::connect(&socket_path2)
            .await
            .expect("Failed to connect");
        let mut client2 = Framed::new(stream2, CapeitClientCodec::new());

        // Read command Ping is still allowed (Tier 1)
        client2
            .send(ClientMessage::request(200, Command::Ping))
            .await
            .expect("Send failed");
        let resp = client2.next().await.expect("No resp").expect("Codec err");
        assert_eq!(
            resp,
            DaemonMessage::Response {
                request_id: 200,
                result: Ok(CommandOutput::Pong),
            }
        );

        // Mutating command is denied (Tier 2)
        client2
            .send(ClientMessage::request(
                201,
                Command::SetCpuMaxClock { mhz: 3000 },
            ))
            .await
            .expect("Send failed");
        let resp = client2.next().await.expect("No resp").expect("Codec err");
        match resp {
            DaemonMessage::Response {
                request_id: 201,
                result: Err(err),
            } => {
                assert!(err.contains("Unauthorized mutation attempted"));
            }
            other => panic!("Expected unauthorized error, got {:?}", other),
        }

        cancel2.cancel();
        let _ = handle2.await;
    }
}

#[tokio::test]
async fn test_fan_commands_over_ipc() {
    use capeit_core::telemetry::{CurvePoint, FanCurve};

    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Duration::from_millis(100), None).await;

    let stream = UnixStream::connect(&socket_path)
        .await
        .expect("Failed to connect");
    let mut client = Framed::new(stream, CapeitClientCodec::new());

    // 1. GetFans query
    client
        .send(ClientMessage::request(10, Command::GetFans))
        .await
        .expect("Failed to send GetFans");

    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 10,
            result: Ok(CommandOutput::Fans(_fans)),
        } => {}
        other => panic!("Expected CommandOutput::Fans, got {other:?}"),
    }

    // 2. SetFanSpeed validation check (>100% fails)
    client
        .send(ClientMessage::request(
            11,
            Command::SetFanSpeed {
                fan_index: 1,
                speed_pct: 120,
            },
        ))
        .await
        .expect("Failed to send SetFanSpeed");

    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 11,
            result: Err(e),
        } => {
            assert!(e.contains("100"));
        }
        other => panic!("Expected error for >100% speed, got {other:?}"),
    }

    // 3. SetFanCurve valid
    let curve = FanCurve::new(
        "1",
        "cpu_package",
        vec![
            CurvePoint::new(45.0, 30),
            CurvePoint::new(75.0, 80),
        ],
        2.0,
    );
    client
        .send(ClientMessage::request(12, Command::SetFanCurve { curve }))
        .await
        .expect("Failed to send SetFanCurve");

    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 12,
            result: Ok(CommandOutput::Empty),
        } => {}
        other => panic!("Expected CommandOutput::Empty, got {other:?}"),
    }

    // 4. SetFanCurve invalid (single point < 2)
    let invalid_curve_len = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(50.0, 50)],
        2.0,
    );
    client
        .send(ClientMessage::request(13, Command::SetFanCurve { curve: invalid_curve_len }))
        .await
        .expect("Failed to send invalid SetFanCurve");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 13,
            result: Err(e),
        } => {
            assert!(e.contains("at least 2 control points"));
        }
        other => panic!("Expected error for <2 points curve, got {other:?}"),
    }

    // 5. SetFanCurve invalid (temp < 30)
    let invalid_curve_temp = FanCurve::new(
        "1",
        "gpu_core",
        vec![CurvePoint::new(20.0, 30), CurvePoint::new(70.0, 80)],
        2.0,
    );
    client
        .send(ClientMessage::request(14, Command::SetFanCurve { curve: invalid_curve_temp }))
        .await
        .expect("Failed to send invalid temp SetFanCurve");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 14,
            result: Err(e),
        } => {
            assert!(e.contains("30°C - 100°C"));
        }
        other => panic!("Expected error for <30C temp, got {other:?}"),
    }

    // 6. SetFanCurve invalid (non-increasing temperatures)
    let invalid_curve_order = FanCurve::new(
        "1",
        "max",
        vec![CurvePoint::new(50.0, 30), CurvePoint::new(45.0, 80)],
        2.0,
    );
    client
        .send(ClientMessage::request(15, Command::SetFanCurve { curve: invalid_curve_order }))
        .await
        .expect("Failed to send invalid order SetFanCurve");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 15,
            result: Err(e),
        } => {
            assert!(e.contains("strictly increasing"));
        }
        other => panic!("Expected error for non-increasing temps, got {other:?}"),
    }

    // 6b. SetFanCurve invalid (>10 points)
    let invalid_curve_max = FanCurve::new(
        "1",
        "cpu_package",
        (30..=40).map(|t| CurvePoint::new(t as f32 * 2.0, 50)).collect(),
        2.0,
    );
    client
        .send(ClientMessage::request(17, Command::SetFanCurve { curve: invalid_curve_max }))
        .await
        .expect("Failed to send >10 points SetFanCurve");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 17,
            result: Err(e),
        } => {
            assert!(e.contains("more than 10"));
        }
        other => panic!("Expected error for >10 points, got {other:?}"),
    }

    // 6c. SetFanCurve invalid (duplicate temperatures)
    let invalid_curve_dup = FanCurve::new(
        "1",
        "cpu_package",
        vec![CurvePoint::new(50.0, 30), CurvePoint::new(50.0, 80)],
        2.0,
    );
    client
        .send(ClientMessage::request(18, Command::SetFanCurve { curve: invalid_curve_dup }))
        .await
        .expect("Failed to send duplicate temp SetFanCurve");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 18,
            result: Err(e),
        } => {
            assert!(e.contains("strictly increasing"));
        }
        other => panic!("Expected error for duplicate temps, got {other:?}"),
    }

    // 7. SetFanAuto restores firmware control
    client
        .send(ClientMessage::request(16, Command::SetFanAuto { fan_index: 1 }))
        .await
        .expect("Failed to send SetFanAuto");
    let resp = client.next().await.unwrap().unwrap();
    match resp {
        DaemonMessage::Response {
            request_id: 16,
            result: Ok(CommandOutput::Empty),
        } => {}
        other => panic!("Expected CommandOutput::Empty for SetFanAuto, got {other:?}"),
    }

    cancel_token.cancel();
    let _ = server_handle.await;
}
