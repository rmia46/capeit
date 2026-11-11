use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use tracing::{debug, error, info, warn};

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::profile::{PowerProfile, ProfileSet};
use capeit_core::registry::ProviderRegistry;

/// Type alias for an asynchronous, reversible rollback closure.
pub type RollbackOp = Box<dyn FnOnce() -> Pin<Box<dyn Future<Output = ()> + Send>> + Send>;

/// Hardware profile execution engine coordinating atomic changes across CPU, GPU, and thermal providers.
#[derive(Clone)]
pub struct ProfileExecutor {
    registry: Arc<ProviderRegistry>,
}

impl ProfileExecutor {
    /// Creates a new `ProfileExecutor` from a shared `ProviderRegistry`.
    pub fn new(registry: Arc<ProviderRegistry>) -> Self {
        Self { registry }
    }

    /// Access the underlying provider registry.
    pub fn registry(&self) -> &Arc<ProviderRegistry> {
        &self.registry
    }

    /// Applies a profile by name from the given `ProfileSet`.
    pub async fn apply_profile(&self, name: &str, profile_set: &ProfileSet) -> HardwareResult<()> {
        let profile = profile_set
            .get(name)
            .ok_or_else(|| HardwareError::NotFound(format!("Profile '{name}' not found")))?;
        self.apply_profile_transactional(profile).await
    }

