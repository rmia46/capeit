use async_trait::async_trait;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;
use tracing::{debug, warn};

use capeit_core::error::{HardwareError, HardwareResult};
use capeit_core::provider::{
    AccessMode, Capability, CapabilityKind, CpuProvider, HardwareProvider, ProviderDescriptor,
};
use capeit_core::safety::{SafeCpuClock, SafeWatts};

#[derive(Debug)]
struct EnergyState {
    last_uj: u64,
    last_time: Instant,
    max_range_uj: u64,
}

/// Linux CPU management provider interacting directly with sysfs cpufreq, RAPL, and core topology.
#[derive(Debug)]
pub struct LinuxCpuProvider {
    sysfs_root: PathBuf,
    policies: Vec<PathBuf>,
    rapl_paths: Vec<PathBuf>,
    e_cores: Vec<u32>,
    energy_state: Mutex<EnergyState>,
}

impl LinuxCpuProvider {
    /// Probes the default host `/sys` filesystem.
    pub fn probe() -> HardwareResult<Self> {
        Self::probe_with_root(Path::new("/"))
    }

    /// Probes using an explicit sysfs root (enables isolated mock testing).
    pub fn probe_with_root(sysfs_root: impl AsRef<Path>) -> HardwareResult<Self> {
        let root = sysfs_root.as_ref().to_path_buf();
        let cpufreq_dir = root.join("sys/devices/system/cpu/cpufreq");

        let mut policies = Vec::new();
        if cpufreq_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&cpufreq_dir) {
                let mut policy_entries = Vec::new();
                for entry in entries.flatten() {
                    let file_name = entry.file_name();
                    let name = file_name.to_string_lossy();
                    if let Some(rest) = name.strip_prefix("policy") {
                        if let Ok(idx) = rest.parse::<u32>() {
                            policy_entries.push((idx, entry.path()));
                        }
                    }
                }
                policy_entries.sort_by_key(|(idx, _)| *idx);
                policies = policy_entries.into_iter().map(|(_, path)| path).collect();
            }
        }

        if policies.is_empty() {
            return Err(HardwareError::SensorNotFound(
                "No cpufreq policies discovered under sysfs".into(),
            ));
        }

        // Dual-RAPL candidates: Package 0 under MSR and MMIO
        let rapl_candidates = [
            root.join("sys/class/powercap/intel-rapl/intel-rapl:0"),
            root.join("sys/class/powercap/intel-rapl:0"),
            root.join("sys/class/powercap/intel-rapl-mmio/intel-rapl-mmio:0"),
            root.join("sys/class/powercap/intel-rapl-mmio:0"),
        ];

        let mut rapl_paths = Vec::new();
        for candidate in rapl_candidates {
            if candidate.exists() {
                // Deduplicate canonical paths if possible, else compare paths
                let canonical = fs::canonicalize(&candidate).unwrap_or_else(|_| candidate.clone());
                if !rapl_paths.iter().any(|p: &PathBuf| {
                    fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canonical
                }) {
                    rapl_paths.push(candidate);
                }
            }
        }

        let e_cores = Self::detect_e_cores(&root);

        let max_range = rapl_paths
            .first()
            .and_then(|p| fs::read_to_string(p.join("max_energy_range_uj")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(u64::MAX);

        let initial_uj = rapl_paths
            .first()
            .and_then(|p| fs::read_to_string(p.join("energy_uj")).ok())
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);

        debug!(
            "Discovered {} CPU policies, {} RAPL domains, {} E-cores",
            policies.len(),
            rapl_paths.len(),
            e_cores.len()
        );

        Ok(Self {
            sysfs_root: root,
            policies,
            rapl_paths,
            e_cores,
            energy_state: Mutex::new(EnergyState {
                last_uj: initial_uj,
                last_time: Instant::now(),
                max_range_uj: max_range,
            }),
        })
    }

    /// Discovers Intel Hybrid Efficiency core IDs from `/sys/devices/cpu_atom/cpus`.
    fn detect_e_cores(root: &Path) -> Vec<u32> {
        let atom_path = root.join("sys/devices/cpu_atom/cpus");
        if let Ok(content) = fs::read_to_string(atom_path) {
            parse_cpu_range(content.trim())
        } else {
            Vec::new()
        }
    }

    pub fn sysfs_root(&self) -> &Path {
        &self.sysfs_root
    }

    /// Returns discovered E-core CPU IDs.
    pub fn e_core_ids(&self) -> &[u32] {
        &self.e_cores
    }

    /// Returns discovered policy paths.
    pub fn policy_paths(&self) -> &[PathBuf] {
        &self.policies
    }

    /// Returns discovered RAPL paths.
    pub fn rapl_paths(&self) -> &[PathBuf] {
        &self.rapl_paths
    }
}

