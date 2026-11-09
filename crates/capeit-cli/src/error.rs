use thiserror::Error;

/// Standardized CLI errors with exit code mapping according to CLI Specification:
/// 0 = Success
/// 1 = Generic Error (internal daemon fault, generic I/O)
/// 2 = Validation Error (hardware limits, safety violations, out of bounds)
/// 3 = Permission Denied (unauthorized, polkit rejection, socket permission)
/// 4 = Daemon Unreachable (cannot connect to socket or socket does not exist)
/// 5 = Hardware Unsupported (OEM or motherboard unsupported feature)
#[derive(Debug, Error)]
pub enum CliError {
    #[error("{0}")]
    General(String),

    #[error("Validation error: {0}")]
    ValidationError(String),

    #[error("Permission denied: {0}")]
    PermissionDenied(String),

    #[error("Daemon unreachable: {0}")]
    DaemonUnreachable(String),

    #[error("Hardware unsupported: {0}")]
    HardwareUnsupported(String),
}

impl CliError {
    pub fn exit_code(&self) -> i32 {
        match self {
            CliError::General(_) => 1,
            CliError::ValidationError(_) => 2,
            CliError::PermissionDenied(_) => 3,
            CliError::DaemonUnreachable(_) => 4,
            CliError::HardwareUnsupported(_) => 5,
        }
    }

    pub fn from_daemon_error(err: impl Into<String>) -> Self {
        let msg = err.into();
        let lower = msg.to_lowercase();
        if lower.contains("permission")
            || lower.contains("denied")
            || lower.contains("unauthorized")
            || lower.contains("tier2")
        {
            CliError::PermissionDenied(msg)
        } else if lower.contains("validation")
            || lower.contains("safety")
            || lower.contains("out of range")
            || lower.contains("invalid")
            || lower.contains("exceeds")
            || lower.contains("below minimum")
        {
            CliError::ValidationError(msg)
        } else if lower.contains("unsupported") || lower.contains("not available") {
            CliError::HardwareUnsupported(msg)
        } else {
            CliError::General(msg)
        }
    }

    pub fn from_io_error(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused => {
                CliError::DaemonUnreachable(format!("Could not connect to CapeIt daemon: {err}"))
            }
            std::io::ErrorKind::PermissionDenied => {
                CliError::PermissionDenied(format!("Access to CapeIt socket denied: {err}"))
            }
            _ => CliError::General(format!("I/O error: {err}")),
        }
    }
}

impl From<std::io::Error> for CliError {
    fn from(err: std::io::Error) -> Self {
        Self::from_io_error(err)
    }
}

impl From<serde_json::Error> for CliError {
    fn from(err: serde_json::Error) -> Self {
        CliError::General(format!("JSON serialization error: {err}"))
    }
}

impl From<capeit_core::error::HardwareError> for CliError {
    fn from(err: capeit_core::error::HardwareError) -> Self {
        match err {
            capeit_core::error::HardwareError::Validation(v) => {
                CliError::ValidationError(v.to_string())
            }
            capeit_core::error::HardwareError::PermissionDenied(msg) => {
                CliError::PermissionDenied(msg)
            }
            capeit_core::error::HardwareError::UnsupportedCapability(k) => {
                CliError::HardwareUnsupported(format!("Unsupported capability: {k:?}"))
            }
            _ => CliError::General(err.to_string()),
        }
    }
}

impl From<capeit_core::error::ValidationError> for CliError {
    fn from(err: capeit_core::error::ValidationError) -> Self {
        CliError::ValidationError(err.to_string())
    }
}
