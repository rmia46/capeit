# CapeIt 1.0 — Automated Testing & Quality Assurance Strategy

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Executive Summary & Audit of Current Test Deficits

An audit of CapeIt v0.2.8 reveals **0 automated tests** across the workspace:
- 0 unit tests in `capeit-common`
- 0 unit or integration tests in `capeitd`
- 0 tests in `capeit-gui`
- 0 mock harnesses for hardware interfaces

Hardware management software running as root requires rigorous automated verification. A software bug in power or thermal actuation could cause system freezes or hardware instability.

**CapeIt 1.0 Testing Strategy:** Establish a **three-tier testing pyramid**:
1. **Tier 1: Fast Unit Tests & Property-Based Tests** (Zero privileges, runs in CI/CD).
2. **Tier 2: Mock Hardware & Mock Sysfs Integration Tests** (Virtual filesystem trees via `tempfile`).
3. **Tier 3: End-to-End Daemon Socket Tests** (Ephemeral Unix Domain Sockets, credential testing, framing stress).

```mermaid
flowchart TD
    subgraph Pyramid [Testing Strategy Pyramid]
        T1["Tier 1: Unit & Property Tests\n• Codec roundtrips\n• Boundary validators (SafeCpuClock, SafeWatts)\n• Profile serialization\n• Fast, 100% in-memory, no root"]
        T2["Tier 2: Mock Hardware & Virtual Sysfs\n• TempDir virtual /sys trees\n• MockCpuProvider & MockGpuProvider\n• Rollback stack transaction verification"]
        T3["Tier 3: End-to-End Daemon IPC Tests\n• Ephemeral sockets (/tmp/test-$PID.sock)\n• Multi-client framing stress tests\n• SO_PEERCRED authentication checks"]
    end

    T1 --> T2 --> T3
```

---

## 2. Tier 1: Unit & Property-Based Testing

### 2.1 Codec Roundtrip Verification
Verify that length-delimited encoding and decoding handles fragmented byte chunks, coalesced messages, and large frames correctly:

```rust
// crates/capeit-proto/tests/codec_tests.rs
use bytes::BytesMut;
use tokio_util::codec::{Decoder, Encoder};
use capeit_proto::codec::CapeitCodec;
use capeit_proto::messages::{ClientMessage, RequestEnvelope, Command};

#[test]
fn test_length_delimited_codec_roundtrip() {
    let mut codec = CapeitCodec::new();
    let mut buffer = BytesMut::new();

    let msg = ClientMessage::Request(RequestEnvelope {
        request_id: 42,
        command: Command::SetCpuMaxClock { mhz: 3200 },
    });

    // Encode
    // Verify length prefix and JSON payload
}

#[test]
fn test_fragmented_delivery() {
    // Deliver 1 byte at a time to ensure Decoder returns Ok(None) until complete frame arrives
}
```

### 2.2 Property-Based Safety Clamping (`proptest`)
Use `proptest` to verify that no combination of arbitrary integer inputs can produce an invalid `SafeCpuClock` or `SafeWatts`:

```rust
// crates/capeit-core/tests/safety_proptests.rs
use proptest::prelude::*;
use capeit_core::safety::{SafeCpuClock, SafeWatts};

proptest! {
    #[test]
    fn test_cpu_clock_clamping(raw_mhz in 0u32..10_000, hw_max in 1_000u32..6_000) {
        let result = SafeCpuClock::validate(raw_mhz, hw_max);
        if raw_mhz < SafeCpuClock::ABSOLUTE_MIN_MHZ || raw_mhz > hw_max.min(SafeCpuClock::ABSOLUTE_MAX_MHZ) {
            prop_assert!(result.is_err());
        } else {
            prop_assert!(result.is_ok());
            prop_assert_eq!(result.unwrap().as_mhz(), raw_mhz);
        }
    }
}
```

---

## 3. Tier 2: Mock Hardware & Virtual Sysfs Integration

### 3.1 Virtual Sysfs Testing via `tempfile`
Verify that `LinuxCpuProvider` and `LinuxBatteryProvider` correctly discover nodes, parse integers, and write sysfs values without touching real host hardware:

```rust
// crates/capeit-hw/tests/virtual_sysfs_tests.rs
use std::fs;
use tempfile::tempdir;

#[test]
fn test_rapl_parsing_and_writing() {
    let dir = tempdir().unwrap();
    let rapl = dir.path().join("intel-rapl:0");
    fs::create_dir_all(&rapl).unwrap();

    fs::write(rapl.join("constraint_0_name"), "long_term\n").unwrap();
    fs::write(rapl.join("constraint_0_power_limit_uw"), "35000000\n").unwrap();
    fs::write(rapl.join("enabled"), "1\n").unwrap();

    // Point test harness to virtual sysfs path and verify PL1 write
}
```

### 3.2 Mock Rollback Stack Verification
Simulate an actuation failure on the GPU driver and assert that the CPU frequencies and power limits are restored to their prior values:

```rust
// crates/capeitd/tests/rollback_tests.rs
#[tokio::test]
async fn test_profile_application_rollback_on_gpu_failure() {
    // Initialize mock registry with FailingGpuProvider
    // Execute apply_profile_transactional
    // Assert result is Err
    // Assert prior CPU state was re-applied
}
```

---

## 4. Tier 3: End-to-End Daemon Socket Integration

### 4.1 Ephemeral Socket Test Harness
1. Spawn `capeitd` configured to bind to a unique socket path: `/tmp/capeit-test-$PID-$RAND.sock`.
2. Connect `capeit-cli` and issue `capeit status --json`.
3. Assert that status returns valid JSON matching the schema.
4. Exercise concurrent connections: 50 clients subscribing to telemetry streams simultaneously without socket drops or deadlocks.
5. Terminate daemon and verify clean socket file removal.
