use crate::error::IpcError;
use crate::messages::{ClientMessage, DaemonMessage};
use bytes::{Bytes, BytesMut};
use tokio_util::codec::{Decoder, Encoder, LengthDelimitedCodec};

/// 1 MB maximum payload ceiling to protect against unbounded memory allocation.
pub const MAX_FRAME_LENGTH: usize = 1024 * 1024;

/// 4-byte big-endian frame length prefix.
pub const LENGTH_FIELD_LENGTH: usize = 4;

/// Server-side framing codec: decodes incoming `ClientMessage` frames and encodes outgoing `DaemonMessage` frames.
pub struct CapeitCodec {
    inner: LengthDelimitedCodec,
}

impl CapeitCodec {
    /// Creates a new `CapeitCodec` configured with 4-byte length header and 1 MB ceiling.
    pub fn new() -> Self {
        let inner = LengthDelimitedCodec::builder()
            .max_frame_length(MAX_FRAME_LENGTH)
            .length_field_length(LENGTH_FIELD_LENGTH)
            .new_codec();
        Self { inner }
    }

    /// Convenience method to encode a `DaemonMessage` without trait import.
    pub fn encode_daemon(
        &mut self,
        item: DaemonMessage,
        dst: &mut BytesMut,
    ) -> Result<(), IpcError> {
        <Self as Encoder<DaemonMessage>>::encode(self, item, dst)
    }

    /// Convenience method to decode a `ClientMessage` without trait import.
    pub fn decode_client(&mut self, src: &mut BytesMut) -> Result<Option<ClientMessage>, IpcError> {
        <Self as Decoder>::decode(self, src)
    }

    /// Helper to directly decode a `DaemonMessage` using this codec's framing.
    pub fn decode_daemon(&mut self, src: &mut BytesMut) -> Result<Option<DaemonMessage>, IpcError> {
        match self.inner.decode(src).map_err(IpcError::Io)? {
            Some(frame) => {
                let msg = serde_json::from_slice(&frame).map_err(IpcError::Deserialization)?;
                Ok(Some(msg))
            }
            None => Ok(None),
        }
    }
}

impl Default for CapeitCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder<DaemonMessage> for CapeitCodec {
    type Error = IpcError;

    fn encode(&mut self, item: DaemonMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let json = serde_json::to_vec(&item).map_err(IpcError::Serialization)?;
        self.inner
            .encode(Bytes::from(json), dst)
            .map_err(IpcError::Io)
    }
}

impl Encoder<ClientMessage> for CapeitCodec {
    type Error = IpcError;

    fn encode(&mut self, item: ClientMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let json = serde_json::to_vec(&item).map_err(IpcError::Serialization)?;
        self.inner
            .encode(Bytes::from(json), dst)
            .map_err(IpcError::Io)
    }
}

impl Decoder for CapeitCodec {
    type Item = ClientMessage;
    type Error = IpcError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        match self.inner.decode(src).map_err(IpcError::Io)? {
            Some(frame) => {
                let msg = serde_json::from_slice(&frame).map_err(IpcError::Deserialization)?;
                Ok(Some(msg))
            }
            None => Ok(None),
        }
    }
}

/// Client-side framing codec: decodes incoming `DaemonMessage` frames and encodes outgoing `ClientMessage` frames.
pub struct CapeitClientCodec {
    inner: LengthDelimitedCodec,
}

impl CapeitClientCodec {
    /// Creates a new `CapeitClientCodec` configured with 4-byte length header and 1 MB ceiling.
    pub fn new() -> Self {
        let inner = LengthDelimitedCodec::builder()
            .max_frame_length(MAX_FRAME_LENGTH)
            .length_field_length(LENGTH_FIELD_LENGTH)
            .new_codec();
        Self { inner }
    }

    /// Convenience method to encode a `ClientMessage` without trait import.
    pub fn encode_client(
        &mut self,
        item: ClientMessage,
        dst: &mut BytesMut,
    ) -> Result<(), IpcError> {
        <Self as Encoder<ClientMessage>>::encode(self, item, dst)
    }

    /// Convenience method to decode a `DaemonMessage` without trait import.
    pub fn decode_daemon(&mut self, src: &mut BytesMut) -> Result<Option<DaemonMessage>, IpcError> {
        <Self as Decoder>::decode(self, src)
    }
}

impl Default for CapeitClientCodec {
    fn default() -> Self {
        Self::new()
    }
}

impl Encoder<ClientMessage> for CapeitClientCodec {
    type Error = IpcError;

    fn encode(&mut self, item: ClientMessage, dst: &mut BytesMut) -> Result<(), Self::Error> {
        let json = serde_json::to_vec(&item).map_err(IpcError::Serialization)?;
        self.inner
            .encode(Bytes::from(json), dst)
            .map_err(IpcError::Io)
    }
}

impl Decoder for CapeitClientCodec {
    type Item = DaemonMessage;
    type Error = IpcError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        match self.inner.decode(src).map_err(IpcError::Io)? {
            Some(frame) => {
                let msg = serde_json::from_slice(&frame).map_err(IpcError::Deserialization)?;
                Ok(Some(msg))
            }
            None => Ok(None),
        }
    }
}
