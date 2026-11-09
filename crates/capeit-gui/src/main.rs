use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use capeit_core::profile::ProfileSet;
use capeit_core::provider::CapabilityKind;
use capeit_core::telemetry::TelemetrySnapshot;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};

use capeit_gui::bridge::{
    connect_daemon, fetch_capabilities, fetch_profiles, get_socket_path, subscribe_telemetry,
};
use capeit_gui::conversion::{
    build_power_profile, calculate_average_frequency, extract_fan_rpms, format_uptime,
};
use capeit_gui::sys_info::{check_service_conflicts, fetch_inxi_data};
use capeit_gui::{AppWindow, PowerProfileUI};

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "capeit_gui=info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .init();

    info!("Starting CapeIt GUI client");

    let ui = AppWindow::new().context("Failed to initialize Slint AppWindow")?;
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<Command>(64);

    setup_callbacks(&ui, cmd_tx.clone());

    let socket_path = get_socket_path();
    let net_ui_handle = ui.as_weak();

    // 1. Daemon IPC Connection & Streaming Task
    tokio::spawn(async move {
        loop {
            // Signal disconnected state to UI
            let h = net_ui_handle.clone();
            let path_str = socket_path.display().to_string();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = h.upgrade() {
                    ui.set_is_connected(false);
                    ui.set_connection_status(
                        format!("Connecting to Daemon ({path_str})...").into(),
                    );
                }
            });

            match connect_daemon(&socket_path).await {
                Ok(mut client) => {
                    info!("Connected to daemon socket at {}", socket_path.display());
                    let mut req_id = 1u64;

                    // Fetch Capabilities
                    match fetch_capabilities(&mut client, req_id).await {
                        Ok(caps) => {
                            let has_charge = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::BatteryChargeThreshold);
                            let has_ecores = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::CpuCoreOnlineOffline);
                            let has_platform = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::PlatformProfile);
                            let has_gpu = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::GpuCoreClockLock);
                            let has_power = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::CpuPackagePowerPl1);
                            let has_epp = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::CpuEnergyPerformancePreference);
                            let has_gpu_pwr = caps
                                .iter()
                                .any(|c| c.kind == CapabilityKind::GpuPowerLimit);

                            let h = net_ui_handle.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = h.upgrade() {
                                    ui.set_supports_charge_control(has_charge);
                                    ui.set_supports_e_cores(has_ecores);
                                    ui.set_supports_platform_profile(has_platform);
                                    ui.set_supports_gpu_clock(has_gpu);
                                    ui.set_supports_cpu_power_limits(has_power);
                                    ui.set_supports_cpu_epp(has_epp);
                                    ui.set_supports_gpu_power_limit(has_gpu_pwr);
                                }
                            });
                        }
                        Err(e) => {
                            warn!("Failed to retrieve capabilities from daemon: {e}");
                        }
                    }

                    // Fetch Profiles
                    req_id += 1;
                    match fetch_profiles(&mut client, req_id).await {
                        Ok(profile_set) => {
                            let h = net_ui_handle.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = h.upgrade() {
                                    populate_profiles(&ui, &profile_set);
                                }
                            });
                        }
                        Err(e) => {
                            warn!("Failed to retrieve profiles from daemon: {e}");
                        }
                    }

                    // Subscribe to Telemetry Stream
                    req_id += 1;
                    match subscribe_telemetry(&mut client, req_id, 1000).await {
                        Ok(()) => {
                            let h = net_ui_handle.clone();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(ui) = h.upgrade() {
                                    ui.set_is_connected(true);
                                }
                            });

                            // Pub-Sub Event & Command Dispatch Loop
                            let mut stream_active = true;
                            while stream_active {
                                tokio::select! {
                                    incoming = client.next() => {
                                        match incoming {
                                            Some(Ok(DaemonMessage::TelemetryBroadcast(snapshot))) => {
                                                let h = net_ui_handle.clone();
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(ui) = h.upgrade() {
                                                        apply_telemetry_snapshot(&ui, &snapshot);
                                                    }
                                                });
                                            }
                                            Some(Ok(DaemonMessage::Response { result, .. })) => {
                                                let h = net_ui_handle.clone();
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(ui) = h.upgrade() {
                                                        match result {
                                                            Ok(CommandOutput::ProfileApplied { name }) => {
                                                                show_toast(&ui, &format!("Profile '{name}' applied successfully!"), false);
                                                            }
                                                            Ok(CommandOutput::Profiles(set)) => {
                                                                populate_profiles(&ui, &set);
                                                            }
                                                            Ok(_) => {
                                                                show_toast(&ui, "Setting applied successfully!", false);
                                                            }
                                                            Err(err) => {
                                                                show_toast(&ui, &format!("Daemon Error: {err}"), true);
                                                            }
                                                        }
                                                    }
                                                });
                                            }
                                            Some(Ok(DaemonMessage::SystemEventAlert { title, details, .. })) => {
                                                let h = net_ui_handle.clone();
                                                let _ = slint::invoke_from_event_loop(move || {
                                                    if let Some(ui) = h.upgrade() {
                                                        show_toast(&ui, &format!("{title}: {details}"), false);
                                                    }
                                                });
                                            }
                                            Some(Err(err)) => {
                                                error!("IPC framing error on stream: {err}");
                                                stream_active = false;
                                            }
                                            None => {
                                                warn!("Daemon connection closed by remote peer");
                                                stream_active = false;
                                            }
                                        }
                                    }
                                    Some(cmd) = cmd_rx.recv() => {
                                        req_id += 1;
                                        let needs_profile_refresh = matches!(cmd, Command::SaveProfile(_) | Command::DeleteProfile { .. });
                                        if let Err(e) = client.send(ClientMessage::request(req_id, cmd)).await {
                                            error!("Failed to transmit command to daemon: {e}");
                                            stream_active = false;
                                        } else if needs_profile_refresh {
                                            req_id += 1;
                                            let _ = client.send(ClientMessage::request(req_id, Command::GetProfiles)).await;
                                        }
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            warn!("Failed to subscribe to telemetry stream: {e}");
                        }
                    }
                }
                Err(err) => {
                    warn!(
                        "Cannot connect to daemon ({}): {err}. Reconnecting...",
                        socket_path.display()
                    );
                }
            }

            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    });

    // 2. Hardware Diagnostics & Specifications Background Task
    let diag_ui_handle = ui.as_weak();
    tokio::spawn(async move {
        let conflicts = check_service_conflicts();
        let inxi = fetch_inxi_data().await;

        let _ = slint::invoke_from_event_loop(move || {
            if let Some(ui) = diag_ui_handle.upgrade() {
                ui.set_sys_distro(inxi.distro.into());
                ui.set_sys_desktop(inxi.desktop.into());
                ui.set_sys_kernel(inxi.kernel.into());
                ui.set_sys_cpu(inxi.cpu.into());
                ui.set_sys_gpu(inxi.gpu.into());
                ui.set_sys_ram(inxi.ram.into());
                ui.set_sys_model(inxi.model.into());
                ui.set_sys_raw_info(inxi.raw.into());
                ui.set_conflict_status(conflicts.into());
            }
        });
    });

    ui.run().context("Failed to start Slint event loop")?;
    Ok(())
}

