use nix::sys::socket::{getsockopt, sockopt::PeerCredentials};
use nix::unistd::{Gid, Group, Uid, User};
use tokio::net::UnixStream;

/// Caller credentials extracted from the kernel via `SO_PEERCRED`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerIdentity {
    pub pid: i32,
    pub uid: u32,
    pub gid: u32,
}

impl PeerIdentity {
    pub fn new(pid: i32, uid: u32, gid: u32) -> Self {
        Self { pid, uid, gid }
    }

    /// Returns true if caller is root (UID 0).
    pub fn is_root(&self) -> bool {
        self.uid == 0
    }

    /// Checks if the peer UID or GID belongs to root or the specified authorized group name (e.g. "capeit").
    pub fn is_in_group_or_root(&self, group_name: &str) -> bool {
        if self.is_root() {
            return true;
        }

        // Check if primary GID matches
        if let Ok(Some(group)) = Group::from_name(group_name) {
            if self.gid == group.gid.as_raw() {
                return true;
            }

            // Also check supplementary groups for the user
            if let Ok(Some(user)) = User::from_uid(Uid::from_raw(self.uid)) {
                if let Ok(c_name) = std::ffi::CString::new(user.name) {
                    if let Ok(groups) = nix::unistd::getgrouplist(&c_name, Gid::from_raw(self.gid))
                    {
                        if groups.contains(&group.gid) {
                            return true;
                        }
                    }
                }
            }
        }

        false
    }

    /// Tier 1 authorization: read-only queries (telemetry, ping, capabilities, list profiles).
    /// Allowed for connected peers.
    pub fn check_tier1_read(&self) -> Result<(), SecurityError> {
        // Any peer that has successfully connected to the socket is allowed tier 1 read access
        Ok(())
    }

    /// Tier 2 authorization: mutating operations (hardware modifications, profile apply/save/delete).
    /// Requires root UID or authorized group membership (e.g. "capeit" group or root).
    pub fn check_tier2_mutation(&self, allowed_group: &str) -> Result<(), SecurityError> {
        if self.is_root() || self.is_in_group_or_root(allowed_group) {
            Ok(())
        } else {
            Err(SecurityError::UnauthorizedMutation {
                uid: self.uid,
                gid: self.gid,
                required_group: allowed_group.to_string(),
            })
        }
    }
}

/// Errors occurring during peer credential extraction or authorization.
#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error("Failed to extract peer credentials via SO_PEERCRED: {0}")]
    PeerCredExtractionFailed(#[from] nix::errno::Errno),

    #[error("Unauthorized mutation attempted by UID {uid}, GID {gid}: requires root or membership in group '{required_group}'")]
    UnauthorizedMutation {
        uid: u32,
        gid: u32,
        required_group: String,
    },
}

/// Extracts caller credentials from an active `UnixStream` using kernel `SO_PEERCRED`.
pub fn authenticate_peer(stream: &UnixStream) -> Result<PeerIdentity, SecurityError> {
    let cred = getsockopt(stream, PeerCredentials)?;
    Ok(PeerIdentity {
        pid: cred.pid(),
        uid: cred.uid(),
        gid: cred.gid(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_peer_identity_root() {
        let peer = PeerIdentity::new(1234, 0, 0);
        assert!(peer.is_root());
        assert!(peer.is_in_group_or_root("capeit"));
        assert!(peer.check_tier1_read().is_ok());
        assert!(peer.check_tier2_mutation("capeit").is_ok());
    }

    #[test]
    fn test_peer_identity_unauthorized_nonroot() {
        let peer = PeerIdentity::new(5678, 99999, 99999);
        assert!(!peer.is_root());
        assert!(!peer.is_in_group_or_root("nonexistent_group_xyz"));
        assert!(peer.check_tier1_read().is_ok());
        let res = peer.check_tier2_mutation("nonexistent_group_xyz");
        assert!(res.is_err());
        match res.unwrap_err() {
            SecurityError::UnauthorizedMutation {
                uid,
                gid,
                required_group,
            } => {
                assert_eq!(uid, 99999);
                assert_eq!(gid, 99999);
                assert_eq!(required_group, "nonexistent_group_xyz");
            }
            _ => panic!("Expected UnauthorizedMutation"),
        }
    }

    #[tokio::test]
    async fn test_so_peercred_extraction() {
        let (s1, _s2) = UnixStream::pair().expect("Failed to create UnixStream pair");
        let peer = authenticate_peer(&s1).expect("Failed to authenticate peer");
        let current_pid = std::process::id() as i32;
        let current_uid = nix::unistd::getuid().as_raw();
        let current_gid = nix::unistd::getgid().as_raw();

        assert_eq!(peer.pid, current_pid);
        assert_eq!(peer.uid, current_uid);
        assert_eq!(peer.gid, current_gid);
    }
}
