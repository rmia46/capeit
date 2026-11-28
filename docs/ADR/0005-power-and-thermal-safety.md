# ADR 0005: Laptop Power Optimization & Thermal Safety Safeguards

## Status
Accepted

## Context
Mobile Linux hardware management presents unique physical constraints:
1. Continuous polling of discrete GPUs wakes them from low-power Runtime D3 (D3cold), wasting 10W–25W of continuous battery power.
2. Direct raw Embedded Controller (EC) register poking (via legacy port `0x62`/`0x66` or `/dev/ec`) introduces race conditions with the kernel ACPI EC driver, risking soft-lockups and thermal runaway.
3. Voltage undervolting is locked by default on 90%+ modern laptops (Plundervolt microcode mitigations, Intel Undervolt Protection / UVP).

## Decision
1. **Zero-Wakeup Polling State Machine:** Before polling discrete GPUs, inspect `/sys/bus/pci/devices/<BUS>/power/runtime_status`. If `suspended`, bypass all driver calls and return cached/zero stats (`[SUSPENDED]`, 0 MHz, 0W).
2. **Tiered Thermal Actuation:**
   - Prioritize ACPI `platform_profile` as the foundational, OEM-calibrated cooling and power envelope control.
   - Restrict direct fan control to verified kernel platform drivers (`asus-nb-wmi`, `thinkpad_acpi`).
   - If model-specific EC overrides are enabled, require an active hardware watchdog lease (5-second timeout) and emergency thermal failsafe (auto-release if silicon > 85°C).
3. **Dual-RAPL Power Capping:** Simultaneously enforce PL1/PL2 power limits across both MSR (`intel-rapl:0`) and MMIO (`intel-rapl-mmio:0`) powercap trees.

## Consequences
- **Positive:** Restores full 8-10 hour battery life on hybrid laptops; guarantees thermal safety without dangerous uncoordinated EC port writes.
- **Negative:** Direct manual fan curves remain unavailable on laptop models lacking an upstream kernel platform driver.
