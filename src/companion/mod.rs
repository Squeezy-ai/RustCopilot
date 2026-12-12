pub mod client;
pub mod client_events;
pub mod demo;

/// Generated from rustplus.proto (official Rust+ companion protocol).
pub mod proto {
    include!(concat!(env!("OUT_DIR"), "/rustplus.rs"));
}

use proto::*;

/// Everything the GUI needs about one connected server.
#[derive(Debug, Clone, Default)]
pub struct ServerState {
    pub connected: bool,
    pub last_error: Option<String>,
    pub info: Option<AppInfo>,
    pub time: Option<AppTime>,
    pub map: Option<MapData>,
    pub markers: Vec<AppMarker>,
    pub team: Option<AppTeamInfo>,
    pub chat: Vec<AppTeamMessage>,
    pub entities: Vec<EntityState>,
    pub last_update: Option<chrono::DateTime<chrono::Local>>,
}

#[derive(Debug, Clone)]
pub struct MapData {
    pub width: u32,
    pub height: u32,
    pub ocean_margin: i32,
    pub jpg: Vec<u8>,
    pub monuments: Vec<(String, f32, f32)>,
    pub wipe_time: i64,
}

#[derive(Debug, Clone, Default)]
pub struct EntityState {
    pub entity_id: u32,
    pub type_: i32,
    pub value: Option<bool>,
    pub capacity: Option<i32>,
    pub has_protection: Option<bool>,
    pub protection_expiry: Option<u32>,
    pub items: Vec<(i32, i32)>,
}

impl ServerState {
    /// Convert world coordinates to map-image pixels (accounts for ocean margin).
    pub fn world_to_map_px(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let map = self.map.as_ref()?;
        let size = self.info.as_ref()?.map_size as f32;
        let m = map.ocean_margin as f32;
        let span_w = map.width as f32 - 2.0 * m;
        let span_h = map.height as f32 - 2.0 * m;
        Some((m + x / size * span_w, m + y / size * span_h))
    }
}

impl From<&AppEntityPayload> for EntityState {
    fn from(p: &AppEntityPayload) -> Self {
        Self {
            entity_id: 0,
            type_: 0,
            value: p.value,
            capacity: p.capacity,
            has_protection: p.has_protection,
            protection_expiry: p.protection_expiry,
            items: p.items.iter().map(|i| (i.item_id, i.quantity)).collect(),
        }
    }
}