fn setup_callbacks(ui: &AppWindow, tx: mpsc::Sender<Command>) {
    let tx_apply = tx.clone();
    ui.on_apply_profile(move |name| {
        let _ = tx_apply.try_send(Command::ApplyProfile {
            name: name.to_string(),
        });
    });

    let tx_save = tx.clone();
    ui.on_save_profile(move |p_ui| {
        let profile = build_power_profile(
            &p_ui.name,
            &p_ui.description,
            p_ui.cpu_mhz,
            p_ui.gpu_mhz,
            p_ui.p_long,
            p_ui.p_short,
            &p_ui.epp,
            &p_ui.platform_profile,
        );
        let _ = tx_save.try_send(Command::SaveProfile(profile));
    });

    let tx_del = tx.clone();
    ui.on_delete_profile(move |name| {
        let _ = tx_del.try_send(Command::DeleteProfile {
            name: name.to_string(),
        });
    });

    let tx_cpu = tx.clone();
    ui.on_set_cpu_max(move |mhz| {
        let _ = tx_cpu.try_send(Command::SetCpuMaxClock { mhz: mhz as u32 });
    });

    let tx_epp = tx.clone();
    ui.on_set_cpu_epp(move |epp| {
        let _ = tx_epp.try_send(Command::SetCpuEpp {
            epp: epp.to_string(),
        });
    });

    let tx_limits = tx.clone();
    ui.on_set_cpu_power_limits(move |pl1, pl2| {
        let _ = tx_limits.try_send(Command::SetCpuPowerLimits {
            pl1_watts: pl1 as u32,
            pl2_watts: pl2 as u32,
        });
    });

    let tx_gpu = tx.clone();
    ui.on_set_gpu_clock(move |min_mhz, max_mhz| {
        let _ = tx_gpu.try_send(Command::SetGpuLockedClocks {
            min_mhz: min_mhz as u32,
            max_mhz: max_mhz as u32,
        });
    });

    let tx_gpu_pwr = tx.clone();
    ui.on_set_gpu_power_limit(move |watts| {
        let _ = tx_gpu_pwr.try_send(Command::SetGpuPowerLimit {
            watts: watts as u32,
        });
    });

    let tx_plat = tx.clone();
    ui.on_set_platform_profile(move |profile| {
        let _ = tx_plat.try_send(Command::SetPlatformProfile {
            profile: profile.to_string(),
        });
    });

    let tx_bat = tx.clone();
    ui.on_set_battery_threshold(move |stop_pct| {
        let _ = tx_bat.try_send(Command::SetBatteryChargeThreshold {
            stop_pct: stop_pct as u8,
        });
    });

    let tx_ecores = tx.clone();
    ui.on_toggle_e_cores(move |enable| {
        let _ = tx_ecores.try_send(Command::ToggleECores { enable });
    });

    ui.on_open_link(|url| {
        let _ = std::process::Command::new("xdg-open")
            .arg(url.as_str())
            .spawn();
    });

    let ui_weak = ui.as_weak();
    ui.on_copy_diagnostics(move |report| {
        let text = report.to_string();
        let mut copied = false;

        // Try wl-copy (Wayland)
        if let Ok(mut child) = std::process::Command::new("wl-copy")
            .stdin(std::process::Stdio::piped())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(text.as_bytes());
            }
            if let Ok(status) = child.wait() {
                if status.success() {
                    copied = true;
                }
            }
        }

        // Fallback to xclip (X11) if wl-copy wasn't successful
        if !copied {
            if let Ok(mut child) = std::process::Command::new("xclip")
                .args(["-selection", "clipboard"])
                .stdin(std::process::Stdio::piped())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(text.as_bytes());
                }
                if let Ok(status) = child.wait() {
                    if status.success() {
                        copied = true;
                    }
                }
            }
        }

        if let Some(ui) = ui_weak.upgrade() {
            if copied {
                show_toast(&ui, "Diagnostic report copied to system clipboard!", false);
            } else {
                show_toast(
                    &ui,
                    "Report printed to terminal (no clipboard utility found)",
                    false,
                );
                println!("=== CAPEIT DIAGNOSTICS REPORT ===\n{text}");
            }
        }
    });
}

