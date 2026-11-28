use capeit_core::error::ValidationError;
use capeit_core::safety::{SafeCpuClock, SafeWatts};
use proptest::prelude::*;

#[test]
fn test_safe_cpu_clock_valid() {
    let clock = SafeCpuClock::validate(2400, 4800).expect("valid clock");
    assert_eq!(clock.as_mhz(), 2400);
    assert_eq!(*clock, 2400);
    assert_eq!(format!("{}", clock), "2400 MHz");
}

#[test]
fn test_safe_cpu_clock_below_minimum() {
    let err = SafeCpuClock::validate(799, 4800).unwrap_err();
    assert_eq!(
        err,
        ValidationError::BelowMinimum {
            value: 799,
            min: SafeCpuClock::ABSOLUTE_MIN_MHZ,
        }
    );
}

#[test]
fn test_safe_cpu_clock_above_hardware_max() {
    let err = SafeCpuClock::validate(4801, 4800).unwrap_err();
    assert_eq!(
        err,
        ValidationError::ExceedsCeiling {
            value: 4801,
            max: 4800,
        }
    );
}

#[test]
fn test_safe_cpu_clock_above_absolute_max() {
    let err = SafeCpuClock::validate(6201, 7000).unwrap_err();
    assert_eq!(
        err,
        ValidationError::ExceedsCeiling {
            value: 6201,
            max: SafeCpuClock::ABSOLUTE_MAX_MHZ,
        }
    );
}

#[test]
fn test_safe_watts_valid() {
    let watts = SafeWatts::validate(45).expect("valid watts");
    assert_eq!(watts.as_watts(), 45);
    assert_eq!(*watts, 45);
    assert_eq!(format!("{}", watts), "45 W");
}

#[test]
fn test_safe_watts_out_of_range_low() {
    let err = SafeWatts::validate(9).unwrap_err();
    assert_eq!(
        err,
        ValidationError::OutOfRange {
            value: 9,
            min: SafeWatts::MIN_W,
            max: SafeWatts::MAX_W,
        }
    );
}

#[test]
fn test_safe_watts_out_of_range_high() {
    let err = SafeWatts::validate(251).unwrap_err();
    assert_eq!(
        err,
        ValidationError::OutOfRange {
            value: 251,
            min: SafeWatts::MIN_W,
            max: SafeWatts::MAX_W,
        }
    );
}

// Property-based testing
proptest! {
    #[test]
    fn prop_safe_cpu_clock_clamp_always_within_bounds(
        requested in 0u32..10_000,
        hardware_max in 0u32..10_000,
    ) {
        let clamped = SafeCpuClock::clamp(requested, hardware_max);
        let mhz = clamped.as_mhz();

        // Must always be at least absolute minimum (800 MHz)
        prop_assert!(mhz >= SafeCpuClock::ABSOLUTE_MIN_MHZ);

        // Must always be at most absolute maximum (6200 MHz)
        prop_assert!(mhz <= SafeCpuClock::ABSOLUTE_MAX_MHZ);

        // Ceiling is hardware_max clamped to [ABSOLUTE_MIN_MHZ, ABSOLUTE_MAX_MHZ]
        let ceiling = hardware_max.clamp(SafeCpuClock::ABSOLUTE_MIN_MHZ, SafeCpuClock::ABSOLUTE_MAX_MHZ);
        prop_assert!(mhz <= ceiling);
    }

    #[test]
    fn prop_safe_watts_clamp_always_within_bounds(watts in 0u32..10_000) {
        let clamped = SafeWatts::clamp(watts);
        let w = clamped.as_watts();

        prop_assert!(w >= SafeWatts::MIN_W);
        prop_assert!(w <= SafeWatts::MAX_W);
    }

    #[test]
    fn prop_safe_cpu_clock_validate_soundness(
        requested in 800u32..=6200,
        hardware_max in 800u32..=6200,
    ) {
        let res = SafeCpuClock::validate(requested, hardware_max);
        if requested <= hardware_max {
            prop_assert!(res.is_ok());
            prop_assert_eq!(res.unwrap().as_mhz(), requested);
        } else {
            prop_assert!(res.is_err());
        }
    }

    #[test]
    fn prop_safe_watts_validate_soundness(watts in 10u32..=250) {
        let res = SafeWatts::validate(watts);
        prop_assert!(res.is_ok());
        prop_assert_eq!(res.unwrap().as_watts(), watts);
    }
}
