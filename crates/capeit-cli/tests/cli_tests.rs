use std::path::PathBuf;
use std::time::Duration;
use tempfile::tempdir;
use tokio::net::UnixStream;

use capeit_cli::commands::battery::{BatteryCommand, BatteryThresholdArgs};
use capeit_cli::commands::cpu::{CpuCommand, CpuFrequencyArgs, CpuPowerArgs};
use capeit_cli::commands::gpu::{GpuClockArgs, GpuCommand, GpuPowerArgs};
use capeit_cli::commands::profile::{ProfileCommand, ProfileCreateArgs};
use capeit_cli::commands::thermal::ThermalCommand;
use capeit_cli::{execute, Cli, Commands};
use capeitd::{DaemonServer, ServerConfig};

async fn spawn_test_server(
    authorized_group: Option<String>,
) -> (
    tempfile::TempDir,
    PathBuf,
    tokio_util::sync::CancellationToken,
    tokio::task::JoinHandle<()>,
) {
    let dir = tempdir().expect("Failed to create temporary directory");
    let socket_path = dir.path().join("test_capeit.sock");

    let mut config =
        ServerConfig::new(&socket_path).with_telemetry_interval(Duration::from_millis(50));

    if let Some(group) = authorized_group {
        config = config.with_authorized_group(group);
    }

    let server = DaemonServer::new(config);
    let cancel_token = server.cancellation_token();

    let server_handle = tokio::spawn(async move {
        let _ = server.run().await;
    });

    for _ in 0..50 {
        if socket_path.exists() && UnixStream::connect(&socket_path).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    (dir, socket_path, cancel_token, server_handle)
}

fn get_current_group_name() -> String {
    let current_gid = nix::unistd::getgid();
    nix::unistd::Group::from_gid(current_gid)
        .ok()
        .flatten()
        .map(|g| g.name)
        .unwrap_or_else(|| "current_user_group".to_string())
}

#[tokio::test]
async fn test_cli_status_and_json() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // 1. capeit status (ANSI formatted)
    let cli = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Status,
    };
    let output = execute(cli).await.expect("capeit status failed");
    assert!(
        output.contains("CAPEIT HARDWARE STATUS"),
        "Output missing header: {output}"
    );
    assert!(output.contains("CPU:"), "Output missing CPU: {output}");
    assert!(output.contains("GPU:"), "Output missing GPU: {output}");

    // 2. capeit status --json
    let cli_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Status,
    };
    let output_json = execute(cli_json)
        .await
        .expect("capeit status --json failed");
    let parsed: serde_json::Value =
        serde_json::from_str(&output_json).expect("Failed to parse status JSON output");
    assert!(parsed.get("cpu_name").is_some(), "JSON missing cpu_name");
    assert!(
        parsed.get("ac_connected").is_some(),
        "JSON missing ac_connected"
    );

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_cli_capabilities_and_hardware() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // Capabilities
    let cli = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Capabilities,
    };
    let output = execute(cli).await.expect("capabilities failed");
    assert!(output.contains("Capability"));
    assert!(output.contains("Access Mode"));

    let cli_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Capabilities,
    };
    let output_json = execute(cli_json).await.expect("capabilities --json failed");
    let parsed: Vec<serde_json::Value> =
        serde_json::from_str(&output_json).expect("Parse capabilities JSON failed");
    assert!(!parsed.is_empty(), "Capabilities list should not be empty");

    // Hardware
    let cli_hw = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Hardware,
    };
    let hw_out = execute(cli_hw).await.expect("hardware failed");
    assert!(hw_out.contains("System (DMI)"));
    assert!(hw_out.contains("Processor"));

    let cli_hw_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Hardware,
    };
    let hw_json_out = execute(cli_hw_json).await.expect("hardware --json failed");
    let parsed_hw: serde_json::Value =
        serde_json::from_str(&hw_json_out).expect("Parse hardware JSON failed");
    assert!(parsed_hw.get("cpu_model").is_some());

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_cli_profile_lifecycle() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // 1. profile list
    let cli_list = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::List),
    };
    let list_out = execute(cli_list).await.expect("profile list failed");
    assert!(list_out.contains("powersave"));
    assert!(list_out.contains("balanced"));
    assert!(list_out.contains("performance"));

    // 2. profile list --json
    let cli_list_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Profile(ProfileCommand::List),
    };
    let list_json_out = execute(cli_list_json)
        .await
        .expect("profile list --json failed");
    let parsed_set: serde_json::Value =
        serde_json::from_str(&list_json_out).expect("Parse profile list JSON failed");
    assert!(parsed_set.get("profiles").is_some());

    // 3. profile apply
    let cli_apply = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::Apply {
            name: "balanced".to_string(),
        }),
    };
    let apply_out = execute(cli_apply).await.expect("profile apply failed");
    assert!(apply_out.contains("applied successfully"));

    // 4. profile apply --json
    let cli_apply_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Profile(ProfileCommand::Apply {
            name: "performance".to_string(),
        }),
    };
    let apply_json_out = execute(cli_apply_json)
        .await
        .expect("profile apply --json failed");
    let parsed_apply: serde_json::Value =
        serde_json::from_str(&apply_json_out).expect("Parse apply JSON failed");
    assert_eq!(parsed_apply["status"], "success");

    // 5. profile show
    let cli_show = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::Show {
            name: "balanced".to_string(),
        }),
    };
    let show_out = execute(cli_show).await.expect("profile show failed");
    assert!(show_out.contains("balanced"));

    // 6. profile create & delete
    let cli_create = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::Create(ProfileCreateArgs {
            name: "test_custom_profile".to_string(),
            description: "Test profile for integration test".to_string(),
            cpu_max_mhz: Some(2800),
            governor: Some("powersave".to_string()),
            epp: Some("balance_power".to_string()),
            turbo: Some("off".to_string()),
            pl1: Some(35),
            pl2: Some(45),
            e_cores: Some("on".to_string()),
            gpu_clock: Some(1500),
            gpu_power_limit: Some(60),
            platform_profile: Some("quiet".to_string()),
        })),
    };
    let create_out = execute(cli_create).await.expect("profile create failed");
    assert!(create_out.contains("saved successfully"));

    let cli_delete = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::Delete {
            name: "test_custom_profile".to_string(),
        }),
    };
    let del_out = execute(cli_delete).await.expect("profile delete failed");
    assert!(del_out.contains("deleted successfully"));

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_cli_cpu_subcommands() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // CPU status
    let cli_status = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Status),
    };
    let status_out = execute(cli_status).await.expect("cpu status failed");
    assert!(status_out.contains("Model Name"));
    assert!(status_out.contains("Package Temperature"));

    // CPU status --json
    let cli_status_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Cpu(CpuCommand::Status),
    };
    let status_json_out = execute(cli_status_json)
        .await
        .expect("cpu status --json failed");
    let parsed: serde_json::Value =
        serde_json::from_str(&status_json_out).expect("Parse cpu status JSON failed");
    assert!(parsed.get("package_power_w").is_some());

    // CPU controls
    let cli_freq = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Frequency(CpuFrequencyArgs { max: 3200 })),
    };
    let freq_out = execute(cli_freq).await.expect("cpu frequency failed");
    assert!(freq_out.contains("3200 MHz"));

    let cli_gov = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Governor {
            governor: "powersave".to_string(),
        }),
    };
    assert!(execute(cli_gov).await.is_ok());

    let cli_epp = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Epp {
            hint: "balance_performance".to_string(),
        }),
    };
    assert!(execute(cli_epp).await.is_ok());

    let cli_turbo = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Turbo {
            state: "on".to_string(),
        }),
    };
    assert!(execute(cli_turbo).await.is_ok());

    let cli_power = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Power(CpuPowerArgs { pl1: 45, pl2: 65 })),
    };
    assert!(execute(cli_power).await.is_ok());

    let cli_ecores = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::ECores {
            state: "on".to_string(),
        }),
    };
    assert!(execute(cli_ecores).await.is_ok());

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_cli_gpu_thermal_battery_subcommands() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // GPU status & controls
    let cli_gpu_stat = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Gpu(GpuCommand::Status),
    };
    assert!(execute(cli_gpu_stat).await.is_ok());

    let cli_gpu_clock_lock = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Gpu(GpuCommand::Clock(GpuClockArgs {
            lock: Some(1800),
            range: None,
            reset: false,
        })),
    };
    assert!(execute(cli_gpu_clock_lock).await.is_ok());

    let cli_gpu_clock_range = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Gpu(GpuCommand::Clock(GpuClockArgs {
            lock: None,
            range: Some(vec![800, 1905]),
            reset: false,
        })),
    };
    assert!(execute(cli_gpu_clock_range).await.is_ok());

    let cli_gpu_clock_reset = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Gpu(GpuCommand::Clock(GpuClockArgs {
            lock: None,
            range: None,
            reset: true,
        })),
    };
    assert!(execute(cli_gpu_clock_reset).await.is_ok());

    let cli_gpu_pwr = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Gpu(GpuCommand::Power(GpuPowerArgs { limit: 75 })),
    };
    assert!(execute(cli_gpu_pwr).await.is_ok());

    // Thermal
    let cli_therm_stat = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Thermal(ThermalCommand::Status),
    };
    assert!(execute(cli_therm_stat).await.is_ok());

    let cli_therm_prof = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Thermal(ThermalCommand::Profile {
            name: "balanced".to_string(),
        }),
    };
    assert!(execute(cli_therm_prof).await.is_ok());

    // Fans list
    let cli_therm_fans = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Thermal(ThermalCommand::Fans),
    };
    assert!(execute(cli_therm_fans).await.is_ok());

    // Fan Set
    let cli_fan_set = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Thermal(ThermalCommand::FanSet {
            fan: 1,
            speed: 65,
        }),
    };
    assert!(execute(cli_fan_set).await.is_ok());

    // Fan Auto
    let cli_fan_auto = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Thermal(ThermalCommand::FanAuto { fan: 1 }),
    };
    assert!(execute(cli_fan_auto).await.is_ok());

    // Battery
    let cli_bat_stat = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Battery(BatteryCommand::Status),
    };
    assert!(execute(cli_bat_stat).await.is_ok());

    let cli_bat_thresh = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Battery(BatteryCommand::Threshold(BatteryThresholdArgs {
            percent: 80,
        })),
    };
    // If supported, Ok; if unsupported by motherboard hardware, returns code 5
    let res = execute(cli_bat_thresh).await;
    match res {
        Ok(_) => {}
        Err(err) => assert_eq!(
            err.exit_code(),
            5,
            "Battery threshold error should be exit code 5 (Hardware unsupported)"
        ),
    }

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_cli_doctor() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // Doctor formatted output
    let cli_doctor = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Doctor,
    };
    let doctor_out = execute(cli_doctor).await.expect("capeit doctor failed");
    assert!(doctor_out.contains("Running CapeIt Hardware & Service Health Audit"));
    assert!(doctor_out.contains("Kernel Version"));
    assert!(doctor_out.contains("SERVICE CONFLICT CHECK"));

    // Doctor --json output
    let cli_doctor_json = Cli {
        socket_path: socket_path.clone(),
        json: true,
        command: Commands::Doctor,
    };
    let doctor_json_out = execute(cli_doctor_json)
        .await
        .expect("capeit doctor --json failed");
    let parsed: serde_json::Value =
        serde_json::from_str(&doctor_json_out).expect("Parse doctor JSON failed");
    assert!(parsed.get("kernel_version").is_some());
    assert!(parsed.get("socket").is_some());
    assert!(parsed.get("service_conflicts").is_some());

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_standardized_error_exit_codes() {
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some(get_current_group_name())).await;

    // 1. Validation Error: CPU clock below 800 MHz (Exit code 2)
    let cli_invalid_clock = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Cpu(CpuCommand::Frequency(CpuFrequencyArgs { max: 200 })),
    };
    let err = execute(cli_invalid_clock)
        .await
        .expect_err("Expected validation error");
    assert_eq!(err.exit_code(), 2, "Validation error exit code should be 2");

    // 2. Validation Error: Battery threshold 20% (< 50%) (Exit code 2)
    let cli_invalid_thresh = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Battery(BatteryCommand::Threshold(BatteryThresholdArgs {
            percent: 20,
        })),
    };
    let err = execute(cli_invalid_thresh)
        .await
        .expect_err("Expected validation error");
    assert_eq!(err.exit_code(), 2, "Validation error exit code should be 2");

    // 3. Daemon Unreachable: connecting to nonexistent socket (Exit code 4)
    let cli_unreachable = Cli {
        socket_path: PathBuf::from("/tmp/nonexistent_capeit_socket_test.sock"),
        json: false,
        command: Commands::Status,
    };
    let err = execute(cli_unreachable)
        .await
        .expect_err("Expected daemon unreachable error");
    assert_eq!(
        err.exit_code(),
        4,
        "Daemon unreachable error exit code should be 4"
    );

    cancel_token.cancel();
    let _ = server_handle.await;
}

#[tokio::test]
async fn test_permission_denied_exit_code() {
    // Spawn server with an unauthorized group name
    let (_dir, socket_path, cancel_token, server_handle) =
        spawn_test_server(Some("unauthorized_random_group_12345".to_string())).await;

    // Attempting a mutation (e.g. apply profile) with unauthorized peer identity -> Exit code 3
    let cli_mutate = Cli {
        socket_path: socket_path.clone(),
        json: false,
        command: Commands::Profile(ProfileCommand::Apply {
            name: "balanced".to_string(),
        }),
    };
    let err = execute(cli_mutate)
        .await
        .expect_err("Expected permission denied error");
    assert_eq!(
        err.exit_code(),
        3,
        "Permission denied error exit code should be 3"
    );

    cancel_token.cancel();
    let _ = server_handle.await;
}
