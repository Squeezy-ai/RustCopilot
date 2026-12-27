use crate::companion::client::{run_connection, Command};
use crate::companion::client_events::Event;
use crate::companion::{proto, ServerState};
use crate::config::ServerProfile;
use crate::net_policy::{Action, NetPolicy, NetworkMode};
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;
use tokio::task::AbortHandle;

/// One live connection: profile + shared state + command sender.
pub struct ServerHandle {
    pub profile: ServerProfile,
    pub state: Arc<RwLock<ServerState>>,
    pub cmd_tx: mpsc::UnboundedSender<Command>,
}

impl ServerHandle {
    pub fn send(&self, cmd: Command) {
        self.cmd_tx.send(cmd).ok();
    }

    pub fn name(&self) -> &str {
        &self.profile.name
    }
}

/// Owns one tokio task per server profile. Connections run fully in parallel,
/// so two servers are polled simultaneously ("session split into two").
///
/// Every task has an [`AbortHandle`], so a mode switch stops the socket at
/// once, including a pending reconnect backoff sleep.
pub struct ServerManager {
    pub servers: Vec<ServerHandle>,
    runtime: tokio::runtime::Handle,
    event_tx: mpsc::UnboundedSender<Event>,
    event_rx: mpsc::UnboundedReceiver<Event>,
    /// Shared network policy. Every connection task checks it before a request.
    policy: Arc<NetPolicy>,
    tasks: Vec<AbortHandle>,
}

impl ServerManager {
    /// Starts saved profiles only when startup auto-connect is enabled and the
    /// network policy allows automatic connections.
    pub fn new_with_autoconnect(
        runtime: tokio::runtime::Handle,
        profiles: &[ServerProfile],
        auto_connect: bool,
    ) -> Self {
        Self::new_with_options(
            runtime,
            profiles,
            auto_connect,
            NetPolicy::new(NetworkMode::Normal),
        )
    }

    /// Full variant: startup auto-connect and the shared network policy.
    /// In Safe or Offline mode nothing starts at launch, even with auto-connect on.
    pub fn new_with_options(
        runtime: tokio::runtime::Handle,
        profiles: &[ServerProfile],
        auto_connect: bool,
        policy: Arc<NetPolicy>,
    ) -> Self {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let mut mgr = Self {
            servers: Vec::new(),
            runtime,
            event_tx,
            event_rx,
            policy,
            tasks: Vec::new(),
        };
        if should_start_on_launch(auto_connect, mgr.policy.allow(Action::AutoConnect)) {
            mgr.start_profiles(profiles);
        }
        mgr
    }

    /// Manual (re)connect. Requires the policy to allow a manual request:
    /// in Offline mode the call fails and nothing is sent.
    pub fn restart(&mut self, profiles: &[ServerProfile]) -> Result<(), String> {
        if !self.policy.allow(Action::ManualRequest) {
            return Err(offline_error());
        }
        self.abort_all();
        self.start_profiles(profiles);
        Ok(())
    }

    pub fn safe_mode(&self) -> bool {
        self.policy.mode() != NetworkMode::Normal
    }

    pub fn mode(&self) -> NetworkMode {
        self.policy.mode()
    }

    /// Applies a new network mode at once. Any mode other than Normal aborts
    /// every task (socket, reconnect backoff) and drops the connections.
    /// Leaving Safe/Offline never connects anything by itself.
    pub fn apply_mode(&mut self, mode: NetworkMode) {
        self.policy.set_mode(mode);
        if mode != NetworkMode::Normal {
            self.abort_all();
        }
    }

    /// Kept for compatibility with the first Safe Mode version.
    pub fn set_safe_mode(&mut self, enabled: bool) {
        self.apply_mode(if enabled {
            NetworkMode::Safe
        } else {
            NetworkMode::Normal
        });
    }

    fn abort_all(&mut self) {
        for handle in self.tasks.drain(..) {
            handle.abort();
        }
        self.servers.clear();
    }

