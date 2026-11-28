use serde::{Deserialize, Serialize};
use tracing::warn;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InxiData {
    pub distro: String,
    pub desktop: String,
    pub kernel: String,
    pub cpu: String,
    pub gpu: String,
    pub ram: String,
    pub model: String,
    pub raw: String,
}

impl Default for InxiData {
    fn default() -> Self {
        Self {
            distro: "Linux System".into(),
            desktop: "Unknown".into(),
            kernel: "Linux".into(),
            cpu: "Unknown CPU".into(),
            gpu: "Unknown GPU".into(),
            ram: "Unknown".into(),
            model: "Generic Laptop / System".into(),
            raw: "Hardware diagnostics awaiting generation...".into(),
        }
    }
}

/// Parses output from the `inxi -Fxz -c0` command.
pub fn parse_inxi_output(stdout: &str, stderr: &str) -> InxiData {
    let mut data = InxiData {
        raw: if stdout.trim().is_empty() {
            stderr.to_string()
        } else {
            stdout.to_string()
        },
        ..Default::default()
    };

    let mut current_section = "";

    for line in stdout.lines() {
        let trimmed = line.trim();
        if line.starts_with("System:") {
            current_section = "System";
            continue;
        }
        if line.starts_with("Machine:") {
            current_section = "Machine";
            continue;
        }
        if line.starts_with("CPU:") {
            current_section = "CPU";
            continue;
        }
        if line.starts_with("Graphics:") {
            current_section = "Graphics";
            continue;
        }
        if line.starts_with("Info:") {
            current_section = "Info";
            continue;
        }

        match current_section {
            "System" => {
                if trimmed.contains("Kernel:") {
                    data.kernel = trimmed
                        .split("Kernel:")
                        .nth(1)
                        .unwrap_or("")
                        .split("arch:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
                if trimmed.contains("Desktop:") {
                    data.desktop = trimmed
                        .split("Desktop:")
                        .nth(1)
                        .unwrap_or("")
                        .split("Distro:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
                if trimmed.contains("Distro:") {
                    data.distro = trimmed
                        .split("Distro:")
                        .nth(1)
                        .unwrap_or("")
                        .split("base:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
            }
            "Machine" => {
                if trimmed.contains("product:") {
                    data.model = trimmed
                        .split("product:")
                        .nth(1)
                        .unwrap_or("")
                        .split("v:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
            }
            "CPU" => {
                if trimmed.contains("model:") {
                    data.cpu = trimmed
                        .split("model:")
                        .nth(1)
                        .unwrap_or("")
                        .split("bits:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                }
            }
            "Graphics" => {
                if trimmed.contains("Device-") && trimmed.contains("model:") {
                    let g = trimmed
                        .split("model:")
                        .nth(1)
                        .unwrap_or("")
                        .split("vendor:")
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_string();
                    if data.gpu == "Unknown GPU" {
                        data.gpu = g;
                    } else if !data.gpu.contains(&g) {
                        data.gpu = format!("{} | {}", data.gpu, g);
                    }
                }
            }
            "Info" if trimmed.contains("Memory:") => {
                data.ram = trimmed
                    .split("total:")
                    .nth(1)
                    .unwrap_or("")
                    .split("note:")
                    .next()
                    .unwrap_or("")
                    .trim()
                    .to_string();
            }
            _ => {}
        }
    }

    data
}

/// Asynchronously runs `inxi -Fxz -c0` to gather system specifications.
pub async fn fetch_inxi_data() -> InxiData {
    match tokio::process::Command::new("inxi")
        .args(["-Fxz", "-c0"])
        .output()
        .await
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let stderr = String::from_utf8_lossy(&output.stderr);
            parse_inxi_output(&stdout, &stderr)
        }
        Err(e) => {
            warn!("Failed to execute 'inxi': {e}");
            InxiData {
                raw: format!(
                    "Notice: 'inxi' is not installed or not in PATH ({e}).\nInstall 'inxi' via your package manager for full hardware report."
                ),
                ..Default::default()
            }
        }
    }
}

/// Checks whether any conflicting power management services are running concurrently.
pub async fn check_service_conflicts() -> Vec<(String, bool)> {
    let conflicting_services = [
        "tlp.service",
        "power-profiles-daemon.service",
        "auto-cpufreq.service",
        "tuned.service",
    ];

    let checks = conflicting_services.into_iter().map(|s| async move {
        let is_active = match tokio::process::Command::new("systemctl")
            .args(["is-active", s])
            .output()
            .await
        {
            Ok(out) => String::from_utf8_lossy(&out.stdout).trim() == "active",
            Err(_) => false,
        };
        (s.to_string(), is_active)
    });

    futures::future::join_all(checks).await
}

/// Formats service conflict check results into a human-readable status message.
pub fn format_service_conflicts(conflicts: &[(String, bool)]) -> String {
    let active: Vec<&str> = conflicts
        .iter()
        .filter_map(|(name, is_active)| is_active.then_some(name.as_str()))
        .collect();

    if active.is_empty() {
        "Optimal: No conflicting background power daemons (TLP, PPD, auto-cpufreq) detected."
            .to_string()
    } else {
        format!(
            "Notice: Active conflicting service(s) detected: {}. Consider disabling them to prevent hardware policy conflicts.",
            active.join(", ")
        )
    }
}
