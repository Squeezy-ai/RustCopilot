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
    /// Convert world coordinates to map-image pixels.
    ///
    /// The world origin is bottom-left and the image origin is top-left, so the
    /// Y axis must be flipped. The ocean margin is part of the image, not of
    /// the world, so it shifts both axes by `ocean_margin`.
    pub fn world_to_map_px(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let map = self.map.as_ref()?;
        let size = self.info.as_ref()?.map_size as f32;
        if size <= 0.0 {
            return None;
        }
        Some(world_to_px_math(
            x,
            y,
            size,
            map.width as f32,
            map.height as f32,
            map.ocean_margin as f32,
        ))
    }
}

/// World -> map-image pixel conversion.
///
/// `size` is the world size in metres, `width`/`height`/`margin` are pixels of
/// the received map image. World Y grows up, image Y grows down.
pub fn world_to_px_math(
    x: f32,
    y: f32,
    size: f32,
    width: f32,
    height: f32,
    margin: f32,
) -> (f32, f32) {
    let span_w = width - 2.0 * margin;
    let span_h = height - 2.0 * margin;
    let px = margin + x / size * span_w;
    let py = height - (margin + y / size * span_h);
    (px, py)
}

#[cfg(test)]
mod tests {
    use super::world_to_px_math;

    #[test]
    fn world_origin_is_bottom_left_of_image() {
        // World (0,0) is the bottom-left corner of the playable area.
        assert_eq!(world_to_px_math(0.0, 0.0, 4000.0, 1000.0, 1000.0, 100.0), (100.0, 900.0));
        // World top-right corner of the playable area.
        assert_eq!(
            world_to_px_math(4000.0, 4000.0, 4000.0, 1000.0, 1000.0, 100.0),
            (900.0, 100.0)
        );
    }

    #[test]
    fn world_centre_maps_to_image_centre() {
        let (px, py) = world_to_px_math(2000.0, 2000.0, 4000.0, 1000.0, 1000.0, 100.0);
        assert!((px - 500.0).abs() < 0.01);
        assert!((py - 500.0).abs() < 0.01);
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
