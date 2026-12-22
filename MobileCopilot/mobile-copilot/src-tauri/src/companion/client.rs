use super::proto::{AppMessage, AppRequest, AppEmpty, AppSendMessage, AppSetEntityValue, AppFlag};
use super::{client_events, EntityState, MapData, ServerState};
use crate::config::ServerProfile;
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::sync::RwLock;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

const RELAY_HOST: &str = "companion-rust.facepunch.com";
const MIN_BACKOFF: Duration = Duration::from_secs(2);
const MAX_BACKOFF: Duration = Duration::from_secs(60);
/// A session that lasted this long counts as stable and resets reconnect backoff.
const STABLE_SESSION: Duration = Duration::from_secs(30);
/// Old requests are dropped from the pending list so it cannot grow forever
/// when the server stops answering but the socket stays open.
const MAX_PENDING: usize = 256;

#[derive(Debug, Clone)]
pub enum Command {
    RefreshMap,
    RefreshMarkers,
    RefreshTeam,
    SendTeamMessage(String),
    SetEntityValue { entity_id: u32, value: bool },
    WatchEntity(u32),
    UnwatchEntity(u32),
}

struct Pending {
    seq: u32,
    kind: &'static str,
    entity_id: Option<u32>,
}

/// Backoff for the next reconnect attempt. A stable session resets the delay,
/// so a short network drop after hours of uptime reconnects in 2 seconds.
fn next_backoff(current: Duration, session_len: Duration) -> Duration {
    if session_len >= STABLE_SESSION {
        MIN_BACKOFF
    } else {
        (current * 2).min(MAX_BACKOFF)
    }
}

fn trim_pending(pending: &mut Vec<Pending>) {
    if pending.len() > MAX_PENDING {
        let excess = pending.len() - MAX_PENDING;
        pending.drain(..excess);
    }
}

pub async fn run_connection(
    profile: ServerProfile,
    state: Arc<RwLock<ServerState>>,
    mut rx: mpsc::UnboundedReceiver<Command>,
    event_tx: mpsc::UnboundedSender<client_events::Event>,
) {
    let mut backoff = MIN_BACKOFF;
    loop {
        let started = Instant::now();
        let result = session(&profile, &state, &mut rx, &event_tx).await;
        let session_len = started.elapsed();
        match result {
            Ok(()) => {
                // graceful exit only when command channel closed
                if rx.is_closed() {
                    break;
                }
            }
            Err(e) => {
                tracing::warn!(server = %profile.name, error = %e, "connection lost");
                {
                    let mut s = state.write().unwrap();
                    s.connected = false;
                    s.last_error = Some(e.to_string());
                }
                let _ = event_tx.send(client_events::Event::Disconnected(profile.name.clone()));
            }
        }
        if rx.is_closed() {
            break;
        }
        tokio::time::sleep(backoff).await;
        backoff = next_backoff(backoff, session_len);
    }
}

