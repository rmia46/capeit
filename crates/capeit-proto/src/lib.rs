//! Length-delimited framing codec, strongly-typed RPC command envelopes,
//! and IPC wire schemas for communication between CapeIt clients and the daemon.

pub mod codec;
pub mod error;
pub mod messages;

pub use codec::{CapeitClientCodec, CapeitCodec, LENGTH_FIELD_LENGTH, MAX_FRAME_LENGTH};
pub use error::{IpcError, IpcResult};
pub use messages::{
    AlertSeverity, ClientMessage, Command, CommandOutput, DaemonMessage, RequestEnvelope,
};
