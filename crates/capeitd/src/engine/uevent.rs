use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;
use tokio::io::unix::AsyncFd;
use tokio::sync::{broadcast, mpsc, RwLock};
use tokio_util::sync::CancellationToken;
use tracing::{debug, error, info, warn};

use capeit_core::profile::ProfileSet;
use capeit_proto::messages::{AlertSeverity, DaemonMessage};

use super::executor::ProfileExecutor;

/// Parsed power supply uevent from Linux kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PowerSupplyEvent {
    pub name: String,
    pub online: Option<bool>,
}

/// Parses raw NUL-delimited Netlink kobject_uevent datagrams.
pub fn parse_power_supply_uevent(buf: &[u8]) -> Option<PowerSupplyEvent> {
    let mut subsystem = None;
    let mut name = None;
    let mut online = None;

    for part in buf.split(|&b| b == 0) {
        if part.is_empty() {
            continue;
        }
        if let Ok(line) = std::str::from_utf8(part) {
            if let Some((k, v)) = line.split_once('=') {
                match k {
                    "SUBSYSTEM" => subsystem = Some(v),
                    "POWER_SUPPLY_NAME" => name = Some(v.to_string()),
                    "POWER_SUPPLY_ONLINE" => online = Some(v == "1"),
                    _ => {}
                }
            }
        }
    }

    if subsystem == Some("power_supply") {
        Some(PowerSupplyEvent {
            name: name.unwrap_or_else(|| "AC".to_string()),
            online,
        })
    } else {
        None
    }
}

/// Linux kernel Netlink kobject_uevent listener monitoring AC power connection state.
pub struct PowerSupplyMonitor {
    executor: ProfileExecutor,
    profiles: Arc<RwLock<ProfileSet>>,
    active_profile: Arc<RwLock<String>>,
    alert_tx: broadcast::Sender<DaemonMessage>,
    cancellation_token: CancellationToken,
    event_rx: mpsc::Receiver<bool>,
}

/// Handle allowing external / test code to trigger power state transitions.
#[derive(Clone)]
pub struct PowerSupplyNotifier {
    tx: mpsc::Sender<bool>,
}

impl PowerSupplyNotifier {
    /// Injects a power state event (true = AC connected, false = on battery).
    pub async fn notify_online(&self, online: bool) {
        let _ = self.tx.send(online).await;
    }
}

impl PowerSupplyMonitor {
    /// Constructs a new `PowerSupplyMonitor` along with an injection notifier.
    pub fn new(
        executor: ProfileExecutor,
        profiles: Arc<RwLock<ProfileSet>>,
        active_profile: Arc<RwLock<String>>,
        alert_tx: broadcast::Sender<DaemonMessage>,
        cancellation_token: CancellationToken,
    ) -> (Self, PowerSupplyNotifier) {
        let (tx, rx) = mpsc::channel(32);
        let monitor = Self {
            executor,
            profiles,
            active_profile,
            alert_tx,
            cancellation_token,
            event_rx: rx,
        };
        (monitor, PowerSupplyNotifier { tx })
    }

    /// Attempts to open and bind an asynchronous Netlink kobject_uevent socket.
    fn open_netlink_socket() -> std::io::Result<OwnedFd> {
        unsafe {
            let fd = libc::socket(
                libc::AF_NETLINK,
                libc::SOCK_RAW | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                libc::NETLINK_KOBJECT_UEVENT,
            );
            if fd < 0 {
                return Err(std::io::Error::last_os_error());
            }
            let owned = OwnedFd::from_raw_fd(fd);

            let mut sa: libc::sockaddr_nl = std::mem::zeroed();
            sa.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            sa.nl_groups = 1; // Broadcast group 1 receives kernel uevents
            sa.nl_pid = 0;

            let res = libc::bind(
                owned.as_raw_fd(),
                &sa as *const _ as *const libc::sockaddr,
                std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t,
            );
            if res < 0 {
                return Err(std::io::Error::last_os_error());
            }

            Ok(owned)
        }
    }

