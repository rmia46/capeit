use crate::client::CapeitClient;
use crate::commands::status::format_status_snapshot;
use crate::error::CliError;
use capeit_proto::messages::DaemonMessage;
use futures::StreamExt;

pub async fn run(
    client: &CapeitClient,
    interval_ms: u32,
    count: Option<usize>,
    json: bool,
) -> Result<String, CliError> {
    let mut stream = client.subscribe_telemetry_stream(interval_ms).await?;

    let mut received = 0;

    loop {
        if let Some(target) = count {
            if received >= target {
                break;
            }
        }

        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                break;
            }
            msg = stream.next() => {
                match msg {
                    Some(Ok(DaemonMessage::TelemetryBroadcast(snapshot))) => {
                        received += 1;
                        if json {
                            println!("{}", serde_json::to_string(&snapshot)?);
                        } else {
                            // ANSI clear screen and home cursor
                            print!("\x1B[2J\x1B[1;1H");
                            println!("{}", format_status_snapshot(&snapshot));
                        }
                    }
                    Some(Ok(DaemonMessage::SystemEventAlert { severity, title, details })) => {
                        eprintln!("[ALERT {:?}] {}: {}", severity, title, details);
                    }
                    Some(Ok(_)) => {}
                    Some(Err(e)) => {
                        return Err(CliError::General(format!("IPC streaming error: {e}")));
                    }
                    None => {
                        break;
                    }
                }
            }
        }
    }

    Ok(String::new())
}
