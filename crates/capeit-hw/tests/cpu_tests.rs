use std::fs;
use std::thread::sleep;
use std::time::Duration;
use tempfile::tempdir;

use capeit_core::provider::{CpuProvider, HardwareProvider};
use capeit_hw::cpu::{parse_cpu_range, LinuxCpuProvider};

#[tokio::test]
async fn test_cpu_provider_virtual_mock() {
    let dir = tempdir().unwrap();
    let root = dir.path();

    // 1. Setup mock CPUFreq policies: policy0 and policy1
    let policy0 = root.join("sys/devices/system/cpu/cpufreq/policy0");
    let policy1 = root.join("sys/devices/system/cpu/cpufreq/policy1");
    fs::create_dir_all(&policy0).unwrap();
    fs::create_dir_all(&policy1).unwrap();

    fs::write(policy0.join("scaling_cur_freq"), "2500000\n").unwrap();
    fs::write(policy0.join("scaling_max_freq"), "4900000\n").unwrap();
    fs::write(policy0.join("scaling_governor"), "powersave\n").unwrap();
    fs::write(
        policy0.join("energy_performance_preference"),
        "balance_performance\n",
    )
    .unwrap();

    fs::write(policy1.join("scaling_cur_freq"), "1800000\n").unwrap();
    fs::write(policy1.join("scaling_max_freq"), "4900000\n").unwrap();
    fs::write(policy1.join("scaling_governor"), "powersave\n").unwrap();
    fs::write(
        policy1.join("energy_performance_preference"),
        "balance_performance\n",
    )
    .unwrap();

    // 2. Setup mock Dual-RAPL domains: MSR and MMIO
    let rapl_msr = root.join("sys/class/powercap/intel-rapl/intel-rapl:0");
    let rapl_mmio = root.join("sys/class/powercap/intel-rapl-mmio/intel-rapl-mmio:0");
    fs::create_dir_all(&rapl_msr).unwrap();
    fs::create_dir_all(&rapl_mmio).unwrap();

    fs::write(rapl_msr.join("enabled"), "1\n").unwrap();
    fs::write(rapl_msr.join("constraint_0_power_limit_uw"), "55000000\n").unwrap();
    fs::write(rapl_msr.join("constraint_1_power_limit_uw"), "115000000\n").unwrap();
    fs::write(rapl_msr.join("energy_uj"), "1000000\n").unwrap();
    fs::write(rapl_msr.join("max_energy_range_uj"), "262143328850\n").unwrap();

    fs::write(rapl_mmio.join("enabled"), "1\n").unwrap();
    fs::write(rapl_mmio.join("constraint_0_power_limit_uw"), "55000000\n").unwrap();
    fs::write(rapl_mmio.join("constraint_1_power_limit_uw"), "115000000\n").unwrap();

    // 3. Setup mock E-cores and online hotplug files
    let atom_dir = root.join("sys/devices/cpu_atom");
    fs::create_dir_all(&atom_dir).unwrap();
    fs::write(atom_dir.join("cpus"), "12-13\n").unwrap();

    let cpu12_dir = root.join("sys/devices/system/cpu/cpu12");
    let cpu13_dir = root.join("sys/devices/system/cpu/cpu13");
    fs::create_dir_all(&cpu12_dir).unwrap();
    fs::create_dir_all(&cpu13_dir).unwrap();
    fs::write(cpu12_dir.join("online"), "1\n").unwrap();
    fs::write(cpu13_dir.join("online"), "1\n").unwrap();

    // 4. Setup mock Intel P-State turbo
    let pstate_dir = root.join("sys/devices/system/cpu/intel_pstate");
    fs::create_dir_all(&pstate_dir).unwrap();
    fs::write(pstate_dir.join("no_turbo"), "0\n").unwrap();

    // 5. Probe provider with virtual root
    let provider = LinuxCpuProvider::probe_with_root(root).expect("Probe should succeed");
    assert!(provider.probe().await.unwrap());
    assert_eq!(provider.policy_paths().len(), 2);
    assert_eq!(provider.rapl_paths().len(), 2);
    assert_eq!(provider.e_core_ids(), &[12, 13]);

    // Check descriptor
    let desc = provider.descriptor();
    assert_eq!(desc.id, "linux-cpu");
    assert!(desc.capabilities.len() >= 6);

    // 6. Test frequency query
    let freqs = provider.get_frequencies().await.unwrap();
    assert_eq!(freqs, vec![2500, 1800]);

    // 7. Test frequency limit setting (valid clock)
    provider.set_max_frequency(3200).await.unwrap();
    assert_eq!(
        fs::read_to_string(policy0.join("scaling_max_freq"))
            .unwrap()
            .trim(),
        "3200000"
    );
    assert_eq!(
        fs::read_to_string(policy1.join("scaling_max_freq"))
            .unwrap()
            .trim(),
        "3200000"
    );

    // 8. Test SafeCpuClock safety rejection (below 800 MHz or above max)
    assert!(provider.set_max_frequency(400).await.is_err());
    assert!(provider.set_max_frequency(7000).await.is_err());

    // 9. Test governor switching
    provider.set_governor("performance").await.unwrap();
    assert_eq!(
        fs::read_to_string(policy0.join("scaling_governor"))
            .unwrap()
            .trim(),
        "performance"
    );
    assert_eq!(
        fs::read_to_string(policy1.join("scaling_governor"))
            .unwrap()
            .trim(),
        "performance"
    );

    // 10. Test EPP hint reading & writing
    let epp = provider.get_energy_performance_preference().await.unwrap();
    assert_eq!(epp, "balance_performance");
    provider
        .set_energy_performance_preference("power")
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(policy0.join("energy_performance_preference"))
            .unwrap()
            .trim(),
        "power"
    );
    assert_eq!(
        fs::read_to_string(policy1.join("energy_performance_preference"))
            .unwrap()
            .trim(),
        "power"
    );

    // 11. Test Turbo boost toggling
    provider.set_turbo_enabled(false).await.unwrap();
    assert_eq!(
        fs::read_to_string(pstate_dir.join("no_turbo"))
            .unwrap()
            .trim(),
        "1"
    );
    provider.set_turbo_enabled(true).await.unwrap();
    assert_eq!(
        fs::read_to_string(pstate_dir.join("no_turbo"))
            .unwrap()
            .trim(),
        "0"
    );

    // 12. Test Dual-RAPL powercap enforcement (PL1 and PL2)
    provider.set_power_limits_watts(45, 95).await.unwrap();
    // MSR domain
    assert_eq!(
        fs::read_to_string(rapl_msr.join("constraint_0_power_limit_uw"))
            .unwrap()
            .trim(),
        "45000000"
    );
    assert_eq!(
        fs::read_to_string(rapl_msr.join("constraint_1_power_limit_uw"))
            .unwrap()
            .trim(),
        "95000000"
    );
    // MMIO domain
    assert_eq!(
        fs::read_to_string(rapl_mmio.join("constraint_0_power_limit_uw"))
            .unwrap()
            .trim(),
        "45000000"
    );
    assert_eq!(
        fs::read_to_string(rapl_mmio.join("constraint_1_power_limit_uw"))
            .unwrap()
            .trim(),
        "95000000"
    );

    // 13. Test RAPL live socket power calculation via differential energy_uj sampling
    // First sample establishes baseline
    let _ = provider.get_package_power_watts().await.unwrap();
    sleep(Duration::from_millis(50));
    // Simulate energy counter increment (e.g. 5 Joules = 5_000_000 uJ)
    fs::write(rapl_msr.join("energy_uj"), "6000000\n").unwrap();
    let power_w = provider.get_package_power_watts().await.unwrap();
    // 5 Joules over ~50ms is ~100 Watts
    assert!(
        power_w > 50.0 && power_w < 150.0,
        "Expected ~100W, got {}W",
        power_w
    );

    // 14. Test E-core hotplugging
    provider.set_e_cores_online(false).await.unwrap();
    assert_eq!(
        fs::read_to_string(cpu12_dir.join("online")).unwrap().trim(),
        "0"
    );
    assert_eq!(
        fs::read_to_string(cpu13_dir.join("online")).unwrap().trim(),
        "0"
    );

    provider.set_e_cores_online(true).await.unwrap();
    assert_eq!(
        fs::read_to_string(cpu12_dir.join("online")).unwrap().trim(),
        "1"
    );
    assert_eq!(
        fs::read_to_string(cpu13_dir.join("online")).unwrap().trim(),
        "1"
    );
}

#[test]
fn test_parse_cpu_range() {
    assert_eq!(parse_cpu_range("0-3"), vec![0, 1, 2, 3]);
    assert_eq!(
        parse_cpu_range("12-19"),
        vec![12, 13, 14, 15, 16, 17, 18, 19]
    );
    assert_eq!(parse_cpu_range("0,2,4-6,9"), vec![0, 2, 4, 5, 6, 9]);
    assert_eq!(parse_cpu_range(""), Vec::<u32>::new());
}

#[tokio::test]
async fn test_cpu_provider_live_host_readonly() {
    if let Ok(provider) = LinuxCpuProvider::probe() {
        assert!(provider.probe().await.unwrap());
        let freqs = provider.get_frequencies().await.unwrap();
        assert!(
            !freqs.is_empty(),
            "Live system should report CPU frequencies"
        );
        println!(
            "Live CPU frequencies (MHz): {:?}",
            &freqs[..freqs.len().min(4)]
        );

        let epp = provider.get_energy_performance_preference().await.unwrap();
        println!("Live CPU EPP: {}", epp);

        let desc = provider.descriptor();
        println!("Live CPU provider descriptor: {:?}", desc);
    }
}
