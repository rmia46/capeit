# ADR 0003: IPC Transport, Framing & Streaming Pub-Sub

## Status
Accepted

## Context
CapeIt v0.2.8 read raw byte chunks over `/tmp/capeit.sock` directly into a fixed 16KB stack buffer (`stream.read(&mut buf)`). This approach is fundamentally flawed: stream sockets do not preserve packet boundaries. If a message is split across reads, JSON parsing fails with unexpected EOF; if messages coalesce, subsequent frames are discarded or corrupt. Furthermore, clients polled every second rather than receiving streaming events.

## Decision
1. Standardize on **Length-Delimited Framing** using Tokio's `LengthDelimitedCodec`:
   - Every message is prefixed with a 4-byte big-endian unsigned length header.
   - Fixed 1 MB maximum frame ceiling prevents memory exhaustion.
2. Unify RPC and Pub-Sub Streaming:
   - Clients send `Command` requests and receive typed responses.
   - Clients can issue `SubscribeTelemetry { interval_ms }` to receive real-time `TelemetryBroadcast` frames emitted from a shared `tokio::sync::broadcast` channel.

## Consequences
- **Positive:** Immune to stream fragmentation and chunk coalescing; supports payloads exceeding 16KB; eliminates client-side polling loops; allows instant daemon-pushed alerts.
- **Negative:** Framing adds a 4-byte overhead per frame (negligible).
