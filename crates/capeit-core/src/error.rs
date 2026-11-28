use crate::provider::CapabilityKind;
use std::io;
use thiserror::Error;

/// Error types occurring during hardware operations or discovery.
#[derive(Error, Debug)]
pub enum HardwareError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Sensor not found: {0}")]
    SensorNotFound(String),

    #[error("Driver error: {0}")]
    DriverError(String),

    #[error("Unsupported capability: {0:?}")]
    UnsupportedCapability(CapabilityKind),

    #[error("Unsupported operation: {0}")]
    Unsupported(String),

    #[error("Validation error: {0}")]
    Validation(#[from] ValidationError),

    #[error("Device or resource not found: {0}")]
    NotFound(String),

    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    #[error("Device is suspended (low-power state)")]
    DeviceSuspended,

    #[error("Internal hardware error: {0}")]
    Internal(String),
}

/// Errors triggered when boundary or safety validation checks fail.
#[derive(Error, Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    #[error("Value {value} is below minimum allowed {min}")]
    BelowMinimum { value: u32, min: u32 },

    #[error("Value {value} exceeds ceiling {max}")]
    ExceedsCeiling { value: u32, max: u32 },

    #[error("Value {value} is out of safe range [{min}, {max}]")]
    OutOfRange { value: u32, min: u32, max: u32 },

    #[error("Validation error: {0}")]
    Custom(String),
}

/// Specialized Result alias for hardware operations.
pub type HardwareResult<T> = Result<T, HardwareError>;