    /// Spawns the monitor task on the tokio runtime.
    pub fn spawn(self) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            self.run().await;
        })
    }

    /// Executes the power state monitoring event loop.
    pub async fn run(mut self) {
        info!("Starting PowerSupplyMonitor Netlink uevent listener");

        let netlink_fd = match Self::open_netlink_socket() {
            // `fd` is an `OwnedFd`; allow deprecated `AsyncFd::new` for compatibility with tokio 1.52.x
            #[allow(deprecated)]
            Ok(fd) => match AsyncFd::new(fd) {
                Ok(async_fd) => {
                    info!("Successfully bound Netlink KOBJECT_UEVENT socket for power monitoring");
                    Some(async_fd)
                }
                Err(e) => {
                    warn!("Failed to wrap Netlink socket in AsyncFd: {e}. Fallback to simulated channel.");
                    None
                }
            },
            Err(e) => {
                info!("Netlink socket open failed ({e}). Running in channel-driven fallback mode.");
                None
            }
        };

        // Determine initial AC online state
        let mut current_online = if let Some(battery) = &self.executor.registry().battery {
            battery.is_ac_connected().await.unwrap_or(true)
        } else {
            true
        };
        debug!("Initial power state: online={current_online}");

        let mut buf = [0u8; 4096];

        loop {
            tokio::select! {
                _ = self.cancellation_token.cancelled() => {
                    info!("PowerSupplyMonitor received cancellation signal");
                    break;
                }

                // Injected event notification (used for automated tests & external triggers)
                Some(injected_online) = self.event_rx.recv() => {
                    if injected_online != current_online {
                        info!("Power state transitioned via notifier: online={injected_online}");
                        current_online = injected_online;
                        self.handle_power_transition(current_online).await;
                    }
                }

                // Netlink kernel broadcast event
                readable = async {
                    match &netlink_fd {
                        Some(async_fd) => async_fd.readable().await,
                        None => std::future::pending().await,
                    }
                } => {
                    match readable {
                        Ok(mut guard) => {
                            let n = match guard.try_io(|inner| {
                                let res = unsafe {
                                    libc::recv(
                                        inner.as_raw_fd(),
                                        buf.as_mut_ptr() as *mut libc::c_void,
                                        buf.len(),
                                        0,
                                    )
                                };
                                if res < 0 {
                                    Err(std::io::Error::last_os_error())
                                } else {
                                    Ok(res as usize)
                                }
                            }) {
                                Ok(Ok(n)) => n,
                                Ok(Err(e)) => {
                                    warn!("Error reading from Netlink socket: {e}");
                                    continue;
                                }
                                Err(_) => continue, // WouldBlock
                            };

                            if let Some(event) = parse_power_supply_uevent(&buf[..n]) {
                                debug!("Received power_supply uevent for {}: online={:?}", event.name, event.online);

                                // If event contains an explicit online state, use it;
                                // otherwise query the BatteryProvider for full system AC state.
                                let new_online = match event.online {
                                    Some(o) => o,
                                    None => {
                                        if let Some(battery) = &self.executor.registry().battery {
                                            battery.is_ac_connected().await.unwrap_or(current_online)
                                        } else {
                                            current_online
                                        }
                                    }
                                };

                                if new_online != current_online {
                                    info!(
                                        "Detected power source transition: online was {}, now {}",
                                        current_online, new_online
                                    );
                                    current_online = new_online;
                                    self.handle_power_transition(current_online).await;
                                }
                            }
                        }
                        Err(e) => {
                            error!("AsyncFd readable error: {e}");
                            break;
                        }
                    }
                }
            }
        }

        info!("PowerSupplyMonitor listener terminated");
    }

    /// Handles power source transitions: automatically switches profile and broadcasts system alerts.
    async fn handle_power_transition(&self, online: bool) {
        let (auto_switch, target_profile_name, profile_set) = {
            let lock = self.profiles.read().await;
            let target = if online {
                lock.default_ac_profile.clone()
            } else {
                lock.default_battery_profile.clone()
            };
            (lock.auto_switch_on_power_state, target, lock.clone())
        };

        if auto_switch {
            info!(
                "Automated power switching enabled: switching to profile '{target_profile_name}'"
            );
            match self
                .executor
                .apply_profile(&target_profile_name, &profile_set)
                .await
            {
                Ok(()) => {
                    let mut active_lock = self.active_profile.write().await;
                    *active_lock = target_profile_name.clone();
                    info!("Successfully enforced power profile '{target_profile_name}'");
                }
                Err(err) => {
                    error!(
                        "Failed to apply automated power profile '{target_profile_name}': {err}"
                    );
                }
            }
        }

        // Broadcast SystemEventAlert to all connected clients
        let alert = DaemonMessage::SystemEventAlert {
            severity: AlertSeverity::PowerStateChanged,
            title: if online {
                "AC Power Connected".to_string()
            } else {
                "Battery Power Active".to_string()
            },
            details: format!(
                "System transitioned to {} power. Active profile: '{}'",
                if online { "AC" } else { "Battery" },
                target_profile_name
            ),
        };

        let subscriber_count = self.alert_tx.receiver_count();
        if subscriber_count > 0 {
            debug!("Broadcasting PowerStateChanged alert to {subscriber_count} subscriber(s)");
            let _ = self.alert_tx.send(alert);
        }
    }
}
