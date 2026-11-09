use crate::error::ValidationError;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::ops::Deref;

/// A validated CPU clock frequency in MHz, strictly enforced within [800, 6200] MHz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SafeCpuClock(u32);

impl SafeCpuClock {
    pub const ABSOLUTE_MIN_MHZ: u32 = 800;
    pub const ABSOLUTE_MAX_MHZ: u32 = 6200;

    /// Validates requested clock against absolute bounds and the hardware maximum frequency.
    pub fn validate(requested: u32, hardware_max: u32) -> Result<Self, ValidationError> {
        let ceiling = hardware_max.min(Self::ABSOLUTE_MAX_MHZ);
        if requested < Self::ABSOLUTE_MIN_MHZ {
            return Err(ValidationError::BelowMinimum {
                value: requested,
                min: Self::ABSOLUTE_MIN_MHZ,
            });
        }
        if requested > ceiling {
            return Err(ValidationError::ExceedsCeiling {
                value: requested,
                max: ceiling,
            });
        }
        Ok(Self(requested))
    }

    /// Clamps requested clock into safe operating boundaries [ABSOLUTE_MIN_MHZ, min(hardware_max, ABSOLUTE_MAX_MHZ)].
    pub fn clamp(requested: u32, hardware_max: u32) -> Self {
        let ceiling = hardware_max.clamp(Self::ABSOLUTE_MIN_MHZ, Self::ABSOLUTE_MAX_MHZ);
        let clamped = requested.clamp(Self::ABSOLUTE_MIN_MHZ, ceiling);
        Self(clamped)
    }

    /// Returns the raw frequency value in MHz.
    pub fn as_mhz(&self) -> u32 {
        self.0
    }
}

impl Deref for SafeCpuClock {
    type Target = u32;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<SafeCpuClock> for u32 {
    fn from(val: SafeCpuClock) -> Self {
        val.0
    }
}

impl fmt::Display for SafeCpuClock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} MHz", self.0)
    }
}

/// A validated package power limit in Watts, strictly bounded within [10, 250] W.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SafeWatts(u32);

impl SafeWatts {
    pub const MIN_W: u32 = 10;
    pub const MAX_W: u32 = 250;

    /// Validates requested wattage against absolute safe bounds [10, 250] W.
    pub fn validate(watts: u32) -> Result<Self, ValidationError> {
        if !(Self::MIN_W..=Self::MAX_W).contains(&watts) {
            return Err(ValidationError::OutOfRange {
                value: watts,
                min: Self::MIN_W,
                max: Self::MAX_W,
            });
        }
        Ok(Self(watts))
    }

    /// Clamps requested wattage into safe range [10, 250] W.
    pub fn clamp(watts: u32) -> Self {
        Self(watts.clamp(Self::MIN_W, Self::MAX_W))
    }

    /// Returns the raw wattage value in Watts.
    pub fn as_watts(&self) -> u32 {
        self.0
    }
}

impl Deref for SafeWatts {
    type Target = u32;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<SafeWatts> for u32 {
    fn from(val: SafeWatts) -> Self {
        val.0
    }
}

impl fmt::Display for SafeWatts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} W", self.0)
    }
}
