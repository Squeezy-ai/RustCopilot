use super::client::Command;
use super::client_events::{Event};
use super::proto::{AppInfo, AppMarker, AppMarkerType, AppTeamInfo, AppTime, app_team_info::Member as AppTeamInfoMember};
use super::{EntityState, MapData, ServerState};
use crate::config::ServerProfile;
use std::sync::{Arc, RwLock};
use tokio::sync::mpsc;

/// Synthetic in-process server: lets the user explore the whole UI and test
/// alerts without a real Rust+ pairing. Mirrors the demo mode of the old
/// Python RustAssist.
pub async fn run_demo_connection(
    profile: ServerProfile,
    state: Arc<RwLock<ServerState>>,
    mut rx: mpsc::UnboundedReceiver<Command>,
    event_tx: mpsc::UnboundedSender<Event>,
) {
    // Static world: procedural island map
    let (map_jpg, width, height) = generate_map_jpg();
    let monuments: Vec<(String, f32, f32)> = vec![
        ("launch_site".into(), 3000.0, 800.0),
        ("airfield_1".into(), 900.0, 3100.0),
        ("dome".into(), 2000.0, 2200.0),
        ("outpost".into(), 2100.0, 1700.0),
        ("bandit_camp".into(), 1200.0, 1400.0),
        ("harbor_1".into(), 600.0, 2100.0),
        ("oil_rig_small".into(), 4200.0, 4200.0),
        ("large_oil_rig".into(), 500.0, 4700.0),
    ];

    let team_names = ["Max", "Лена", "Alex", "Ника"];
    let mut team_pos: [(f32, f32); 4] = [(1900.0, 1600.0), (2100.0, 1700.0), (2000.0, 1500.0), (2200.0, 1800.0)];
    let mut cargo = (600.0f32, 2500.0f32);
    let mut heli = (3500.0f32, 3500.0f32);
    let mut time_of_day = 9.0f32;
    let mut population = 87u32;
    let mut marker_id = 1000u32;
    let mut explosion_id: Option<u32> = None;

    {
        let mut s = state.write().unwrap();
        s.connected = true;
        s.info = Some(AppInfo {
            name: format!("{} (DEMO)", profile.name),
            header_image: String::new(),
            url: String::new(),
            map: String::new(),
            map_size: 5000,
            wipe_time: (chrono::Utc::now().timestamp() - 3 * 86_400) as u32,
            players: population,
            max_players: 200,
            queued_players: 0,
            seed: Some(1337),
            salt: Some(42),
            logo_image: None,
            nexus: None,
            nexus_id: None,
            nexus_zone: None,
        });
        s.map = Some(MapData {
            width,
            height,
            ocean_margin: 128,
            jpg: map_jpg,
            monuments: monuments.clone(),
            wipe_time: (chrono::Utc::now().timestamp() - 3 * 86_400) as i64,
        });
    }
    let _ = event_tx.send(Event::Connected(profile.name.clone()));

    let mut tick = tokio::time::interval(std::time::Duration::from_millis(1500));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                // advance world
                time_of_day = (time_of_day + 0.05) % 24.0;
                population = 80 + ((population as i64 + rand_step()) as u32 % 120);
                for p in team_pos.iter_mut() {
                    p.0 = (p.0 + rand_step() as f32 * 20.0).clamp(200.0, 4800.0);
                    p.1 = (p.1 + rand_step() as f32 * 20.0).clamp(200.0, 4800.0);
                }
                cargo.0 = (cargo.0 + 15.0) % 5000.0;
                heli.0 = (heli.0 - 22.0).rem_euclid(5000.0);
                heli.1 = (heli.1 + 5.0) % 5000.0;
                if explosion_id.is_none() && rand_step().rem_euclid(20) == 0 {
                    marker_id += 1;
                    explosion_id = Some(marker_id);
                }

                let now = chrono::Local::now();
                let mut markers = vec![
                    mk_marker(marker_id, AppMarkerType::CargoShip as i32, cargo.0, cargo.1, None),
                    mk_marker(marker_id + 1, AppMarkerType::PatrolHelicopter as i32, heli.0, heli.1, None),
                ];
                for (i, (x, y)) in team_pos.iter().enumerate() {
                    markers.push(mk_marker(marker_id + 10 + i as u32, AppMarkerType::Player as i32, *x, *y, Some(team_names[i])));
                }
                markers.push(mk_marker(marker_id + 20, AppMarkerType::VendingMachine as i32, 2050.0, 1650.0, Some("Outpost shop".into())));
                if let Some(eid) = explosion_id {
                    markers.push(mk_marker(eid, AppMarkerType::Explosion as i32, 2600.0, 2600.0, None));
                }

                {
                    let mut s = state.write().unwrap();
                    if let Some(info) = s.info.as_mut() {
                        info.players = population;
                    }
                    s.time = Some(AppTime {
                        day_length_minutes: 60.0,
                        time_scale: 1.0,
                        sunrise: 7.5,
                        sunset: 19.0,
                        time: time_of_day,
                    });
                    s.markers = markers.clone();
                    s.team = Some(AppTeamInfo {
                        leader_steam_id: 76561198000000001,
                        members: team_names
                            .iter()
                            .enumerate()
                            .map(|(i, n)| AppTeamInfoMember {
                                steam_id: 76561198000000001 + i as u64,
                                name: n.to_string(),
                                x: team_pos[i].0,
                                y: team_pos[i].1,
                                is_online: true,
                                spawn_time: 0,
                                is_alive: i != 3,
                                death_time: 0,
                            })
                            .collect(),
                        map_notes: vec![],
                        leader_map_notes: vec![],
                    });
                    s.last_update = Some(now);
                }
                let _ = event_tx.send(Event::MarkersUpdated {
                    server: profile.name.clone(),
                    markers,
                });

                // occasional team chat line
                if rand_step().rem_euclid(13) == 0 {
                    let i = rand_step().rem_euclid(4) as usize;
                    let msg = super::proto::AppTeamMessage {
                        steam_id: 76561198000000001 + i as u64,
                        name: team_names[i].to_string(),
                        message: ["го на ланч?", "кто видел карго?", "рейд у красных!", "нужно С4"][(rand_step().rem_euclid(4)) as usize].to_string(),
                        color: String::new(),
                        time: chrono::Utc::now().timestamp() as u32,
                    };
                    {
                        let mut s = state.write().unwrap();
                        s.chat.push(msg.clone());
                    }
                    let _ = event_tx.send(Event::TeamMessage { server: profile.name.clone(), message: msg });
                }
            }
            cmd = rx.recv() => {
                match cmd {
                    None => break,
                    Some(Command::SendTeamMessage(text)) => {
                        let reply = super::proto::AppTeamMessage {
                            steam_id: 76561198000000099,
                            name: "DemoBot".into(),
                            message: format!("echo: {text}"),
                            color: String::new(),
                            time: chrono::Utc::now().timestamp() as u32,
                        };
                        {
                            let mut s = state.write().unwrap();
                            s.chat.push(reply.clone());
                        }
                        let _ = event_tx.send(Event::TeamMessage { server: profile.name.clone(), message: reply });
                    }
                    Some(Command::SetEntityValue { entity_id, value }) => {
                        let mut s = state.write().unwrap();
                        if let Some(e) = s.entities.iter_mut().find(|e| e.entity_id == entity_id) {
                            e.value = Some(value);
                        }
                    }
                    Some(Command::WatchEntity(id)) => {
                        let mut s = state.write().unwrap();
                        if !s.entities.iter().any(|e| e.entity_id == id) {
                            let mut e = EntityState::default();
                            e.entity_id = id;
                            e.type_ = 1; // switch
                            e.value = Some(false);
                            e.items = vec![(696089192, 1530), (-975723308, 87)]; // scrap, HQM
                            s.entities.push(e);
                        }
                    }
                    Some(Command::UnwatchEntity(id)) => {
                        let mut s = state.write().unwrap();
                        s.entities.retain(|e| e.entity_id != id);
                    }
                    Some(_) => {}
                }
            }
        }
    }
}

