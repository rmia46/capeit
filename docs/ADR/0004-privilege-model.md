# ADR 0004: Privilege Model, Peer Authentication & Socket Security

## Status
Accepted

## Context
In CapeIt v0.2.8, the root daemon opened `/tmp/capeit.sock` with world-writable `0666` permissions without verifying client identity. Any unprivileged process or browser sandbox exploit could issue hardware commands, alter CPU/GPU clocks, or rewrite system configuration files.

## Decision
1. Relocate the Unix Domain Socket to `/run/capeit/capeit.sock` managed by systemd (`RuntimeDirectory=capeit`).
2. Restrict file permissions to `0660` owned by `root:capeit`.
3. Enforce **Peer Credential Verification (`SO_PEERCRED`)** on every socket connection via kernel `getsockopt` to verify the caller's real UID, GID, and PID.
4. Implement a two-tier authorization model:
   - Tier 1 (Read-Only: Telemetry, Capabilities): Permitted to any member of the `capeit` group.
   - Tier 2 (Hardware Modifications: Clock limits, RAPL power caps, profile enforcement): Restricted to `root` or authenticated via PolicyKit (`org.capeit.hardware.control`).
5. Harden `capeitd.service` to drop full root capabilities, retaining only `CAP_SYS_ADMIN` and `CAP_SYS_RAWIO`, with strict filesystem protections (`ProtectSystem=strict`, `PrivateTmp=true`).

## Consequences
- **Positive:** Closes critical local privilege escalation and denial-of-service vulnerabilities; complies with modern Linux desktop security standards.
- **Negative:** Requires users to be added to the `capeit` group or configure Polkit.