    /// Transactionally applies compound profile configuration against registered hardware providers.
    ///
    /// Every hardware modification records a rollback closure onto an execution stack.
    /// If any actuation step fails, the rollback stack is executed in reverse order (LIFO)
    /// to revert the system back to its prior stable state.
    pub async fn apply_profile_transactional(&self, profile: &PowerProfile) -> HardwareResult<()> {
        info!(
            "Beginning transactional profile application for '{}'",
            profile.name
        );
        let mut rollback_stack: Vec<RollbackOp> = Vec::new();

        // Helper macro to handle actuation failures and execute rollback stack in reverse order
        macro_rules! check_step {
            ($res:expr, $step_name:expr) => {
                match $res {
                    Ok(val) => val,
                    Err(capeit_core::error::HardwareError::Io(ref e))
                        if e.kind() == std::io::ErrorKind::PermissionDenied && !nix::unistd::getuid().is_root() =>
                    {
                        warn!(
                            "Unprivileged development mode: sysfs write for '{}' skipped ({e})",
                            $step_name
                        );
                    }
                    Err(capeit_core::error::HardwareError::PermissionDenied(ref msg))
                        if !nix::unistd::getuid().is_root() =>
                    {
                        warn!(
                            "Unprivileged development mode: permission denied for '{}' ({msg})",
                            $step_name
                        );
                    }
                    Err(capeit_core::error::HardwareError::DriverError(ref msg))
                        if msg.to_lowercase().contains("permission") && !nix::unistd::getuid().is_root() =>
                    {
                        warn!(
                            "Unprivileged development mode: driver permission denied for '{}' ({msg})",
                            $step_name
                        );
                    }
                    Err(e) => {
                        error!(
                            "Actuation failed at step '{}': {e}. Rolling back {} prior operations...",
                            $step_name,
                            rollback_stack.len()
                        );
                        while let Some(rollback) = rollback_stack.pop() {
                            rollback().await;
                        }
                        return Err(e);
                    }
                }
            };
        }

        // ------------------------------------------------------------------
        // 1. CPU Cpufreq Governor
        // ------------------------------------------------------------------
        if let Some(ref target_gov) = profile.cpu.governor {
            if let Some(cpu) = &self.registry.cpu {
                let prior_gov = cpu.get_governor().await.ok().flatten();
                debug!("Setting CPU governor to '{target_gov}' (prior: {prior_gov:?})");
                check_step!(cpu.set_governor(target_gov).await, "CPU governor");

                if let Some(prior) = prior_gov {
                    let cpu_clone = cpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring CPU governor to '{prior}'");
                            if let Err(e) = cpu_clone.set_governor(&prior).await {
                                warn!("Rollback failed restoring CPU governor: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // ------------------------------------------------------------------
        // 2. CPU Maximum Frequency Cap
        // ------------------------------------------------------------------
        if let Some(target_mhz) = profile.cpu.max_frequency_mhz {
            if let Some(cpu) = &self.registry.cpu {
                let prior_mhz = cpu.get_max_frequency().await.ok().flatten();
                debug!("Setting CPU max frequency to {target_mhz} MHz (prior: {prior_mhz:?})");
                check_step!(cpu.set_max_frequency(target_mhz).await, "CPU max frequency");

                if let Some(prior) = prior_mhz {
                    let cpu_clone = cpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring CPU max frequency to {prior} MHz");
                            if let Err(e) = cpu_clone.set_max_frequency(prior).await {
                                warn!("Rollback failed restoring CPU max frequency: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // ------------------------------------------------------------------
        // 3. CPU Energy Performance Preference (EPP)
        // ------------------------------------------------------------------
        if let Some(ref target_epp) = profile.cpu.epp {
            if let Some(cpu) = &self.registry.cpu {
                let prior_epp = cpu.get_energy_performance_preference().await.ok();
                debug!("Setting CPU EPP to '{target_epp}' (prior: {prior_epp:?})");
                check_step!(
                    cpu.set_energy_performance_preference(target_epp).await,
                    "CPU EPP"
                );

                if let Some(prior) = prior_epp {
                    if prior != "unsupported" {
                        let cpu_clone = cpu.clone();
                        rollback_stack.push(Box::new(move || {
                            Box::pin(async move {
                                debug!("Rollback: restoring CPU EPP to '{prior}'");
                                if let Err(e) =
                                    cpu_clone.set_energy_performance_preference(&prior).await
                                {
                                    warn!("Rollback failed restoring CPU EPP: {e}");
                                }
                            })
                        }));
                    }
                }
            }
        }

        // ------------------------------------------------------------------
        // 4. CPU Turbo Boost Toggle
        // ------------------------------------------------------------------
        if let Some(target_turbo) = profile.cpu.turbo_enabled {
            if let Some(cpu) = &self.registry.cpu {
                let prior_turbo = cpu.get_turbo_enabled().await.ok().flatten();
                debug!("Setting CPU turbo enabled to {target_turbo} (prior: {prior_turbo:?})");
                check_step!(cpu.set_turbo_enabled(target_turbo).await, "CPU turbo boost");

                if let Some(prior) = prior_turbo {
                    let cpu_clone = cpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring CPU turbo enabled to {prior}");
                            if let Err(e) = cpu_clone.set_turbo_enabled(prior).await {
                                warn!("Rollback failed restoring CPU turbo: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // ------------------------------------------------------------------
        // 5. CPU RAPL Power Limits (PL1 / PL2)
        // ------------------------------------------------------------------
        if profile.cpu.pl1_watts.is_some() || profile.cpu.pl2_watts.is_some() {
            if let Some(cpu) = &self.registry.cpu {
                let pl1 = profile.cpu.pl1_watts.unwrap_or(45);
                let pl2 = profile.cpu.pl2_watts.unwrap_or(pl1);
                let prior_rapl = cpu.get_power_limits_watts().await.ok().flatten();
                debug!("Setting CPU RAPL power limits to PL1={pl1}W, PL2={pl2}W (prior: {prior_rapl:?})");
                check_step!(
                    cpu.set_power_limits_watts(pl1, pl2).await,
                    "CPU RAPL power limits"
                );

                if let Some((prior_pl1, prior_pl2)) = prior_rapl {
                    let cpu_clone = cpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring CPU RAPL limits to PL1={prior_pl1}W, PL2={prior_pl2}W");
                            if let Err(e) = cpu_clone.set_power_limits_watts(prior_pl1, prior_pl2).await {
                                warn!("Rollback failed restoring RAPL limits: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // ------------------------------------------------------------------
        // 6. CPU E-cores Dynamic Hotplug
        // ------------------------------------------------------------------
        if let Some(target_ecores) = profile.cpu.e_cores_enabled {
            if let Some(cpu) = &self.registry.cpu {
                let prior_ecores = cpu.get_e_cores_online().await.ok().flatten();
                debug!("Setting CPU E-cores online to {target_ecores} (prior: {prior_ecores:?})");
                check_step!(
                    cpu.set_e_cores_online(target_ecores).await,
                    "CPU E-cores hotplug"
                );

                if let Some(prior) = prior_ecores {
                    let cpu_clone = cpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring CPU E-cores online to {prior}");
                            if let Err(e) = cpu_clone.set_e_cores_online(prior).await {
                                warn!("Rollback failed restoring CPU E-cores: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // ------------------------------------------------------------------
        // 7. Thermal Platform Profile
        // ------------------------------------------------------------------
        if let Some(ref target_pp) = profile.thermal.platform_profile {
            if let Some(thermal) = &self.registry.thermal {
                let prior_pp = thermal.get_platform_profile().await.ok().map(|p| p.current);
                debug!("Setting thermal platform profile to '{target_pp}' (prior: {prior_pp:?})");
                check_step!(
                    thermal.set_platform_profile(target_pp).await,
                    "Thermal platform profile"
                );

                if let Some(prior) = prior_pp {
                    if !prior.is_empty() {
                        let thermal_clone = thermal.clone();
                        rollback_stack.push(Box::new(move || {
                            Box::pin(async move {
                                debug!("Rollback: restoring thermal platform profile to '{prior}'");
                                if let Err(e) = thermal_clone.set_platform_profile(&prior).await {
                                    warn!("Rollback failed restoring platform profile: {e}");
                                }
                            })
                        }));
                    }
                }
            }
        }

        // ------------------------------------------------------------------
        // 7b. Thermal Fan Speeds & Fan Curves
        // ------------------------------------------------------------------
        if let Some(thermal) = &self.registry.thermal {
            let has_fan_speeds = !profile.thermal.fan_speeds.is_empty();
            let has_fan_curves = !profile.thermal.fan_curves.is_empty();

            if has_fan_speeds || has_fan_curves {
                for (fan_id, &speed_pct) in &profile.thermal.fan_speeds {
                    let fan_idx = fan_id.parse::<usize>().unwrap_or(1);
                    debug!("Setting fan '{fan_id}' (index {fan_idx}) to {speed_pct}%");
                    check_step!(
                        thermal.set_fan_speed(fan_idx, speed_pct).await,
                        "Thermal fan speed"
                    );

                    let thermal_clone = thermal.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring fan {fan_idx} to auto");
                            let _ = thermal_clone.set_fan_auto(fan_idx).await;
                        })
                    }));
                }

                for curve in profile.thermal.fan_curves.values() {
                    debug!("Configuring fan curve for '{}'", curve.fan_id);
                    check_step!(
                        thermal.set_fan_curve(curve).await,
                        "Thermal fan curve"
                    );
                }
            } else {
                // If the profile does not specify custom fan speeds or curves,
                // explicitly restore fans to auto via thermal.set_fan_auto(...)
                // so fans never remain stuck at full blast or custom speeds when switching profiles!
                if let Ok(fans) = thermal.get_fan_devices().await {
                    for fan in fans {
                        if fan.is_controllable {
                            debug!(
                                "Profile has no fan override: restoring fan {} ({}) to auto",
                                fan.index, fan.label
                            );
                            check_step!(
                                thermal.set_fan_auto(fan.index).await,
                                "Restore fan to auto"
                            );
                        }
                    }
                }
            }
        }

        // ------------------------------------------------------------------
        // 8. GPU Core Locked Clocks
        // ------------------------------------------------------------------
        if let Some(gpu) = &self.registry.gpu {
            if let Some(target_clock) = profile.gpu.locked_clock_mhz {
                debug!("Locking GPU clocks to {target_clock} MHz");
                check_step!(
                    gpu.lock_core_clocks(target_clock, target_clock).await,
                    "GPU clock lock"
                );

                let gpu_clone = gpu.clone();
                rollback_stack.push(Box::new(move || {
                    Box::pin(async move {
                        debug!("Rollback: resetting GPU locked clocks");
                        if let Err(e) = gpu_clone.reset_clocks().await {
                            warn!("Rollback failed resetting GPU clocks: {e}");
                        }
                    })
                }));
            }
        }

        // ------------------------------------------------------------------
        // 9. GPU Power Limit (TGP)
        // ------------------------------------------------------------------
        if let Some(gpu) = &self.registry.gpu {
            if let Some(target_tgp) = profile.gpu.power_limit_watts {
                let prior_tgp = gpu.get_power_limit_watts().await.ok().flatten();
                debug!("Setting GPU power limit to {target_tgp}W (prior: {prior_tgp:?})");
                check_step!(
                    gpu.set_power_limit_watts(target_tgp).await,
                    "GPU power limit"
                );

                if let Some(prior) = prior_tgp {
                    let gpu_clone = gpu.clone();
                    rollback_stack.push(Box::new(move || {
                        Box::pin(async move {
                            debug!("Rollback: restoring GPU power limit to {prior}W");
                            if let Err(e) = gpu_clone.set_power_limit_watts(prior).await {
                                warn!("Rollback failed restoring GPU power limit: {e}");
                            }
                        })
                    }));
                }
            }
        }

        // All steps succeeded! Discard rollback stack and commit transaction.
        rollback_stack.clear();
        info!(
            "Successfully committed profile transaction for '{}'",
            profile.name
        );
        Ok(())
    }
}