fn mk_marker(id: u32, t: i32, x: f32, y: f32, name: Option<&str>) -> AppMarker {
    AppMarker {
        id,
        r#type: t,
        x,
        y,
        steam_id: None,
        rotation: None,
        radius: None,
        color1: None,
        color2: None,
        alpha: None,
        name: name.map(|s| s.to_string()),
        out_of_stock: None,
        sell_orders: vec![],
    }
}

fn rand_step() -> i64 {
    // Time-based jitter without external crates; fine for a demo world.
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as i64)
        .unwrap_or(0);
    nanos % 17
}

/// Simple procedural island: blue ocean, green-brown land blob, saved as JPEG bytes.
fn generate_map_jpg() -> (Vec<u8>, u32, u32) {
    let (w, h) = (768u32, 768u32);
    let margin = 128.0f32;
    let mut img = image::RgbImage::new(w, h);
    let cx = w as f32 / 2.0;
    let cy = h as f32 / 2.0;
    let land_rx = (w as f32 - 2.0 * margin) / 2.0;
    let land_ry = (h as f32 - 2.0 * margin) / 2.0;
    for y in 0..h {
        for x in 0..w {
            let dx = (x as f32 - cx) / land_rx;
            let dy = (y as f32 - cy) / land_ry;
            let d = (dx * dx + dy * dy).sqrt();
            let mut r = 26u8;
            let mut g = 74u8;
            let mut b = 110u8; // ocean
            if d < 1.0 {
                let n = ((x * 7919 ^ y * 104729) % 13) as i16 - 6;
                if d > 0.92 {
                    r = (194 + n) as u8;
                    g = (178 + n) as u8;
                    b = (128 + n) as u8; // beach
                } else if d < 0.35 {
                    r = (88 + n) as u8;
                    g = (128 + n) as u8;
                    b = (70 + n) as u8; // hills
                } else {
                    r = (74 + n) as u8;
                    g = (124 + n) as u8;
                    b = (58 + n) as u8; // grass
                }
            }
            img.put_pixel(x, y, image::Rgb([r, g, b]));
        }
    }
    let mut jpg = Vec::new();
    let _ = image::DynamicImage::ImageRgb8(img).write_to(
        &mut std::io::Cursor::new(&mut jpg),
        image::ImageFormat::Jpeg,
    );
    (jpg, w, h)
}
