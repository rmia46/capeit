use comfy_table::{presets::UTF8_FULL, Attribute, Cell, Color, Table};
use capeit_core::provider::AccessMode;
use capeit_proto::messages::{Command, CommandOutput};
use crate::client::CapeitClient;
use crate::error::CliError;

pub async fn run(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let output = client.send_command(Command::GetCapabilities).await?;

    let caps = match output {
        CommandOutput::Capabilities(c) => c,
        other => {
            return Err(CliError::General(format!(
                "Unexpected response for GetCapabilities: {other:?}"
            )))
        }
    };

    if json {
        return Ok(serde_json::to_string_pretty(&caps)?);
    }

    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .set_header(vec![
            Cell::new("Capability")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Access Mode")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
            Cell::new("Description")
                .add_attribute(Attribute::Bold)
                .fg(Color::Cyan),
        ]);

    for cap in caps {
        let (mode_color, mode_str) = match cap.mode {
            AccessMode::ReadWrite => (Color::Green, "Read-Write"),
            AccessMode::ReadOnly => (Color::Yellow, "Read-Only"),
        };

        table.add_row(vec![
            Cell::new(format!("{:?}", cap.kind)).add_attribute(Attribute::Bold),
            Cell::new(mode_str).fg(mode_color),
            Cell::new(&cap.description),
        ]);
    }

    Ok(table.to_string())
}
