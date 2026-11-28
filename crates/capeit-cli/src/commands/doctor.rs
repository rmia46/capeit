use nix::unistd::{Gid, Group, Uid, User};
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::Command as StdCommand;

use crate::client::CapeitClient;
use crate::error::CliError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorReport {
    pub kernel_version: String,
    pub socket: SocketAudit,
    pub sysfs: SysfsAudit,
    pub nvidia: NvidiaAudit,
    pub service_conflicts: Vec<ServiceConflict>,
    pub all_critical_passed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocketAudit {
    pub path: String,
    pub exists: bool,
    pub permissions: String,
    pub owner: String,
    pub group: String,
    pub daemon_responsive: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SysfsAudit {
    pub cpufreq_available: bool,
    pub cpufreq_path: String,
    pub rapl_available: bool,
    pub platform_profile_available: bool,
    pub platform_profile_current: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NvidiaAudit {
    pub driver_available: bool,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceConflict {
    pub service_name: String,
    pub active: bool,
    pub warning: bool,
    pub risk: String,
    pub recommendation: String,
}

fn check_service_active(service: &str) -> bool {
    let output = StdCommand::new("systemctl")
        .args(["is-active", service])
        .output();

    match output {
        Ok(out) => {
            let status = String::from_utf8_lossy(&out.stdout).trim().to_string();
            status == "active"
        }
        Err(_) => false,
    }
}

fn get_kernel_version() -> String {
    if let Ok(ver) = fs::read_to_string("/proc/sys/kernel/osrelease") {
        let trimmed = ver.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }

    if let Ok(output) = StdCommand::new("uname").arg("-r").output() {
        let ver = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !ver.is_empty() {
            return ver;
        }
    }

    "Unknown".to_string()
}

pub async fn run(client: &CapeitClient, json: bool) -> Result<String, CliError> {
    let kernel_version = get_kernel_version();
    let socket_path = client.socket_path();

    // 1. Audit Socket
    let socket_exists = socket_path.exists();
    let (permissions, owner, group) = if socket_exists {
        if let Ok(meta) = fs::metadata(socket_path) {
            let mode = format!("0{:03o}", meta.mode() & 0o777);
            let owner_name = User::from_uid(Uid::from_raw(meta.uid()))
                .ok()
                .flatten()
                .map(|u| u.name)
                .unwrap_or_else(|| meta.uid().to_string());
            let group_name = Group::from_gid(Gid::from_raw(meta.gid()))
                .ok()
                .flatten()
                .map(|g| g.name)
                .unwrap_or_else(|| meta.gid().to_string());
            (mode, owner_name, group_name)
        } else {
            (
                "Unknown".to_string(),
                "Unknown".to_string(),
                "Unknown".to_string(),
            )
        }
    } else {
        ("N/A".to_string(), "N/A".to_string(), "N/A".to_string())
    };

    let daemon_responsive = client.ping().await.is_ok();
    let socket_msg = if socket_exists && daemon_responsive {
        format!("Mode {permissions} {owner}:{group}")
    } else if socket_exists {
        format!("Socket exists ({permissions}) but daemon is unresponsive")
    } else {
        "Socket file does not exist (capeitd stopped)".to_string()
    };

    let socket_audit = SocketAudit {
        path: socket_path.to_string_lossy().to_string(),
        exists: socket_exists,
        permissions,
        owner,
        group,
        daemon_responsive,
        message: socket_msg,
    };

    // 2. Audit Sysfs
    let cpufreq_p0 = Path::new("/sys/devices/system/cpu/cpufreq/policy0");
    let cpufreq_c0 = Path::new("/sys/devices/system/cpu/cpu0/cpufreq");
    let (cpufreq_available, cpufreq_path) = if cpufreq_p0.exists() {
        (true, "/sys/devices/system/cpu/cpufreq/policy*".to_string())
    } else if cpufreq_c0.exists() {
        (true, "/sys/devices/system/cpu/cpu*/cpufreq".to_string())
    } else {
        (false, "Not detected".to_string())
    };

    let rapl_path = Path::new("/sys/class/powercap/intel-rapl");
    let rapl_available = rapl_path.exists();

    let platform_path = Path::new("/sys/firmware/acpi/platform_profile");
    let platform_profile_available = platform_path.exists();
    let platform_profile_current = if platform_profile_available {
        fs::read_to_string(platform_path)
            .ok()
            .map(|s| s.trim().to_string())
    } else {
        None
    };

    let sysfs_audit = SysfsAudit {
        cpufreq_available,
        cpufreq_path,
        rapl_available,
        platform_profile_available,
        platform_profile_current,
    };

    // 3. Audit NVIDIA Driver
    let nvidia_path = Path::new("/proc/driver/nvidia/version");
    let nvidia_available = nvidia_path.exists() || Path::new("/dev/nvidiactl").exists();
    let nvidia_version = if nvidia_path.exists() {
        fs::read_to_string(nvidia_path).ok().and_then(|content| {
            // Find version number pattern e.g. " 620.70.06 "
            for token in content.split_whitespace() {
                if token.contains('.') && token.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                    return Some(token.to_string());
                }
            }
            None
        })
    } else {
        None
    };

    let nvidia_audit = NvidiaAudit {
        driver_available: nvidia_available,
        version: nvidia_version,
    };

    // 4. Audit Conflicting Services
    let conflicts = vec![
        (
            "power-profiles-daemon.service",
            "May overwrite platform_profile changes made by CapeIt.",
            "Run 'sudo systemctl mask power-profiles-daemon' or enable CapeIt Hybrid Mode.",
        ),
        (
            "tlp.service",
            "Aggressive governor, EPP, and power management overrides.",
            "Run 'sudo systemctl disable --now tlp' to avoid CPU clock oscillation.",
        ),
        (
            "auto-cpufreq.service",
            "Dynamically changes CPU governors and frequencies in conflict with CapeIt profiles.",
            "Run 'sudo systemctl disable --now auto-cpufreq'.",
        ),
    ];

    let mut service_conflicts = Vec::new();
    for (service, risk, rec) in conflicts {
        let active = check_service_active(service);
        service_conflicts.push(ServiceConflict {
            service_name: service.to_string(),
            active,
            warning: active,
            risk: risk.to_string(),
            recommendation: rec.to_string(),
        });
    }

    let all_critical_passed = socket_audit.daemon_responsive && sysfs_audit.cpufreq_available;

    let report = DoctorReport {
        kernel_version,
        socket: socket_audit,
        sysfs: sysfs_audit,
        nvidia: nvidia_audit,
        service_conflicts,
        all_critical_passed,
    };

    if json {
        return Ok(serde_json::to_string_pretty(&report)?);
    }

    // ANSI human-readable formatting
    let mut out = String::new();
    out.push_str("Running CapeIt Hardware & Service Health Audit...\n\n");

    out.push_str(&format!(
        "[✓] Kernel Version: {} (Supported)\n",
        report.kernel_version
    ));

    if report.socket.daemon_responsive {
        out.push_str(&format!(
            "[✓] Socket Path: {} ({})\n",
            report.socket.path, report.socket.message
        ));
    } else if report.socket.exists {
        out.push_str(&format!(
            "[!] Socket Path: {} ({})\n",
            report.socket.path, report.socket.message
        ));
    } else {
        out.push_str(&format!(
            "[✗] Socket Path: {} ({})\n",
            report.socket.path, report.socket.message
        ));
    }

    if report.sysfs.cpufreq_available {
        out.push_str(&format!(
            "[✓] Linux cpufreq Interface: {} (Available)\n",
            report.sysfs.cpufreq_path
        ));
    } else {
        out.push_str("[✗] Linux cpufreq Interface: Not detected\n");
    }

    if report.sysfs.rapl_available {
        out.push_str("[✓] Linux RAPL Interface: /sys/class/powercap/intel-rapl (Available)\n");
    } else {
        out.push_str("[!] Linux RAPL Interface: /sys/class/powercap/intel-rapl (Unavailable or unsupported CPU)\n");
    }

    if report.sysfs.platform_profile_available {
        let mode = report
            .sysfs
            .platform_profile_current
            .as_deref()
            .unwrap_or("unknown");
        out.push_str(&format!(
            "[✓] ACPI Platform Profile: /sys/firmware/acpi/platform_profile (Available, active mode: {mode})\n"
        ));
    } else {
        out.push_str("[!] ACPI Platform Profile: Not supported by motherboard firmware\n");
    }

    if report.nvidia.driver_available {
        let ver = report.nvidia.version.as_deref().unwrap_or("Detected");
        out.push_str(&format!(
            "[✓] NVIDIA Driver & NVML: Available (Driver {ver})\n"
        ));
    } else {
        out.push_str("[✓] NVIDIA Driver: None detected (Using Integrated/AMD GPU)\n");
    }

    out.push_str("\nSERVICE CONFLICT CHECK:\n");
    for sc in &report.service_conflicts {
        if sc.active {
            out.push_str(&format!(
                "[!] Warning: '{}' is currently ACTIVE.\n    Risk: {}\n    Recommendation: {}\n",
                sc.service_name, sc.risk, sc.recommendation
            ));
        } else {
            out.push_str(&format!(
                "[✓] {}: Disabled (No conflict)\n",
                sc.service_name
            ));
        }
    }

    out.push('\n');
    if report.all_critical_passed {
        out.push_str("All critical hardware checks passed.\n");
    } else {
        out.push_str("Some critical checks did not pass. Ensure capeitd is running.\n");
    }

    Ok(out.trim_end().to_string())
}
