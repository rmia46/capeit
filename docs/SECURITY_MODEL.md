# CapeIt 1.0 — Security & Privilege Architecture

> **Target Version:** 1.0.0  
> **Status:** Approved Specification  
> **Author:** CapeIt Architecture Team  

---

## 1. Threat Model & Audit of Current Vulnerabilities

CapeIt v0.2.8 exhibits **critical security vulnerabilities**:
1. **World-Writable Root Socket:** The daemon opens `/tmp/capeit.sock` with permissions `0666`. Any unprivileged process or browser sandbox exploit can write JSON commands to alter system frequencies, power caps, and modify `/etc/intel-undervolt.conf`.
2. **Symlink Race in `/tmp`:** Placing Unix sockets in `/tmp` exposes the daemon to symlink pre-creation attacks and arbitrary file overrides.
3. **Missing Input Validation:** Handlers pass raw integer parameters directly to hardware execution functions without clamping or sanity checking.

CapeIt 1.0 establishes an ironclad security architecture.

```mermaid
flowchart TD
    Client["Client Process (CLI / GUI)"] --> Connect["Connect: /run/capeit/capeit.sock"]
    Connect --> PeerAuth{"Kernel SO_PEERCRED Check\nVerify UID, GID, PID"}
    PeerAuth -->|Not in 'capeit' group & UID != 0| Deny["Drop Connection (Permission Denied)"]
    PeerAuth -->|Authorized Peer| FrameCheck{"LengthDelimitedCodec\nFrame <= 1MB"}
    FrameCheck -->|Malformed / Too Large| Close["Disconnect Malicious Client"]
    FrameCheck -->|Valid Frame| OpType{"Operation Category"}
    OpType -->|Read-Only (Telemetry / Capabilities)| Allow["Execute & Stream Telemetry"]
    OpType -->|Hardware Modification (Apply Profile / Clock / Power)| PrivCheck{"Caller Privilege Check\nUID == 0 or Polkit Auth"}
    PrivCheck -->|Authorized| BoundsCheck{"Validate Boundary Constraints\nSafeCpuClock / SafeWatts"}
    PrivCheck -->|Unauthorized| PolkitPrompt["Request Polkit: org.capeit.hardware.control"]
    BoundsCheck -->|Out of Range| Reject["Reject with ValidationError"]
    BoundsCheck -->|Within Range| Hardware["Apply Hardware Change with Rollback Stack"]
```

---

## 2. Socket Location, Ownership & Permissions

- **Path:** `/run/capeit/capeit.sock` (created under a dedicated systemd-managed runtime directory via `RuntimeDirectory=capeit`).
- **Owner:** `root:capeit`.
- **Permissions:** `0660` (`rw-rw----`).
- **Access Rule:** Only the `root` user and members of the dedicated `capeit` local group can open the socket.
- **Sysusers Definition:**
  ```ini
  # /usr/lib/sysusers.d/capeit.conf
  g capeit - -
  ```

---

## 3. Peer Credential Authentication (`SO_PEERCRED`)

On Linux, the kernel provides tamper-proof caller authentication over Unix Domain Sockets via the `SO_PEERCRED` socket option:
- When a client connects, `capeitd` immediately invokes `getsockopt(fd, SOL_SOCKET, SO_PEERCRED, ...)`.
- The kernel returns the authentic `struct ucred` containing:
  - `pid`: Process ID of the connecting client.
  - `uid`: Real User ID.
  - `gid`: Real Group ID.
- This identity cannot be spoofed by userspace software.

```rust
// crates/capeitd/src/security.rs
use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use std::os::unix::io::AsRawFd;
use tokio::net::UnixStream;

#[derive(Debug, Clone, Copy)]
pub struct PeerIdentity {
    pub pid: i32,
    pub uid: u32,
    pub gid: u32,
}

pub fn authenticate_peer(stream: &UnixStream) -> Result<PeerIdentity, std::io::Error> {
    let fd = stream.as_raw_fd();
    let cred = getsockopt(fd, PeerCredentials)?;
    Ok(PeerIdentity {
        pid: cred.pid(),
        uid: cred.uid(),
        gid: cred.gid(),
    })
}
```