fn apply_telemetry_snapshot(ui: &AppWindow, snapshot: &TelemetrySnapshot) {
    ui.set_cpu_name(snapshot.cpu_name.clone().into());
    ui.set_cpu_usage(snapshot.cpu_usage_pct);
    ui.set_cpu_temp(snapshot.cpu_package_temp_c);
    ui.set_cpu_power_w(snapshot.cpu_package_power_w);
    let avg_freq = calculate_average_frequency(&snapshot.cpu_frequencies_mhz);
    ui.set_cpu_clock(avg_freq as i32);
    ui.set_cpu_epp(snapshot.cpu_epp.clone().into());

    ui.set_gpu_name(snapshot.gpu_name.clone().into());
    ui.set_gpu_is_suspended(snapshot.gpu_is_suspended);
    ui.set_gpu_temp(snapshot.gpu_temp_c);
    ui.set_gpu_clock(snapshot.gpu_clock_mhz as i32);
    ui.set_gpu_usage(snapshot.gpu_usage_pct);
    ui.set_gpu_power_w(snapshot.gpu_power_w);
    ui.set_vram_used(snapshot.vram_used_mb as i32);
    ui.set_vram_total(snapshot.vram_total_mb as i32);

    let (cpu_fan, gpu_fan) = extract_fan_rpms(&snapshot.fan_speeds_rpm);
    ui.set_fan_cpu_rpm(cpu_fan as i32);
    ui.set_fan_gpu_rpm(gpu_fan as i32);

    ui.set_ram_used(snapshot.ram_used_gb);
    ui.set_ram_total(snapshot.ram_total_gb);
    ui.set_uptime(format_uptime(snapshot.uptime_secs).into());
    ui.set_ac_connected(snapshot.ac_connected);
    ui.set_active_profile(snapshot.active_profile.clone().into());
    ui.set_platform_profile(snapshot.platform_profile.clone().into());
    ui.set_is_throttled(snapshot.is_throttled);

    ui.set_battery_capacity(snapshot.battery_capacity_pct as i32);
    ui.set_battery_health(snapshot.battery_health_pct);
    ui.set_battery_power_w(snapshot.battery_power_w);
}

