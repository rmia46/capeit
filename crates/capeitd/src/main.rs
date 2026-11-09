use anyhow::Result;
use capeitd::{DaemonServer, ServerConfig, DEFAULT_SOCKET_PATH};
use tracing::info;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    info!("CapeIt Hardware Management Daemon initializing...");

    let socket_path =
        std::env::var("CAPEIT_SOCKET_PATH").unwrap_or_else(|_| DEFAULT_SOCKET_PATH.to_string());

    let config = ServerConfig::new(socket_path);
    let server = DaemonServer::new(config);

    // Trap shutdown signals (Ctrl+C / SIGTERM)
    let cancel = server.cancellation_token();
    tokio::spawn(async move {
        match tokio::signal::ctrl_c().await {
            Ok(()) => {
                info!("Shutdown signal received, initiating graceful termination...");
                cancel.cancel();
            }
            Err(err) => {
                tracing::error!("Failed to listen for shutdown signal: {err}");
            }
        }
    });

    server.run().await?;
    info!("CapeIt daemon terminated successfully.");
    Ok(())
}