    fn start_profiles(&mut self, profiles: &[ServerProfile]) {
        for p in profiles_to_start(profiles) {
            let state = Arc::new(RwLock::new(ServerState::default()));
            let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
            let task = if p.demo {
                // Demo profile: synthetic data, no network, works in every mode.
                self.runtime.spawn(crate::companion::demo::run_demo_connection(
                    p.clone(),
                    state.clone(),
                    cmd_rx,
                    self.event_tx.clone(),
                ))
            } else {
                self.runtime.spawn(run_connection(
                    p.clone(),
                    state.clone(),
                    cmd_rx,
                    self.event_tx.clone(),
                    self.policy.clone(),
                ))
            };
            self.tasks.push(task.abort_handle());
            self.servers.push(ServerHandle {
                profile: p.clone(),
                state,
                cmd_tx,
            });
        }
    }

    pub fn is_empty(&self) -> bool {
        self.servers.is_empty()
    }

    pub fn drain_events(&mut self) -> Vec<Event> {
        let mut out = Vec::new();
        while let Ok(ev) = self.event_rx.try_recv() {
            out.push(ev);
        }
        out
    }
}

pub fn offline_error() -> String {
    "Offline Mode: сетевые запросы запрещены. Переключите сетевой режим на Safe или Normal.".into()
}

/// Profiles connect on launch only when auto-connect is on and the policy
/// allows automatic connections.
pub fn should_start_on_launch(auto_connect: bool, policy_allows_auto_connect: bool) -> bool {
    auto_connect && policy_allows_auto_connect
}

/// Enabled profiles to start now: only the first usable one.
/// The app shows one server, so starting an older saved profile would show
/// its data instead of the server the user entered.
fn profiles_to_start(profiles: &[ServerProfile]) -> Vec<ServerProfile> {
    profiles
        .iter()
        .filter(|p| p.enabled && profile_is_usable(p))
        .take(1)
        .cloned()
        .collect()
}

