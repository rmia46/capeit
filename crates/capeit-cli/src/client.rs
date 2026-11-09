use std::path::{Path, PathBuf};
use futures::{SinkExt, StreamExt};
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use capeit_proto::codec::CapeitClientCodec;
use capeit_proto::messages::{
    ClientMessage, Command, CommandOutput, DaemonMessage,
};

use crate::error::CliError;

/// Client interface for interacting with the `capeitd` Unix Domain Socket.
#[derive(Debug, Clone)]
pub struct CapeitClient {
    socket_path: PathBuf,
}

impl CapeitClient {
    /// Constructs a client targeting the specified Unix socket path.
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    /// Access the configured socket path.
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Establishes a raw framed connection to the daemon.
    pub async fn connect(&self) -> Result<Framed<UnixStream, CapeitClientCodec>, CliError> {
        let stream = UnixStream::connect(&self.socket_path)
            .await
            .map_err(CliError::from_io_error)?;
        Ok(Framed::new(stream, CapeitClientCodec::new()))
    }

    /// Sends a one-shot request command to the daemon and awaits its response.
    pub async fn send_command(&self, command: Command) -> Result<CommandOutput, CliError> {
        let mut client = self.connect().await?;

        let request_id = 1;
        client
            .send(ClientMessage::request(request_id, command))
            .await
            .map_err(|e| CliError::General(format!("Failed to transmit request: {e}")))?;

        match client.next().await {
            Some(Ok(DaemonMessage::Response { result, .. })) => match result {
                Ok(output) => Ok(output),
                Err(err_msg) => Err(CliError::from_daemon_error(err_msg)),
            },
            Some(Ok(other)) => Err(CliError::General(format!(
                "Unexpected message from daemon: {other:?}"
            ))),
            Some(Err(e)) => Err(CliError::General(format!("IPC framing error: {e}"))),
            None => Err(CliError::DaemonUnreachable(
                "Daemon closed connection before replying".to_string(),
            )),
        }
    }

    /// Subscribes to daemon telemetry and returns the active framed stream.
    pub async fn subscribe_telemetry_stream(
        &self,
        interval_ms: u32,
    ) -> Result<Framed<UnixStream, CapeitClientCodec>, CliError> {
        let mut client = self.connect().await?;

        let request_id = 1;
        client
            .send(ClientMessage::request(
                request_id,
                Command::SubscribeTelemetry { interval_ms },
            ))
            .await
            .map_err(|e| CliError::General(format!("Failed to transmit subscription: {e}")))?;

        match client.next().await {
            Some(Ok(DaemonMessage::Response { result: Ok(_), .. })) => Ok(client),
            Some(Ok(DaemonMessage::Response { result: Err(e), .. })) => {
                Err(CliError::from_daemon_error(e))
            }
            Some(Ok(other)) => Err(CliError::General(format!(
                "Unexpected subscription response: {other:?}"
            ))),
            Some(Err(e)) => Err(CliError::General(format!("IPC framing error: {e}"))),
            None => Err(CliError::DaemonUnreachable(
                "Daemon disconnected during subscription handshake".to_string(),
            )),
        }
    }

    /// Verifies socket availability and daemon responsiveness.
    pub async fn ping(&self) -> Result<(), CliError> {
        match self.send_command(Command::Ping).await? {
            CommandOutput::Pong => Ok(()),
            other => Err(CliError::General(format!("Expected Pong, got {other:?}"))),
        }
    }
}