async fn session(
    profile: &ServerProfile,
    state: &Arc<RwLock<ServerState>>,
    rx: &mut mpsc::UnboundedReceiver<Command>,
    event_tx: &mpsc::UnboundedSender<client_events::Event>,
) -> anyhow::Result<()> {
    // Android uses the official Facepunch Rust+ relay. Direct server sockets
    // are intentionally not used here: Rust servers commonly expose self-signed
    // certificates and Android must not disable TLS certificate validation.
    if profile.server_id.trim().is_empty() {
        anyhow::bail!("Не указан Rust+ Server ID. Подключите сервер через Rust+ pairing.");
    }
    let url = format!("wss://{RELAY_HOST}/socket/{}", profile.server_id);
    let mut req = url.as_str().into_client_request()?;
    req.headers_mut().insert(
        "Origin",
        HeaderValue::from_static("https://app.playrust.com"),
    );
    let auth = base64_url_encode(&profile.player_token.to_le_bytes());
    req.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(&format!("rustplus.auth.v1, {auth}"))?,
    );

    let (ws, _resp) =
        tokio_tungstenite::connect_async(req).await?;
    let (mut sink, mut stream) = ws.split();

    {
        let mut s = state.write().unwrap();
        s.connected = true;
        s.last_error = None;
    }
    let _ = event_tx.send(client_events::Event::Connected(profile.name.clone()));
    tracing::info!(server = %profile.name, "connected through Rust+ relay");

    let mut seq: u32 = 0;
    let mut pending: Vec<Pending> = Vec::new();
    let mut watched: Vec<u32> = Vec::new();

    macro_rules! send_req {
        ($field:ident, $value:expr, $kind:expr) => {{
            seq += 1;
            let req = AppRequest {
                seq,
                player_id: profile.steam_id,
                player_token: profile.player_token,
                entity_id: None,
                $field: Some($value),
                ..Default::default()
            };
            let buf = prost::Message::encode_to_vec(&req);
            sink.send(Message::Binary(buf.into())).await?;
            pending.push(Pending { seq, kind: $kind, entity_id: None });
            trim_pending(&mut pending);
        }};
    }

    // Initial burst
    send_req!(get_info, AppEmpty {}, "getInfo");
    send_req!(get_map, AppEmpty {}, "getMap");
    send_req!(get_map_markers, AppEmpty {}, "getMapMarkers");
    send_req!(get_team_info, AppEmpty {}, "getTeamInfo");
    send_req!(get_team_chat, AppEmpty {}, "getTeamChat");
    send_req!(get_time, AppEmpty {}, "getTime");
    send_req!(set_subscription, AppFlag { value: true }, "setSubscription");

    let mut tick = tokio::time::interval(Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = tick.tick() => {
                send_req!(get_map_markers, AppEmpty {}, "getMapMarkers");
                send_req!(get_team_info, AppEmpty {}, "getTeamInfo");
                send_req!(get_time, AppEmpty {}, "getTime");
                let ids = watched.clone();
                for id in ids {
                    seq += 1;
                    let req = AppRequest {
                        seq,
                        player_id: profile.steam_id,
                        player_token: profile.player_token,
                        entity_id: Some(id),
                        get_entity_info: Some(AppEmpty {}),
                        ..Default::default()
                    };
                    sink.send(Message::Binary(prost::Message::encode_to_vec(&req).into())).await?;
                    pending.push(Pending { seq, kind: "getEntityInfo", entity_id: Some(id) });
                }
                trim_pending(&mut pending);
            }
            cmd = rx.recv() => {
                match cmd {
                    None => break,
                    Some(Command::RefreshMap) => send_req!(get_map, AppEmpty {}, "getMap"),
                    Some(Command::RefreshMarkers) => send_req!(get_map_markers, AppEmpty {}, "getMapMarkers"),
                    Some(Command::RefreshTeam) => send_req!(get_team_info, AppEmpty {}, "getTeamInfo"),
                    Some(Command::SendTeamMessage(text)) => {
                        seq += 1;
                        let req = AppRequest {
                            seq,
                            player_id: profile.steam_id,
                            player_token: profile.player_token,
                            send_team_message: Some(AppSendMessage { message: text }),
                            ..Default::default()
                        };
                        sink.send(Message::Binary(prost::Message::encode_to_vec(&req).into())).await?;
                        pending.push(Pending { seq, kind: "sendTeamMessage", entity_id: None });
                        trim_pending(&mut pending);
                    }
                    Some(Command::SetEntityValue { entity_id, value }) => {
                        seq += 1;
                        let req = AppRequest {
                            seq,
                            player_id: profile.steam_id,
                            player_token: profile.player_token,
                            entity_id: Some(entity_id),
                            set_entity_value: Some(AppSetEntityValue { value }),
                            ..Default::default()
                        };
                        sink.send(Message::Binary(prost::Message::encode_to_vec(&req).into())).await?;
                        pending.push(Pending { seq, kind: "setEntityValue", entity_id: None });
                        trim_pending(&mut pending);
                    }
                    Some(Command::WatchEntity(id)) => {
                        if !watched.contains(&id) { watched.push(id); }
                        seq += 1;
                        let req = AppRequest {
                            seq,
                            player_id: profile.steam_id,
                            player_token: profile.player_token,
                            entity_id: Some(id),
                            get_entity_info: Some(AppEmpty {}),
                            ..Default::default()
                        };
                        sink.send(Message::Binary(prost::Message::encode_to_vec(&req).into())).await?;
                        pending.push(Pending { seq, kind: "getEntityInfo", entity_id: Some(id) });
                        trim_pending(&mut pending);
                    }
                    Some(Command::UnwatchEntity(id)) => {
                        watched.retain(|w| *w != id);
                    }
                }
            }
            msg = stream.next() => {
                let msg = match msg {
                    Some(Ok(m)) => m,
                    Some(Err(e)) => anyhow::bail!("ws error: {e}"),
                    None => anyhow::bail!("ws closed"),
                };
                match msg {
                    Message::Binary(b) => {
                        let app: AppMessage = prost::Message::decode(&b[..])
                            .map_err(|e| anyhow::anyhow!("bad protobuf: {e}"))?;
                        if let Some(resp) = app.response {
                            let pend = pending.iter().position(|p| p.seq == resp.seq)
                                .map(|i| pending.remove(i))
                                .unwrap_or(Pending { seq: resp.seq, kind: "unknown", entity_id: None });
                            if let Some(err) = &resp.error {
                                tracing::warn!(server = %profile.name, kind = pend.kind, "error response: {}", err.error);
                            }
                            apply_response(state, event_tx, pend.kind, pend.entity_id, resp);
                        }
                        if let Some(bc) = app.broadcast {
                            apply_broadcast(state, event_tx, profile, bc);
                        }
                    }
                    Message::Ping(p) => { sink.send(Message::Pong(p)).await?; }
                    Message::Close(_) => anyhow::bail!("server closed connection"),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}

fn apply_response(
    state: &Arc<RwLock<ServerState>>,
    event_tx: &mpsc::UnboundedSender<client_events::Event>,
    kind: &str,
    entity_id: Option<u32>,
    resp: super::proto::AppResponse,
) {
    let mut s = state.write().unwrap();
    match kind {
        "getInfo" => {
            if let Some(info) = resp.info {
                s.info = Some(info);
            }
        }
        "getTime" => {
            if let Some(t) = resp.time {
                s.time = Some(t);
            }
        }
        "getMap" => {
            if let Some(map) = resp.map {
                let wipe = s.info.as_ref().map(|i| i.wipe_time as i64).unwrap_or(0);
                s.map = Some(MapData {
                    width: map.width,
                    height: map.height,
                    ocean_margin: map.ocean_margin,
                    jpg: map.jpg_image,
                    monuments: map.monuments.iter().map(|m| (m.token.clone(), m.x, m.y)).collect(),
                    wipe_time: wipe,
                });
            }
        }
        "getMapMarkers" => {
            if let Some(mm) = resp.map_markers {
                event_tx.send(client_events::Event::MarkersUpdated(mm.markers.clone())).ok();
                s.markers = mm.markers;
            }
        }
        "getTeamInfo" => {
            if let Some(ti) = resp.team_info {
                s.team = Some(ti);
            }
        }
        "getTeamChat" => {
            if let Some(chat) = resp.team_chat {
                s.chat = chat.messages;
                if s.chat.len() > 500 {
                    let excess = s.chat.len() - 500;
                    s.chat.drain(..excess);
                }
            }
        }
        "getEntityInfo" => {
            if let Some(ei) = resp.entity_info {
                let mut e = EntityState::from(&ei.payload);
                e.type_ = ei.r#type;
                e.entity_id = entity_id.unwrap_or(0);
                if let Some(pos) = s.entities.iter().position(|x| x.entity_id == e.entity_id) {
                    s.entities[pos] = e;
                } else {
                    s.entities.push(e);
                }
            }
        }
        _ => {}
    }
    s.last_update = Some(chrono::Local::now());
}

fn apply_broadcast(
    state: &Arc<RwLock<ServerState>>,
    event_tx: &mpsc::UnboundedSender<client_events::Event>,
    profile: &ServerProfile,
    bc: super::proto::AppBroadcast,
) {
    let mut s = state.write().unwrap();
    if let Some(tc) = bc.team_changed {
        s.team = Some(tc.team_info);
    }
    if let Some(tm) = bc.team_message {
        let m = tm.message;
        event_tx.send(client_events::Event::TeamMessage { server: profile.name.clone(), message: m.clone() }).ok();
        s.chat.push(m);
        if s.chat.len() > 500 {
            let excess = s.chat.len() - 500;
            s.chat.drain(..excess);
        }
    }
    if let Some(ec) = bc.entity_changed {
        let payload = ec.payload;
        event_tx.send(client_events::Event::EntityChanged {
            server: profile.name.clone(),
            entity_id: ec.entity_id,
            value: payload.value,
            has_protection: payload.has_protection,
        }).ok();
        if let Some(pos) = s.entities.iter().position(|x| x.entity_id == ec.entity_id) {
            let e = &mut s.entities[pos];
            e.value = payload.value;
            e.items = payload.items.iter().map(|i| (i.item_id, i.quantity)).collect();
        } else {
            let mut e = EntityState::from(&payload);
            e.entity_id = ec.entity_id;
            s.entities.push(e);
        }
    }
    s.last_update = Some(chrono::Local::now());
}

/// base64url without padding, as required by the relay auth subprotocol.
fn base64_url_encode(data: &[u8]) -> String {
    use std::fmt::Write;
    const TBL: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        let _ = write!(out, "{}", TBL[(n >> 18) as usize & 63] as char);
        let _ = write!(out, "{}", TBL[(n >> 12) as usize & 63] as char);
        if chunk.len() > 1 { let _ = write!(out, "{}", TBL[(n >> 6) as usize & 63] as char); }
        if chunk.len() > 2 { let _ = write!(out, "{}", TBL[n as usize & 63] as char); }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_url_matches_known_values() {
        assert_eq!(base64_url_encode(&1i32.to_le_bytes()), "AQAAAA");
        assert_eq!(base64_url_encode(&[]), "");
        assert_eq!(base64_url_encode(b"f"), "Zg");
        assert_eq!(base64_url_encode(b"fo"), "Zm8");
        assert_eq!(base64_url_encode(b"foo"), "Zm9v");
        assert_eq!(base64_url_encode(&[251, 255]), "-_8");
    }

    #[test]
    fn backoff_resets_after_stable_session() {
        assert_eq!(next_backoff(MIN_BACKOFF, Duration::from_secs(1)), Duration::from_secs(4));
        assert_eq!(next_backoff(Duration::from_secs(4), Duration::from_secs(5)), Duration::from_secs(8));
        assert_eq!(next_backoff(Duration::from_secs(40), Duration::from_secs(5)), MAX_BACKOFF);
        assert_eq!(next_backoff(Duration::from_secs(40), Duration::from_secs(30)), MIN_BACKOFF);
    }

    #[test]
    fn pending_list_is_capped() {
        let mut pending: Vec<Pending> = (0..MAX_PENDING as u32 + 10)
            .map(|seq| Pending { seq, kind: "test", entity_id: None })
            .collect();
        trim_pending(&mut pending);
        assert_eq!(pending.len(), MAX_PENDING);
        assert_eq!(pending[0].seq, 10);
    }
}