---

## 4. PolicyKit (Polkit) Integration

To allow desktop users outside the `capeit` group to adjust performance profiles without running the entire GUI as root, CapeIt integrates with PolicyKit:
- **Action ID:** `org.capeit.hardware.control`
- **Policy Definition:**
  ```xml
  <!-- /usr/share/polkit-1/actions/org.capeit.hardware.policy -->
  <?xml version="1.0" encoding="UTF-8"?>
  <!DOCTYPE policyconfig PUBLIC "-//freedesktop//DTD PolicyKit Policy Configuration 1.0//EN"
   "http://www.freedesktop.org/standards/PolicyKit/1/policyconfig.dtd">
  <policyconfig>
    <vendor>CapeIt Project</vendor>
    <vendor_url>https://github.com/rmia46/capeit</vendor_url>
    <action id="org.capeit.hardware.control">
      <description>Manage hardware frequencies, power envelopes, and thermal profiles</description>
      <message>Authentication is required to adjust CPU/GPU clock limits and power envelopes</message>
      <defaults>
        <allow_any>auth_admin</allow_any>
        <allow_inactive>auth_admin</allow_inactive>
        <allow_active>auth_admin_keep</allow_active>
      </defaults>
    </action>
  </policyconfig>
  ```

---

## 5. Input Validation & Safe Operating Boundaries

Every hardware parameter accepted over the socket is wrapped in a boundary-checked Newtype:

```rust
// crates/capeit-core/src/safety.rs
use crate::error::ValidationError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeCpuClock(u32);

impl SafeCpuClock {
    pub const ABSOLUTE_MIN_MHZ: u32 = 800;
    pub const ABSOLUTE_MAX_MHZ: u32 = 6200;

    pub fn validate(requested: u32, hardware_max: u32) -> Result<Self, ValidationError> {
        let ceiling = hardware_max.min(Self::ABSOLUTE_MAX_MHZ);
        if requested < Self::ABSOLUTE_MIN_MHZ {
            return Err(ValidationError::BelowMinimum { value: requested, min: Self::ABSOLUTE_MIN_MHZ });
        }
        if requested > ceiling {
            return Err(ValidationError::ExceedsCeiling { value: requested, max: ceiling });
        }
        Ok(Self(requested))
    }

    pub fn as_mhz(&self) -> u32 { self.0 }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SafeWatts(u32);

impl SafeWatts {
    pub const MIN_W: u32 = 10;
    pub const MAX_W: u32 = 250;

    pub fn validate(watts: u32) -> Result<Self, ValidationError> {
        if watts < Self::MIN_W || watts > Self::MAX_W {
            return Err(ValidationError::OutOfRange { value: watts, min: Self::MIN_W, max: Self::MAX_W });
        }
        Ok(Self(watts))
    }

    pub fn as_watts(&self) -> u32 { self.0 }
}
```

---

## 6. systemd Service Hardening

The `capeitd.service` drops full root capabilities and isolates filesystems:

```ini
[Unit]
Description=CapeIt Hardware & Thermal Management Daemon
Documentation=https://github.com/rmia46/capeit
After=syslog.target systemd-modules-load.service

[Service]
Type=notify
ExecStart=/usr/bin/capeitd
Restart=on-failure
RestartSec=3s

# Socket directory setup
RuntimeDirectory=capeit
RuntimeDirectoryMode=0755

# User & Privilege Isolation
User=root
Group=capeit
CapabilityBoundingSet=CAP_SYS_ADMIN CAP_SYS_RAWIO
AmbientCapabilities=CAP_SYS_ADMIN CAP_SYS_RAWIO
NoNewPrivileges=true

# Filesystem Isolation
ProtectSystem=strict
ProtectHome=true
ProtectKernelTunables=false
ProtectKernelModules=false
ProtectControlGroups=true
PrivateTmp=true
PrivateDevices=false
MemoryDenyWriteExecute=true
LockPersonality=true
RestrictRealtime=true
RestrictSUIDSGID=true

# Strictly defined writable paths
ReadWritePaths=/sys /run/capeit /etc/capeit

[Install]
WantedBy=multi-user.target
```
