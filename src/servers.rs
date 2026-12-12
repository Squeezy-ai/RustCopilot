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
        let (event_tx, event_rx) = mpsc::unbounded_channel();
        let mut mgr = Self {
            servers: Vec::new(),
            runtime,
            event_tx,
            event_rx,
        };
        mgr.start_profiles(profiles);
        mgr
    }

    /// (Re)start connections for the given profiles. Existing tasks are dropped
    /// (their command channels close, the tasks exit).
    pub fn restart(&mut self, profiles: &[ServerProfile]) {
        self.servers.clear();
        self.start_profiles(profiles);
    }

    fn start_profiles(&mut self, profiles: &[ServerProfile]) {
        for p in profiles.iter().filter(|p| p.enabled) {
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
