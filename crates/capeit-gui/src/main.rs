use anyhow::{Context, Result};
use futures::{SinkExt, StreamExt};
use slint::{ComponentHandle, VecModel};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc;
use tracing::{error, info, warn};
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

use capeit_core::profile::ProfileSet;
use capeit_core::provider::CapabilityKind;
use capeit_proto::messages::{ClientMessage, Command, CommandOutput, DaemonMessage};

use capeit_gui::bridge::{
    connect_daemon, fetch_capabilities, fetch_fans, fetch_profiles, get_socket_path,
    subscribe_telemetry, DebounceTarget, TelemetryCache, TrailingDebouncer,
};
use capeit_gui::conversion::build_power_profile;
use capeit_gui::fan_curve::FanCurveManager;
use capeit_gui::sys_info::{check_service_conflicts, fetch_inxi_data, format_service_conflicts};
use capeit_gui::{AppWindow, FanPointUI, PowerProfileUI};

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

    let fan_mgr = Arc::new(Mutex::new(FanCurveManager::new()));
    setup_callbacks(&ui, cmd_tx.clone(), fan_mgr.clone());

    let socket_path = get_socket_path();
    let net_ui_handle = ui.as_weak();
    let fan_mgr_stream = fan_mgr.clone();

    // 1. Daemon IPC Connection & Streaming Task
    tokio::spawn(async move {
        let mut telemetry_cache = TelemetryCache::new();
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
                            let has_gpu_pwr =
                                caps.iter().any(|c| c.kind == CapabilityKind::GpuPowerLimit);
                            let has_fan_ctrl =
                                caps.iter().any(|c| c.kind == CapabilityKind::FanSpeedControl);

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
                                    ui.set_supports_fan_control(has_fan_ctrl);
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

                    // Fetch Fans
                    req_id += 1;
                    if let Ok(fans) = fetch_fans(&mut client, req_id).await {
                        let h = net_ui_handle.clone();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = h.upgrade() {
                                update_fans_ui(&ui, &fans);
                            }
                        });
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
                                                let (diff, avg_freq, fan_cpu, fan_gpu, uptime_opt) =
                                                    telemetry_cache.diff_with_derived(&snapshot);
                                                if diff.has_changes() {
                                                    telemetry_cache.update_with_derived(
                                                        snapshot.clone(),
                                                        avg_freq,
                                                        fan_cpu,
                                                        fan_gpu,
                                                        uptime_opt.clone(),
                                                    );
                                                    let uptime_str = uptime_opt.unwrap_or_else(|| {
                                                        telemetry_cache.cached_uptime_str().to_string()
                                                    });
                                                    let h = net_ui_handle.clone();
                                                    let fan_mgr_clone = fan_mgr_stream.clone();
                                                    let _ = slint::invoke_from_event_loop(move || {
                                                        if let Some(ui) = h.upgrade() {
                                                            TelemetryCache::apply_diff_to_ui_with_derived(
                                                                &ui,
                                                                &snapshot,
                                                                &diff,
                                                                avg_freq,
                                                                fan_cpu,
                                                                fan_gpu,
                                                                &uptime_str,
                                                            );
                                                            if diff.cpu_temp || diff.gpu_temp {
                                                                if let Ok(mgr) = fan_mgr_clone.lock() {
                                                                    let sensor_temp = ui.get_active_sensor_temp();
                                                                    ui.set_live_target_fan_speed(mgr.interpolate_speed(sensor_temp) as i32);
                                                                }
                                                            }
                                                        }
                                                    });
                                                }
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
                                                            Ok(CommandOutput::Fans(fans)) => {
                                                                update_fans_ui(&ui, &fans);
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
                                        let needs_fans_refresh = matches!(cmd, Command::SetFanSpeed { .. } | Command::SetFanAuto { .. });
                                        if let Err(e) = client.send(ClientMessage::request(req_id, cmd)).await {
                                            error!("Failed to transmit command to daemon: {e}");
                                            stream_active = false;
                                        } else if needs_profile_refresh {
                                            req_id += 1;
                                            let _ = client.send(ClientMessage::request(req_id, Command::GetProfiles)).await;
                                        } else if needs_fans_refresh {
                                            req_id += 1;
                                            let _ = client.send(ClientMessage::request(req_id, Command::GetFans)).await;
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

    ui.run().context("Failed to start Slint event loop")?;
    Ok(())
}

fn setup_callbacks(
    ui: &AppWindow,
    tx: mpsc::Sender<Command>,
    fan_mgr: Arc<Mutex<FanCurveManager>>,
) {
    if let Ok(mgr) = fan_mgr.lock() {
        sync_fan_curve_to_ui(ui, &mgr);
    }
    let h_apply = ui.as_weak();
    let tx_apply = tx.clone();
    ui.on_apply_profile(move |name| {
        if let Some(ui) = h_apply.upgrade() {
            ui.set_active_profile(name.clone());
        }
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
            &p_ui.fan_mode,
        );
        let _ = tx_save.try_send(Command::SaveProfile(profile));
    });

    let tx_del = tx.clone();
    ui.on_delete_profile(move |name| {
        let _ = tx_del.try_send(Command::DeleteProfile {
            name: name.to_string(),
        });
    });

    let debouncer_cpu = TrailingDebouncer::new(
        tx.clone(),
        DebounceTarget::CpuMaxClock,
        Duration::from_millis(200),
    );
    let debouncer_limits = TrailingDebouncer::new(
        tx.clone(),
        DebounceTarget::CpuPowerLimits,
        Duration::from_millis(200),
    );
    let debouncer_gpu = TrailingDebouncer::new(
        tx.clone(),
        DebounceTarget::GpuLockedClocks,
        Duration::from_millis(200),
    );
    let debouncer_gpu_pwr = TrailingDebouncer::new(
        tx.clone(),
        DebounceTarget::GpuPowerLimit,
        Duration::from_millis(200),
    );
    let debouncer_bat = TrailingDebouncer::new(
        tx.clone(),
        DebounceTarget::BatteryThreshold,
        Duration::from_millis(200),
    );

    let h_cpu = ui.as_weak();
    let tx_cpu = debouncer_cpu;
    ui.on_set_cpu_max(move |mhz| {
        if let Some(ui) = h_cpu.upgrade() {
            ui.set_active_profile("manual".into());
        }
        tx_cpu.dispatch(Command::SetCpuMaxClock { mhz: mhz as u32 });
    });

    let h_epp = ui.as_weak();
    let tx_epp = tx.clone();
    ui.on_set_cpu_epp(move |epp| {
        if let Some(ui) = h_epp.upgrade() {
            ui.set_active_profile("manual".into());
        }
        let _ = tx_epp.try_send(Command::SetCpuEpp {
            epp: epp.to_string(),
        });
    });

    let h_limits = ui.as_weak();
    let tx_limits = debouncer_limits;
    ui.on_set_cpu_power_limits(move |pl1, pl2| {
        if let Some(ui) = h_limits.upgrade() {
            ui.set_active_profile("manual".into());
        }
        tx_limits.dispatch(Command::SetCpuPowerLimits {
            pl1_watts: pl1 as u32,
            pl2_watts: pl2 as u32,
        });
    });

    let h_gpu = ui.as_weak();
    let tx_gpu = debouncer_gpu;
    ui.on_set_gpu_clock(move |min_mhz, max_mhz| {
        if let Some(ui) = h_gpu.upgrade() {
            ui.set_active_profile("manual".into());
        }
        tx_gpu.dispatch(Command::SetGpuLockedClocks {
            min_mhz: min_mhz as u32,
            max_mhz: max_mhz as u32,
        });
    });

    let h_gpu_pwr = ui.as_weak();
    let tx_gpu_pwr = debouncer_gpu_pwr;
    ui.on_set_gpu_power_limit(move |watts| {
        if let Some(ui) = h_gpu_pwr.upgrade() {
            ui.set_active_profile("manual".into());
        }
        tx_gpu_pwr.dispatch(Command::SetGpuPowerLimit {
            watts: watts as u32,
        });
    });

    let h_plat = ui.as_weak();
    let tx_plat = tx.clone();
    ui.on_set_platform_profile(move |profile| {
        if let Some(ui) = h_plat.upgrade() {
            ui.set_active_profile(profile.clone());
            ui.set_platform_profile(profile.clone());
        }
        let _ = tx_plat.try_send(Command::SetPlatformProfile {
            profile: profile.to_string(),
        });
    });

    let tx_bat = debouncer_bat;
    ui.on_set_battery_threshold(move |stop_pct| {
        tx_bat.dispatch(Command::SetBatteryChargeThreshold {
            stop_pct: stop_pct as u8,
        });
    });

    let tx_ecores = tx.clone();
    ui.on_toggle_e_cores(move |enable| {
        let _ = tx_ecores.try_send(Command::ToggleECores { enable });
    });

    let h_fan_speed = ui.as_weak();
    let tx_fan_speed = tx.clone();
    ui.on_set_fan_speed(move |fan_idx, speed_pct| {
        if let Some(ui) = h_fan_speed.upgrade() {
            ui.set_active_profile("manual".into());
        }
        let _ = tx_fan_speed.try_send(Command::SetFanSpeed {
            fan_index: fan_idx as usize,
            speed_pct: speed_pct as u8,
        });
    });

    // Fan Control: Auto Mode
    let tx_fan_auto = tx.clone();
    let h_fan_auto = ui.as_weak();
    ui.on_set_fan_auto(move |fan_idx| {
        let _ = tx_fan_auto.try_send(Command::SetFanAuto {
            fan_index: fan_idx as usize,
        });
        if let Some(ui) = h_fan_auto.upgrade() {
            show_toast(
                &ui,
                &format!("Restored Fan {fan_idx} to automated firmware control"),
                false,
            );
        }
    });

    // 1. Point Selection
    let h_sel = ui.as_weak();
    let m_sel = fan_mgr.clone();
    ui.on_select_curve_point(move |idx| {
        if let Some(ui) = h_sel.upgrade() {
            if let Ok(mut mgr) = m_sel.lock() {
                if (idx as usize) < mgr.points.len() {
                    mgr.selected_idx = idx as usize;
                    sync_fan_curve_to_ui(&ui, &mgr);
                }
            }
        }
    });

    // 2. Canvas Pointer Down (Select existing or add new point)
    let h_down = ui.as_weak();
    let m_down = fan_mgr.clone();
    ui.on_canvas_pointer_down(move |click_t, click_s| {
        if let Some(ui) = h_down.upgrade() {
            if let Ok(mut mgr) = m_down.lock() {
                if let Some(closest) = mgr.find_closest_point(click_t, click_s) {
                    mgr.selected_idx = closest;
                } else {
                    let _ = mgr.add_point(click_t, click_s.round().clamp(0.0, 100.0) as u8);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 3. Canvas Dragged (Smooth dragging of selected point)
    let h_drag = ui.as_weak();
    let m_drag = fan_mgr.clone();
    ui.on_canvas_dragged(move |drag_t, drag_s| {
        if let Some(ui) = h_drag.upgrade() {
            if let Ok(mut mgr) = m_drag.lock() {
                let idx = mgr.selected_idx;
                mgr.drag_point(idx, drag_t, drag_s);
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 4. Add Curve Point from Coordinates
    let h_add = ui.as_weak();
    let m_add = fan_mgr.clone();
    ui.on_add_curve_point(move |temp, speed| {
        if let Some(ui) = h_add.upgrade() {
            if let Ok(mut mgr) = m_add.lock() {
                if let Err(e) = mgr.add_point(temp, speed.round().clamp(0.0, 100.0) as u8) {
                    show_toast(&ui, &e, true);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 5. Add Point from Input Strings
    let h_add_in = ui.as_weak();
    let m_add_in = fan_mgr.clone();
    ui.on_add_point_from_inputs(move |t_str, s_str| {
        if let Some(ui) = h_add_in.upgrade() {
            if let Ok(mut mgr) = m_add_in.lock() {
                let t_res = t_str.trim().parse::<f32>();
                let s_res = s_str.trim().parse::<f32>();
                match (t_res, s_res) {
                    (Ok(t), Ok(s)) => {
                        if let Err(e) = mgr.add_point(t, s.round().clamp(0.0, 100.0) as u8) {
                            show_toast(&ui, &e, true);
                        } else {
                            show_toast(
                                &ui,
                                &format!("Added control point at {t:.0}°C, {s:.0}%"),
                                false,
                            );
                        }
                    }
                    _ => {
                        show_toast(
                            &ui,
                            "Please enter valid numeric temperature and speed values.",
                            true,
                        );
                    }
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 6. Delete Point
    let h_del = ui.as_weak();
    let m_del = fan_mgr.clone();
    ui.on_delete_curve_point(move |idx| {
        if let Some(ui) = h_del.upgrade() {
            if let Ok(mut mgr) = m_del.lock() {
                if let Err(e) = mgr.delete_point(idx as usize) {
                    show_toast(&ui, &e, true);
                } else {
                    show_toast(&ui, &format!("Deleted control point {}", idx + 1), false);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 7. Update Selected Point Temperature
    let h_upt = ui.as_weak();
    let m_upt = fan_mgr.clone();
    ui.on_update_selected_point_temp(move |temp| {
        if let Some(ui) = h_upt.upgrade() {
            if let Ok(mut mgr) = m_upt.lock() {
                let speed = mgr.points.get(mgr.selected_idx).map(|p| p.speed_pct).unwrap_or(50);
                let _ = mgr.update_selected_point(temp, speed);
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 8. Update Selected Point Speed
    let h_ups = ui.as_weak();
    let m_ups = fan_mgr.clone();
    ui.on_update_selected_point_speed(move |speed| {
        if let Some(ui) = h_ups.upgrade() {
            if let Ok(mut mgr) = m_ups.lock() {
                let temp = mgr.points.get(mgr.selected_idx).map(|p| p.temp_c).unwrap_or(50.0);
                let _ = mgr.update_selected_point(temp, speed.round().clamp(0.0, 100.0) as u8);
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 9. Apply Selected Point Edits (from LineEdits)
    let h_apply_pt = ui.as_weak();
    let m_apply_pt = fan_mgr.clone();
    ui.on_apply_selected_point_edits(move |t_str, s_str| {
        if let Some(ui) = h_apply_pt.upgrade() {
            if let Ok(mut mgr) = m_apply_pt.lock() {
                let t_res = t_str.trim().parse::<f32>();
                let s_res = s_str.trim().parse::<f32>();
                match (t_res, s_res) {
                    (Ok(t), Ok(s)) => {
                        if let Err(e) = mgr.update_selected_point(t, s.round().clamp(0.0, 100.0) as u8) {
                            show_toast(&ui, &e, true);
                        } else {
                            show_toast(&ui, "Point coordinates updated", false);
                        }
                    }
                    _ => {
                        show_toast(
                            &ui,
                            "Please enter valid numeric temperature and speed values.",
                            true,
                        );
                    }
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 10. Select Preset
    let h_pre = ui.as_weak();
    let m_pre = fan_mgr.clone();
    ui.on_select_fan_preset(move |name| {
        if let Some(ui) = h_pre.upgrade() {
            if let Ok(mut mgr) = m_pre.lock() {
                let name_str = name.to_string();
                if let Err(e) = mgr.select_preset(&name_str) {
                    show_toast(&ui, &e, true);
                } else {
                    show_toast(&ui, &format!("Switched to {name_str} fan profile"), false);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 11. Reset Fan Curve
    let h_rst = ui.as_weak();
    let m_rst = fan_mgr.clone();
    ui.on_reset_fan_curve(move || {
        if let Some(ui) = h_rst.upgrade() {
            if let Ok(mut mgr) = m_rst.lock() {
                let _ = mgr.select_preset("balanced");
                sync_fan_curve_to_ui(&ui, &mgr);
                show_toast(&ui, "Reset fan curve to default Balanced curve", false);
            }
        }
    });

    // 12. Save Named Curve
    let h_save = ui.as_weak();
    let m_save = fan_mgr.clone();
    ui.on_save_named_curve(move |name| {
        if let Some(ui) = h_save.upgrade() {
            if let Ok(mut mgr) = m_save.lock() {
                let name_str = name.trim().to_string();
                if let Err(e) = mgr.save_named_curve(&name_str) {
                    show_toast(&ui, &e, true);
                } else {
                    show_toast(&ui, &format!("Saved custom fan curve '{name_str}'"), false);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 13. Load Named Curve
    let h_load = ui.as_weak();
    let m_load = fan_mgr.clone();
    ui.on_load_named_curve(move |name| {
        if let Some(ui) = h_load.upgrade() {
            if let Ok(mut mgr) = m_load.lock() {
                let name_str = name.to_string();
                if let Err(e) = mgr.load_named_curve(&name_str) {
                    show_toast(&ui, &e, true);
                } else {
                    show_toast(&ui, &format!("Loaded fan curve '{name_str}'"), false);
                }
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    // 14. Set Sensor Source
    let h_src = ui.as_weak();
    let m_src = fan_mgr.clone();
    ui.on_set_sensor_source(move |source| {
        if let Some(ui) = h_src.upgrade() {
            if let Ok(mut mgr) = m_src.lock() {
                mgr.sensor_source = source.to_string();
                sync_fan_curve_to_ui(&ui, &mgr);
                show_toast(
                    &ui,
                    &format!("Temperature sensor source set to {source}"),
                    false,
                );
            }
        }
    });

    // 15. Apply Fan Curve
    let h_fan_curve = ui.as_weak();
    let m_apply = fan_mgr.clone();
    let tx_fan_curve = tx.clone();
    ui.on_apply_fan_curve(move |fan_idx, sensor_source| {
        if let Some(ui) = h_fan_curve.upgrade() {
            if let Ok(mut mgr) = m_apply.lock() {
                mgr.sensor_source = sensor_source.to_string();
                if let Err(e) = mgr.validate() {
                    show_toast(&ui, &format!("Validation error: {e}"), true);
                    return;
                }
                let curve = mgr.to_proto_fan_curve(&fan_idx.to_string());
                let _ = tx_fan_curve.try_send(Command::SetFanCurve { curve });
                ui.set_active_profile("manual".into());
                show_toast(
                    &ui,
                    &format!(
                        "Applied custom fan curve to Fan {fan_idx} (source: {sensor_source})"
                    ),
                    false,
                );
                sync_fan_curve_to_ui(&ui, &mgr);
            }
        }
    });

    ui.on_open_link(|url| {
        let _ = std::process::Command::new("xdg-open")
            .arg(url.as_str())
            .spawn();
    });

    let ui_weak = ui.as_weak();
    ui.on_copy_diagnostics(move |report| {
        let text = report.to_string();
        let ui_weak_clone = ui_weak.clone();
        tokio::spawn(async move {
            let copied = copy_to_clipboard("wl-copy", &[], text.as_bytes()).await
                || copy_to_clipboard("xclip", &["-selection", "clipboard"], text.as_bytes()).await;

            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_weak_clone.upgrade() {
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
        });
    });

    let diag_ui = ui.as_weak();
    ui.on_run_diagnostics(move || {
        let Some(ui) = diag_ui.upgrade() else {
            return;
        };
        if ui.get_diagnostics_loading() {
            return;
        }
        ui.set_diagnostics_loading(true);

        let diag_ui_clone = diag_ui.clone();
        tokio::spawn(async move {
            let (conflicts, inxi) = tokio::join!(check_service_conflicts(), fetch_inxi_data());
            let has_conflicts = conflicts.iter().any(|(_, active)| *active);
            let conflict_status = format_service_conflicts(&conflicts);

            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = diag_ui_clone.upgrade() {
                    ui.set_sys_distro(inxi.distro.into());
                    ui.set_sys_desktop(inxi.desktop.into());
                    ui.set_sys_kernel(inxi.kernel.into());
                    ui.set_sys_cpu(inxi.cpu.into());
                    ui.set_sys_gpu(inxi.gpu.into());
                    ui.set_sys_ram(inxi.ram.into());
                    ui.set_sys_model(inxi.model.into());
                    ui.set_sys_raw_info(inxi.raw.into());
                    ui.set_conflict_status(conflict_status.into());
                    ui.set_has_service_conflicts(has_conflicts);
                    ui.set_diagnostics_loading(false);
                    ui.set_diagnostics_loaded(true);
                    show_toast(&ui, "System diagnostics updated", false);
                }
            });
        });
    });
}

async fn copy_to_clipboard(cmd: &str, args: &[&str], text: &[u8]) -> bool {
    let Ok(mut child) = tokio::process::Command::new(cmd)
        .args(args)
        .stdin(std::process::Stdio::piped())
        .spawn()
    else {
        return false;
    };

    if let Some(mut stdin) = child.stdin.take() {
        use tokio::io::AsyncWriteExt;
        let _ = stdin.write_all(text).await;
        let _ = stdin.shutdown().await;
    }

    matches!(child.wait().await, Ok(status) if status.success())
}

fn populate_profiles(ui: &AppWindow, profile_set: &ProfileSet) {
    let mut ui_profiles: Vec<PowerProfileUI> = profile_set
        .profiles
        .values()
        .filter(|p| !p.is_system_default)
        .map(|p| {
            let fan_mode_str = match (p.thermal.fan_speeds.get("0"), p.thermal.fan_speeds.get("cpu")) {
                (Some(&s), _) | (_, Some(&s)) => format!("{s}%"),
                _ if !p.thermal.fan_curves.is_empty() => "Curve".to_string(),
                _ => "Auto".to_string(),
            };
            PowerProfileUI {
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
                fan_mode: fan_mode_str.into(),
                is_system: p.is_system_default,
            }
        })
        .collect();

    ui_profiles.sort_by(|a, b| a.name.cmp(&b.name));

    ui.set_power_profiles(Rc::new(VecModel::from(ui_profiles)).into());
}

fn show_toast(ui: &AppWindow, msg: &str, is_error: bool) {
    ui.set_toast_msg(msg.into());
    ui.set_toast_is_error(is_error);
    ui.set_show_toast(true);
    let h = ui.as_weak();
    slint::Timer::single_shot(Duration::from_millis(2500), move || {
        if let Some(ui) = h.upgrade() {
            ui.set_show_toast(false);
        }
    });
}

fn update_fans_ui(ui: &AppWindow, fans: &[capeit_core::telemetry::FanDevice]) {
    for fan in fans {
        let mode_str = match fan.mode {
            capeit_core::telemetry::FanMode::Auto => "Auto",
            capeit_core::telemetry::FanMode::Fixed(_) => "Manual",
            capeit_core::telemetry::FanMode::Curve => "Curve",
        };
        let speed = fan.current_speed_pct.unwrap_or(0) as i32;
        if fan.index == 1 {
            ui.set_fan_cpu_speed_pct(speed);
            ui.set_fan_cpu_mode(mode_str.into());
            if fan.current_rpm > 0 {
                ui.set_fan_cpu_rpm(fan.current_rpm as i32);
            }
        } else if fan.index == 2 {
            ui.set_fan_gpu_speed_pct(speed);
            ui.set_fan_gpu_mode(mode_str.into());
            if fan.current_rpm > 0 {
                ui.set_fan_gpu_rpm(fan.current_rpm as i32);
            }
        }
    }
}

fn sync_fan_curve_to_ui(ui: &AppWindow, mgr: &FanCurveManager) {
    let ui_points: Vec<FanPointUI> = mgr
        .points
        .iter()
        .map(|p| FanPointUI {
            temp: p.temp_c,
            speed: p.speed_pct as f32,
        })
        .collect();
    ui.set_fan_curve_points(Rc::new(VecModel::from(ui_points)).into());
    ui.set_selected_point_idx(mgr.selected_idx as i32);

    if let Some(pt) = mgr.points.get(mgr.selected_idx) {
        ui.set_selected_temp(pt.temp_c);
        ui.set_selected_speed(pt.speed_pct as f32);
        ui.set_selected_temp_text(format!("{:.0}", pt.temp_c).into());
        ui.set_selected_speed_text(format!("{}", pt.speed_pct).into());
    }

    match mgr.validate() {
        Ok(()) => {
            ui.set_curve_is_valid(true);
            ui.set_curve_validation_msg("".into());
        }
        Err(e) => {
            ui.set_curve_is_valid(false);
            ui.set_curve_validation_msg(e.into());
        }
    }

    ui.set_active_fan_curve_preset(mgr.active_preset.clone().into());
    ui.set_selected_sensor_source(mgr.sensor_source.clone().into());

    let sensor_temp = ui.get_active_sensor_temp();
    ui.set_live_target_fan_speed(mgr.interpolate_speed(sensor_temp) as i32);

    let mut saved_names: Vec<slint::SharedString> =
        mgr.saved_curves.keys().map(|k| k.as_str().into()).collect();
    saved_names.sort();
    ui.set_saved_curve_names(Rc::new(VecModel::from(saved_names)).into());
}
