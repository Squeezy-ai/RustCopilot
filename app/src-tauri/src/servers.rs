use crate::companion::client::{run_connection, Command};
use crate::companion::client_events::Event;
use crate::companion::{proto, ServerState};
use crate::config::ServerProfile;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;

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
pub struct ServerManager {
    pub servers: Vec<ServerHandle>,
    runtime: tokio::runtime::Handle,
    event_tx: mpsc::UnboundedSender<Event>,
    event_rx: mpsc::UnboundedReceiver<Event>,
    /// Safe Mode: manual connections only, no background polling, no reconnect.
    safe_mode: bool,
}

impl ServerManager {
    pub fn new(runtime: tokio::runtime::Handle, profiles: &[ServerProfile]) -> Self {
        Self::new_with_options(runtime, profiles, true, false)
    }

    /// Starts saved profiles only when startup auto-connect is enabled.
    pub fn new_with_autoconnect(
        runtime: tokio::runtime::Handle,
        profiles: &[ServerProfile],
        auto_connect: bool,
    ) -> Self {
        Self::new_with_options(runtime, profiles, auto_connect, false)
    }

    /// Full variant: startup auto-connect and Safe Mode. In Safe Mode nothing
    /// starts at launch, even when auto-connect is on.
    pub fn new_with_options(
        runtime: tokio::runtime::Handle,
        profiles: &[ServerProfile],
        auto_connect: bool,
        safe_mode: bool,
    ) -> Self {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let mut mgr = Self {
            servers: Vec::new(),
            runtime,
            event_tx,
            event_rx,
            safe_mode,
        };
        mgr.start_profiles(profiles, should_start_on_launch(auto_connect, safe_mode));
        mgr
    }

    /// (Re)start connections for the given profiles. Manual connect always works,
    /// regardless of the startup auto-connect preference.
    pub fn restart(&mut self, profiles: &[ServerProfile]) {
        self.servers.clear();
        self.start_profiles(profiles, true);
    }

    pub fn safe_mode(&self) -> bool {
        self.safe_mode
    }

    /// Turning Safe Mode on drops every live connection: no background polling
    /// and no reconnect remain. Turning it off connects nothing by itself;
    /// the caller decides whether to restore the startup connections.
    pub fn set_safe_mode(&mut self, enabled: bool) {
        self.safe_mode = enabled;
        if enabled {
            self.servers.clear();
        }
    }

    fn start_profiles(&mut self, profiles: &[ServerProfile], auto_connect: bool) {
        for p in profiles_to_start(profiles, auto_connect) {
            let state = Arc::new(RwLock::new(ServerState::default()));
            let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
            if p.demo {
                self.runtime.spawn(crate::companion::demo::run_demo_connection(
                    p.clone(),
                    state.clone(),
                    cmd_rx,
                    self.event_tx.clone(),
                ));
            } else {
                self.runtime.spawn(run_connection(
                    p.clone(),
                    state.clone(),
                    cmd_rx,
                    self.event_tx.clone(),
                    self.safe_mode,
                ));
            }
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

/// Profiles connect on launch only when auto-connect is on and Safe Mode is off.
pub fn should_start_on_launch(auto_connect: bool, safe_mode: bool) -> bool {
    auto_connect && !safe_mode
}

/// Return enabled profiles which should start now. Manual reconnect passes true.
fn profiles_to_start(profiles: &[ServerProfile], auto_connect: bool) -> Vec<ServerProfile> {
    if !auto_connect {
        return Vec::new();
    }
    profiles.iter().filter(|p| p.enabled).cloned().collect()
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
            demo: false,
            enabled,
        }
    }

    #[test]
    fn startup_auto_connect_starts_enabled_profiles() {
        let profiles = vec![profile("Enabled", true), profile("Disabled", false)];
        let started = profiles_to_start(&profiles, true);
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].name, "Enabled");
    }

    #[test]
    fn startup_auto_connect_off_starts_nothing() {
        let profiles = vec![profile("Enabled", true)];
        assert!(profiles_to_start(&profiles, false).is_empty());
    }

    #[test]
    fn safe_mode_skips_startup_even_with_autoconnect() {
        assert!(!should_start_on_launch(true, true));
        assert!(should_start_on_launch(true, false));
        assert!(!should_start_on_launch(false, false));
    }

    #[test]
    fn safe_mode_manager_starts_nothing_and_connects_manually() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut demo = profile("Demo", true);
        demo.demo = true; // demo profile makes no network calls
        let profiles = vec![demo];
        let manager = ServerManager::new_with_options(runtime.handle().clone(), &profiles, true, true);
        assert!(manager.safe_mode());
        assert!(manager.is_empty(), "Safe Mode must not connect on launch");
    }

    #[test]
    fn manual_connect_and_disconnect_work_in_safe_mode() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut demo = profile("Demo", true);
        demo.demo = true;
        let profiles = vec![demo];
        let mut manager =
            ServerManager::new_with_options(runtime.handle().clone(), &profiles, true, true);
        // Manual connect button.
        manager.restart(&profiles);
        assert_eq!(manager.servers.len(), 1);
        // Manual disconnect keeps Safe Mode on and closes the connection.
        manager.set_safe_mode(true);
        assert!(manager.safe_mode());
        assert!(manager.is_empty());
    }

    #[test]
    fn leaving_safe_mode_does_not_connect_by_itself() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut demo = profile("Demo", true);
        demo.demo = true;
        let profiles = vec![demo];
        let mut manager =
            ServerManager::new_with_options(runtime.handle().clone(), &profiles, true, true);
        manager.set_safe_mode(false);
        assert!(!manager.safe_mode());
        assert!(manager.is_empty());
        manager.restart(&profiles);
        assert_eq!(manager.servers.len(), 1);
    }

    #[test]
    fn manual_restart_works_when_startup_auto_connect_is_off() {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let mut demo = profile("Demo", true);
        demo.demo = true;
        let profiles = vec![demo];
        let mut manager =
            ServerManager::new_with_autoconnect(runtime.handle().clone(), &profiles, false);
        assert!(manager.is_empty());
        manager.restart(&profiles);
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
