use std::io;
use thiserror::Error;

/// IPC protocol, framing, and serialization error variants.
#[derive(Error, Debug)]
pub enum IpcError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[source] serde_json::Error),

    #[error("Deserialization error: {0}")]
    Deserialization(#[source] serde_json::Error),

    #[error("Frame length exceeds limit: {0} bytes")]
    FrameTooLarge(usize),

    #[error("Connection closed unexpectedly")]
    ConnectionClosed,
}

pub type IpcResult<T> = Result<T, IpcError>;