#[async_trait]
impl HardwareProvider for LinuxCpuProvider {
    fn descriptor(&self) -> ProviderDescriptor {
        let mut caps = vec![
            Capability::new(
                CapabilityKind::CpuMaxFrequency,
                AccessMode::ReadWrite,
                "Scaling maximum clock frequency in MHz",
            ),
            Capability::new(
                CapabilityKind::CpuGovernor,
                AccessMode::ReadWrite,
                "CPU frequency scaling governor",
            ),
            Capability::new(
                CapabilityKind::CpuEnergyPerformancePreference,
                AccessMode::ReadWrite,
                "Hardware autonomous energy performance preference hint",
            ),
            Capability::new(
                CapabilityKind::CpuTurboBoost,
                AccessMode::ReadWrite,
                "Global CPU turbo boost toggle",
            ),
        ];

        if !self.rapl_paths.is_empty() {
            caps.push(Capability::new(
                CapabilityKind::CpuPackagePowerPl1,
                AccessMode::ReadWrite,
                "RAPL PL1 sustained package power limit in Watts",
            ));
            caps.push(Capability::new(
                CapabilityKind::CpuPackagePowerPl2,
                AccessMode::ReadWrite,
                "RAPL PL2 burst package power limit in Watts",
            ));
        }

        if !self.e_cores.is_empty() {
            caps.push(Capability::new(
                CapabilityKind::CpuCoreOnlineOffline,
                AccessMode::ReadWrite,
                "Intel Hybrid Architecture E-core dynamic hotplug",
            ));
        }

        ProviderDescriptor::new("linux-cpu", "Linux CPU Provider", caps)
    }

    async fn probe(&self) -> HardwareResult<bool> {
        Ok(!self.policies.is_empty())
    }
}

#[async_trait]
impl CpuProvider for LinuxCpuProvider {
    async fn get_frequencies(&self) -> HardwareResult<Vec<u32>> {
        let mut freqs = Vec::with_capacity(self.policies.len());
        for p in &self.policies {
            let cur_path = p.join("scaling_cur_freq");
            let alt_path = p.join("cpuinfo_cur_freq");
            let s = fs::read_to_string(&cur_path).or_else(|_| fs::read_to_string(&alt_path));

            if let Ok(content) = s {
                if let Ok(khz) = content.trim().parse::<u32>() {
                    freqs.push(khz / 1000);
                    continue;
                }
            }
            // Fallback: scaling_max_freq
            if let Ok(max_content) = fs::read_to_string(p.join("scaling_max_freq")) {
                if let Ok(khz) = max_content.trim().parse::<u32>() {
                    freqs.push(khz / 1000);
                    continue;
                }
            }
            freqs.push(0);
        }
        Ok(freqs)
    }

    async fn set_max_frequency(&self, mhz: u32) -> HardwareResult<()> {
        let valid_clock = SafeCpuClock::validate(mhz, SafeCpuClock::ABSOLUTE_MAX_MHZ)
            .map_err(HardwareError::Validation)?;
        let khz = valid_clock.as_mhz() * 1000;
        let khz_str = khz.to_string();

        for p in &self.policies {
            let target = p.join("scaling_max_freq");
            fs::write(&target, &khz_str).map_err(HardwareError::Io)?;
        }
        Ok(())
    }

    async fn set_governor(&self, governor: &str) -> HardwareResult<()> {
        for p in &self.policies {
            let target = p.join("scaling_governor");
            fs::write(&target, governor).map_err(HardwareError::Io)?;
        }
        Ok(())
    }