fn populate_profiles(ui: &AppWindow, profile_set: &ProfileSet) {
    let mut ui_profiles: Vec<PowerProfileUI> = profile_set
        .profiles
        .values()
        .map(|p| PowerProfileUI {
            name: p.name.clone().into(),
            description: p.description.clone().into(),
            cpu_mhz: p.cpu.max_frequency_mhz.unwrap_or(0) as i32,
            gpu_mhz: p.gpu.locked_clock_mhz.unwrap_or(0) as i32,
            p_short: p.cpu.pl2_watts.unwrap_or(0) as i32,
            p_long: p.cpu.pl1_watts.unwrap_or(0) as i32,
            epp: p
                .cpu
                .epp
                .clone()
                .unwrap_or_else(|| "auto".to_string())
                .into(),
            platform_profile: p
                .thermal
                .platform_profile
                .clone()
                .unwrap_or_else(|| "auto".to_string())
                .into(),
            is_system: p.is_system_default,
        })
        .collect();

    ui_profiles.sort_by(|a, b| {
        let order = |name: &str| match name {
            "powersave" => 1,
            "balanced" => 2,
            "silent" => 3,
            "gaming" => 4,
            "performance" => 5,
            _ => 10,
        };
        let ord_a = order(a.name.as_str());
        let ord_b = order(b.name.as_str());
        if ord_a != ord_b {
            ord_a.cmp(&ord_b)
        } else {
            a.name.cmp(&b.name)
        }
    });

    ui.set_power_profiles(Rc::new(VecModel::from(ui_profiles)).into());
}

fn show_toast(ui: &AppWindow, msg: &str, is_error: bool) {
    ui.set_toast_msg(msg.into());
    ui.set_toast_is_error(is_error);
    ui.set_show_toast(true);
    let h = ui.as_weak();
    slint::Timer::single_shot(Duration::from_secs(3), move || {
        if let Some(ui) = h.upgrade() {
            ui.set_show_toast(false);
        }
    });
}
