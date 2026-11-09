use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use std::path::{Path, PathBuf};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use capeit_core::profile::ProfileSet;
use capeit_core::provider::Capability;
use capeit_proto::codec::CapeitClientCodec;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};

pub const DEFAULT_SOCKET_PATH: &str = "/run/capeit/capeit.sock";

/// Resolves the socket path, respecting `CAPEIT_SOCKET_PATH` if configured in the environment.
pub fn get_socket_path() -> PathBuf {
    std::env::var("CAPEIT_SOCKET_PATH")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(DEFAULT_SOCKET_PATH))
}

/// Connects to the daemon socket and returns a length-delimited framed stream.
pub async fn connect_daemon(socket_path: &Path) -> Result<Framed<UnixStream, CapeitClientCodec>> {
    let stream = UnixStream::connect(socket_path).await.with_context(|| {
        format!(
            "Failed to connect to daemon socket at {}",
            socket_path.display()
        )
    })?;
    Ok(Framed::new(stream, CapeitClientCodec::new()))
}

/// Fetches hardware capabilities from the daemon over an existing framed connection.
pub async fn fetch_capabilities(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
) -> Result<Vec<Capability>> {
    client
        .send(ClientMessage::request(req_id, Command::GetCapabilities))
        .await
        .context("Failed to send GetCapabilities request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response {
            result: Ok(CommandOutput::Capabilities(caps)),
            ..
        })) => Ok(caps),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Daemon error: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to GetCapabilities: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while awaiting capabilities"),
    }
}

/// Fetches profile set from the daemon over an existing framed connection.
pub async fn fetch_profiles(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
) -> Result<ProfileSet> {
    client
        .send(ClientMessage::request(req_id, Command::GetProfiles))
        .await
        .context("Failed to send GetProfiles request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response {
            result: Ok(CommandOutput::Profiles(profiles)),
            ..
        })) => Ok(profiles),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Daemon error: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to GetProfiles: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while awaiting profiles"),
    }
}

/// Sends `SubscribeTelemetry` command to start receiving streaming snapshots.
pub async fn subscribe_telemetry(
    client: &mut Framed<UnixStream, CapeitClientCodec>,
    req_id: u64,
    interval_ms: u32,
) -> Result<()> {
    client
        .send(ClientMessage::request(
            req_id,
            Command::SubscribeTelemetry { interval_ms },
        ))
        .await
        .context("Failed to send SubscribeTelemetry request")?;

    match client.next().await {
        Some(Ok(DaemonMessage::Response { result: Ok(_), .. })) => Ok(()),
        Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
            anyhow::bail!("Subscription rejected: {e}")
        }
        Some(Ok(other)) => anyhow::bail!("Unexpected response to subscription: {other:?}"),
        Some(Err(e)) => anyhow::bail!("IPC framing error: {e}"),
        None => anyhow::bail!("Daemon disconnected while subscribing to telemetry"),
    }
}