    async fn get_energy_performance_preference(&self) -> HardwareResult<String> {
        if let Some(p) = self.policies.first() {
            let path = p.join("energy_performance_preference");
            if path.exists() {
                return fs::read_to_string(path)
                    .map(|s| s.trim().to_string())
                    .map_err(HardwareError::Io);
            }
        }
        Ok("unsupported".into())
    }

    async fn set_energy_performance_preference(&self, epp: &str) -> HardwareResult<()> {
        let mut written = false;
        for p in &self.policies {
            let target = p.join("energy_performance_preference");
            if target.exists() {
                fs::write(&target, epp).map_err(HardwareError::Io)?;
                written = true;
            }
        }
        if !written {
            debug!("energy_performance_preference not supported on current cpufreq driver");
        }
        Ok(())
    }

    async fn set_turbo_enabled(&self, enabled: bool) -> HardwareResult<()> {
        let intel_pstate = self
            .sysfs_root
            .join("sys/devices/system/cpu/intel_pstate/no_turbo");
        if intel_pstate.exists() {
            let val = if enabled { "0" } else { "1" };
            return fs::write(intel_pstate, val).map_err(HardwareError::Io);
        }

        let amd_boost = self
            .sysfs_root
            .join("sys/devices/system/cpu/amd_pstate/cpb_boost");
        if amd_boost.exists() {
            let val = if enabled { "1" } else { "0" };
            return fs::write(amd_boost, val).map_err(HardwareError::Io);
        }

        let legacy_boost = self.sysfs_root.join("sys/devices/system/cpu/cpufreq/boost");
        if legacy_boost.exists() {
            let val = if enabled { "1" } else { "0" };
            return fs::write(legacy_boost, val).map_err(HardwareError::Io);
        }

        warn!("No known turbo/boost control sysfs interface detected");
        Ok(())
    }

    async fn set_power_limits_watts(&self, pl1: u32, pl2: u32) -> HardwareResult<()> {
        if self.rapl_paths.is_empty() {
            return Err(HardwareError::UnsupportedCapability(
                CapabilityKind::CpuPackagePowerPl1,
            ));
        }

        let pl1_validated = SafeWatts::validate(pl1).map_err(HardwareError::Validation)?;
        let pl2_validated = SafeWatts::validate(pl2).map_err(HardwareError::Validation)?;

        let pl1_uw = (pl1_validated.as_watts() as u64) * 1_000_000;
        let pl2_uw = (pl2_validated.as_watts() as u64) * 1_000_000;

        for domain in &self.rapl_paths {
            let enabled_file = domain.join("enabled");
            if enabled_file.exists() {
                let _ = fs::write(enabled_file, "1");
            }

            let c0 = domain.join("constraint_0_power_limit_uw");
            if c0.exists() {
                fs::write(&c0, pl1_uw.to_string()).map_err(HardwareError::Io)?;
            }

            let c1 = domain.join("constraint_1_power_limit_uw");
            if c1.exists() {
                fs::write(&c1, pl2_uw.to_string()).map_err(HardwareError::Io)?;
            }
        }

        Ok(())
    }

    async fn get_package_power_watts(&self) -> HardwareResult<f32> {
        let domain = match self.rapl_paths.first() {
            Some(d) => d,
            None => return Ok(0.0),
        };

        let energy_path = domain.join("energy_uj");
        let content = match fs::read_to_string(&energy_path) {
            Ok(c) => c,
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(HardwareError::PermissionDenied(format!(
                    "Cannot read RAPL energy counter: {}",
                    energy_path.display()
                )));
            }
            Err(_) => return Ok(0.0),
        };

        let current_uj = match content.trim().parse::<u64>() {
            Ok(uj) => uj,
            Err(_) => return Ok(0.0),
        };

        let mut state = self
            .energy_state
            .lock()
            .map_err(|_| HardwareError::Internal("Energy state mutex poisoned".into()))?;

        let now = Instant::now();
        let elapsed_us = now.duration_since(state.last_time).as_micros() as f32;

        let power_w = if elapsed_us > 0.0 && state.last_uj > 0 {
            let delta_uj = if current_uj >= state.last_uj {
                (current_uj - state.last_uj) as f32
            } else {
                ((state.max_range_uj.saturating_sub(state.last_uj)) + current_uj) as f32
            };
            delta_uj / elapsed_us
        } else {
            0.0
        };