/// A saved profile can connect only with a Steam account and a route: the
/// Facepunch Server ID or a direct endpoint. A half-filled entry would retry a
/// dead address and fill the event log with disconnects.
pub fn profile_is_usable(profile: &ServerProfile) -> bool {
    if profile.demo {
        return true;
    }
    let has_route = !profile.server_id.trim().is_empty()
        || profile
            .ip
            .as_deref()
            .map(|ip| !ip.trim().is_empty())
            .unwrap_or(false);
    profile.steam_id != 0 && has_route
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(name: &str, enabled: bool) -> ServerProfile {
        ServerProfile {
            id: name.to_string(),
            name: name.to_string(),
            server_id: "1".into(),
            player_token: 1,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: None,
            pairing_port: None,
            companion_auth_token: None,
            demo: false,
            enabled,
        }
    }

    fn demo_profiles() -> Vec<ServerProfile> {
        let mut demo = profile("Demo", true);
        demo.demo = true; // demo profile makes no network calls
        vec![demo]
    }

    #[test]
    fn startup_auto_connect_starts_enabled_profiles() {
        let profiles = vec![profile("Enabled", true), profile("Disabled", false)];
        let started = profiles_to_start(&profiles);
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].name, "Enabled");
    }

    #[test]
    fn only_the_first_usable_profile_connects() {
        // Two saved servers would fight for the one UI page; the first wins.
        let started = profiles_to_start(&[profile("Active", true), profile("Old", true)]);
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].name, "Active");
    }

    #[test]
    fn half_filled_profile_is_not_started() {
        let mut incomplete = profile("Сервер 1", true);
        incomplete.steam_id = 0;
        incomplete.server_id.clear();
        let started = profiles_to_start(&[incomplete, profile("Real", true)]);
        assert_eq!(started.len(), 1, "only the usable profile connects");
        assert_eq!(started[0].name, "Real");
    }

    #[test]
    fn direct_endpoint_profile_without_server_id_is_started() {
        let mut direct = profile("Direct", true);
        direct.server_id.clear();
        direct.ip = Some("192.0.2.10".into());
        direct.port = Some(28082);
        assert_eq!(profiles_to_start(&[direct]).len(), 1);
    }

    #[test]
    fn startup_auto_connect_off_starts_nothing() {
        assert!(!should_start_on_launch(false, true));
        assert!(!should_start_on_launch(false, false));
    }

    #[test]
    fn safe_mode_skips_startup_even_with_autoconnect() {
        assert!(!should_start_on_launch(true, false));
        assert!(should_start_on_launch(true, true));
    }

    #[test]
    fn safe_mode_manager_starts_nothing_and_connects_manually() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let profiles = demo_profiles();
        let policy = NetPolicy::new(NetworkMode::Safe);
        let manager = ServerManager::new_with_options(
            runtime.handle().clone(),
            &profiles,
            true,
            policy.clone(),
        );
        assert!(manager.safe_mode());
        assert!(manager.is_empty(), "Safe Mode must not connect on launch");
        assert_eq!(manager.mode(), NetworkMode::Safe);
    }

    #[test]
    fn manual_connect_and_disconnect_work_in_safe_mode() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let profiles = demo_profiles();
        let mut manager = ServerManager::new_with_options(
            runtime.handle().clone(),
            &profiles,
            true,
            NetPolicy::new(NetworkMode::Safe),
        );
        // Manual connect button.
        manager.restart(&profiles).expect("manual connect allowed in Safe");
        assert_eq!(manager.servers.len(), 1);
        // Manual disconnect keeps Safe Mode on and closes the connection.
        manager.set_safe_mode(true);
        assert!(manager.safe_mode());
        assert!(manager.is_empty());
    }

    #[test]
    fn leaving_safe_mode_does_not_connect_by_itself() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let profiles = demo_profiles();
        let mut manager = ServerManager::new_with_options(
            runtime.handle().clone(),
            &profiles,
            true,
            NetPolicy::new(NetworkMode::Safe),
        );
        manager.apply_mode(NetworkMode::Normal);
        assert!(!manager.safe_mode());
        assert!(manager.is_empty(), "leaving Safe Mode must not connect");
        manager.restart(&profiles).expect("manual connect");
        assert_eq!(manager.servers.len(), 1);
    }

    #[test]
    fn offline_mode_rejects_manual_connect() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        // A real (non-demo) profile: Offline must not spawn a socket task.
        let profiles = vec![profile("Real", true)];
        let mut manager = ServerManager::new_with_options(
            runtime.handle().clone(),
            &profiles,
            true,
            NetPolicy::new(NetworkMode::Offline),
        );
        assert!(manager.is_empty());
        assert!(manager.restart(&profiles).is_err());
        assert!(manager.is_empty(), "Offline must not start any task");
    }

    #[test]
    fn switching_to_safe_aborts_running_connection() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let profiles = demo_profiles();
        let mut manager = ServerManager::new_with_options(
            runtime.handle().clone(),
            &profiles,
            true,
            NetPolicy::new(NetworkMode::Normal),
        );
        assert_eq!(manager.servers.len(), 1);
        manager.apply_mode(NetworkMode::Safe);
        assert!(manager.is_empty(), "Safe Mode must drop live connections");
        assert_eq!(manager.mode(), NetworkMode::Safe);
    }

    #[test]
    fn manual_restart_works_when_startup_auto_connect_is_off() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let profiles = demo_profiles();
        let mut manager = ServerManager::new_with_autoconnect(
            runtime.handle().clone(),
            &profiles,
            false,
        );
        assert!(manager.is_empty());
        manager.restart(&profiles).expect("manual restart");
        assert_eq!(manager.servers.len(), 1);
    }
}

/// Map a marker type constant to a short label.
pub fn marker_label(t: i32) -> &'static str {
    match t {
        t if t == proto::AppMarkerType::Player as i32 => "Player",
        t if t == proto::AppMarkerType::Explosion as i32 => "Explosion",
        t if t == proto::AppMarkerType::VendingMachine as i32 => "Vending",
        t if t == proto::AppMarkerType::Ch47 as i32 => "CH-47",
        t if t == proto::AppMarkerType::CargoShip as i32 => "Cargo Ship",
        t if t == proto::AppMarkerType::Crate as i32 => "Crate",
        t if t == proto::AppMarkerType::GenericRadius as i32 => "Zone",
        t if t == proto::AppMarkerType::PatrolHelicopter as i32 => "Patrol Heli",
        _ => "?",
    }
}
