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
}

impl ServerManager {
    pub fn new(runtime: tokio::runtime::Handle, profiles: &[ServerProfile]) -> Self {
        Self::new_with_autoconnect(runtime, profiles, true)
    }

    /// Как `new`, но старт подключений можно отключить: при `auto_connect == false`
    /// ни одно подключение не запускается до ручного `restart`.
    pub fn new_with_autoconnect(
        runtime: tokio::runtime::Handle,
        profiles: &[ServerProfile],
        auto_connect: bool,
    ) -> Self {
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let mut mgr = Self {
            servers: Vec::new(),
            runtime,
            event_tx,
            event_rx,
        };
        mgr.start_profiles(profiles, auto_connect);
        mgr
    }

    /// (Re)start connections for the given profiles. Existing tasks are dropped
    /// (their command channels close, the tasks exit). This is the manual
    /// (re)connect path, so it ignores the auto-connect setting.
    pub fn restart(&mut self, profiles: &[ServerProfile]) {
        self.servers.clear();
        self.start_profiles(profiles, true);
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

/// Профили, с которыми нужно начать работу. При выключенном автоподключении
/// старт не запускает ничего; ручное подключение всегда передаёт `true`.
/// Отключённые профили (`enabled == false`) не стартуют никогда.
pub fn profiles_to_start(profiles: &[ServerProfile], auto_connect: bool) -> Vec<ServerProfile> {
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
    fn autoconnect_on_starts_enabled_profiles() {
        let profiles = vec![profile("Alpha", true)];
        assert_eq!(profiles_to_start(&profiles, true).len(), 1);
    }

    #[test]
    fn autoconnect_off_starts_nothing() {
        let profiles = vec![profile("Alpha", true), profile("Beta", true)];
        assert!(profiles_to_start(&profiles, false).is_empty());
    }

    #[test]
    fn disabled_profiles_never_start() {
        let profiles = vec![profile("Off", false), profile("On", true)];
        let started = profiles_to_start(&profiles, true);
        assert_eq!(started.len(), 1);
        assert_eq!(started[0].name, "On");
    }

    #[test]
    fn manager_without_autoconnect_is_idle_until_manual_restart() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let mut demo = profile("Demo", true);
        demo.demo = true; // без сети: демо-подключение не ходит в Rust+
        let profiles = vec![demo];

        let mut mgr = ServerManager::new_with_autoconnect(rt.handle().clone(), &profiles, false);
        assert!(mgr.is_empty(), "при выключенном автоподключении старт не подключается");

        // Ручное подключение (кнопка «Подключиться и сохранить») работает всегда.
        mgr.restart(&profiles);
        assert_eq!(mgr.servers.len(), 1);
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