        state.last_uj = current_uj;
        state.last_time = now;

        Ok(power_w)
    }

    async fn set_e_cores_online(&self, enabled: bool) -> HardwareResult<()> {
        if self.e_cores.is_empty() {
            return Err(HardwareError::UnsupportedCapability(
                CapabilityKind::CpuCoreOnlineOffline,
            ));
        }

        let val = if enabled { "1" } else { "0" };
        for core in &self.e_cores {
            let path = self
                .sysfs_root
                .join(format!("sys/devices/system/cpu/cpu{}/online", core));
            if path.exists() {
                fs::write(&path, val).map_err(HardwareError::Io)?;
            }
        }
        Ok(())
    }

    async fn get_max_frequency(&self) -> HardwareResult<Option<u32>> {
        if let Some(p) = self.policies.first() {
            let path = p.join("scaling_max_freq");
            if let Ok(content) = fs::read_to_string(path) {
                if let Ok(khz) = content.trim().parse::<u32>() {
                    return Ok(Some(khz / 1000));
                }
            }
        }
        Ok(None)
    }

    async fn get_governor(&self) -> HardwareResult<Option<String>> {
        if let Some(p) = self.policies.first() {
            let path = p.join("scaling_governor");
            if let Ok(content) = fs::read_to_string(path) {
                return Ok(Some(content.trim().to_string()));
            }
        }
        Ok(None)
    }

    async fn get_turbo_enabled(&self) -> HardwareResult<Option<bool>> {
        let intel_pstate = self
            .sysfs_root
            .join("sys/devices/system/cpu/intel_pstate/no_turbo");
        if intel_pstate.exists() {
            if let Ok(c) = fs::read_to_string(intel_pstate) {
                return Ok(Some(c.trim() == "0"));
            }
        }
        let amd_boost = self
            .sysfs_root
            .join("sys/devices/system/cpu/amd_pstate/cpb_boost");
        if amd_boost.exists() {
            if let Ok(c) = fs::read_to_string(amd_boost) {
                return Ok(Some(c.trim() == "1"));
            }
        }
        let legacy_boost = self.sysfs_root.join("sys/devices/system/cpu/cpufreq/boost");
        if legacy_boost.exists() {
            if let Ok(c) = fs::read_to_string(legacy_boost) {
                return Ok(Some(c.trim() == "1"));
            }
        }
        Ok(None)
    }

    async fn get_power_limits_watts(&self) -> HardwareResult<Option<(u32, u32)>> {
        if let Some(domain) = self.rapl_paths.first() {
            let c0 = domain.join("constraint_0_power_limit_uw");
            let c1 = domain.join("constraint_1_power_limit_uw");
            let pl1 = fs::read_to_string(c0)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|uw| (uw / 1_000_000) as u32);
            let pl2 = fs::read_to_string(c1)
                .ok()
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|uw| (uw / 1_000_000) as u32);
            if let (Some(p1), Some(p2)) = (pl1, pl2) {
                return Ok(Some((p1, p2)));
            }
        }
        Ok(None)
    }

    async fn get_e_cores_online(&self) -> HardwareResult<Option<bool>> {
        if let Some(&first_core) = self.e_cores.first() {
            let path = self
                .sysfs_root
                .join(format!("sys/devices/system/cpu/cpu{first_core}/online"));
            if let Ok(c) = fs::read_to_string(path) {
                return Ok(Some(c.trim() == "1"));
            }
        }
        Ok(None)
    }
}

/// Parses CPU range expression like "0-3,7,12-19" into explicit CPU indices.
pub fn parse_cpu_range(range_str: &str) -> Vec<u32> {
    let mut cpus = Vec::new();
    for part in range_str.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((start_str, end_str)) = trimmed.split_once('-') {
            if let (Ok(s), Ok(e)) = (
                start_str.trim().parse::<u32>(),
                end_str.trim().parse::<u32>(),
            ) {
                for c in s..=e {
                    cpus.push(c);
                }
            }
        } else if let Ok(c) = trimmed.parse::<u32>() {
            cpus.push(c);
        }
    }
    cpus.sort_unstable();
    cpus.dedup();
    cpus
}
