use super::proto::{AppMarker, AppTeamMessage};

/// Events a connection pushes to the rest of the app (alerts, timers, tracker).
#[derive(Debug, Clone)]
pub enum Event {
    Connected(String),
    Disconnected(String),
    MarkersUpdated {
        server: String,
        markers: Vec<AppMarker>,
    },
    TeamMessage {
        server: String,
        message: AppTeamMessage,
    },
    EntityChanged {
        server: String,
        entity_id: u32,
        value: Option<bool>,
        has_protection: Option<bool>,
    },
}
