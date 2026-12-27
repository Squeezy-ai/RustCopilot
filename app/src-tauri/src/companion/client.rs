use super::proto::{AppMessage, AppRequest, AppEmpty, AppSendMessage, AppSetEntityValue, AppFlag};
use super::{client_events, EntityState, MapData, ServerState};
use crate::config::ServerProfile;
use crate::net_policy::{Action, NetPolicy};
use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use std::sync::RwLock;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::Message;

const RELAY_HOST: &str = "companion-rust.facepunch.com";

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

/// Safe Mode does not reconnect after a lost connection: the user must
/// press the connect button again.
pub fn should_reconnect(safe_mode: bool) -> bool {
    !safe_mode
}

/// Background polling of Rust+ (markers, team, time, entities) runs only
/// when Safe Mode is off. Manual refresh works in both modes.
pub fn background_polling_enabled(safe_mode: bool) -> bool {
    !safe_mode
}

/// Whether the loop may start another session after a lost connection.
/// Safe and Offline Mode answer `false`: the backoff sleep is cancelled and
/// the task ends.
pub fn may_retry(policy: &NetPolicy) -> bool {
    policy.allow(Action::AutoConnect)
}

/// Authentication and profile errors cannot be fixed by retrying the same request.
fn should_retry_connection_error(message: &str) -> bool {
    ![
        "Steam Rust+ Auth Token",
        "Server ID",
        "HTTP 401",
        "HTTP 403",
        "HTTP 404",
    ]
    .iter()
    .any(|permanent| message.contains(*permanent))
}

/// Only a refused/unreachable direct endpoint (`os error 10061` on Windows,
/// `os error 111` on Unix) means the direct route is closed. Any other failure
/// (a protocol or auth error, or a drop of a working direct session) must not
/// silently switch the profile to the relay.
fn direct_endpoint_is_closed(message: &str) -> bool {
    message.contains("os error 10061")
        || message.contains("os error 111")
        || message.contains("Connection refused")
        || message.contains("connection refused")
}

const MAX_AUTOMATIC_RECONNECT_ATTEMPTS: u8 = 5;

/// Exponential reconnect backoff with a finite retry budget for short outages.
/// A session that stayed connected for 30 seconds is considered healthy and
/// resets both the delay and the retry budget.
#[derive(Debug, Clone)]
struct ReconnectBackoff {
    attempts: u8,
    next_delay: Duration,
}

impl Default for ReconnectBackoff {
    fn default() -> Self {
        Self {
            attempts: 0,
            next_delay: Duration::from_secs(2),
        }
    }
}

impl ReconnectBackoff {
    fn next_delay(&mut self, session_duration: Duration) -> Option<Duration> {
        if session_duration >= Duration::from_secs(30) {
            self.attempts = 0;
            self.next_delay = Duration::from_secs(2);
        }
        if self.attempts >= MAX_AUTOMATIC_RECONNECT_ATTEMPTS {
            return None;
        }
        self.attempts += 1;
        let delay = self.next_delay;
        self.next_delay = (self.next_delay * 2).min(Duration::from_secs(60));
        Some(delay)
    }
}

pub async fn run_connection(
    profile: ServerProfile,
    state: Arc<RwLock<ServerState>>,
    mut rx: mpsc::UnboundedReceiver<Command>,
    event_tx: mpsc::UnboundedSender<client_events::Event>,
    policy: Arc<NetPolicy>,
) {
    let mut reconnect = ReconnectBackoff::default();
    // A closed direct app.port (os error 10061) falls back to the Facepunch
    // relay once, if the profile has a Server ID and a Steam auth token.
    let mut force_relay = false;
    loop {
        // Offline Mode: no socket at all. The manager aborts this task, this is
        // the safety net for a task that was already running.
        if !policy.allow(Action::ManualRequest) {
            tracing::info!(server = %profile.name, "network policy: connection stop");
            break;
        }
        let session_started = std::time::Instant::now();
        let mut connection_was_established = false;
        let mut retryable_error = true;
        match session(&profile, &state, &mut rx, &event_tx, &policy, force_relay).await {
            Ok(()) => {
                // graceful exit only when command channel closed
                if rx.is_closed() {
                    break;
                }
            }
            Err(e) => {
                let message = e.to_string();
                retryable_error = should_retry_connection_error(&message);
                // Evaluate before `message` is moved into the shared state.
                let direct_closed = direct_endpoint_is_closed(&message);
                tracing::warn!(server = %profile.name, error = %message, "connection lost");
                {
                    let mut s = state.write().unwrap();
                    // Only a session that reached the WebSocket connected state
                    // can reset the retry budget after a sufficiently long uptime.
                    connection_was_established = s.connected;
                    s.connected = false;
                    s.last_error = Some(message);
                }
                let _ = event_tx.send(client_events::Event::Disconnected(profile.name.clone()));
                if !force_relay
                    && direct_closed
                    && profile.ip.as_deref().map(str::trim).is_some_and(|ip| !ip.is_empty())
                    && companion_socket_auth(&profile).is_ok()
                    && policy.allow(Action::ManualRequest)
                {
                    tracing::warn!(
                        server = %profile.name,
                        "direct Rust+ endpoint is closed, switching to the Facepunch relay"
                    );
                    force_relay = true;
                    continue;
                }
            }
        }
        if rx.is_closed() {
            break;
        }
        // Permanent profile/authentication errors need user action, not another request.
        if !retryable_error {
            tracing::warn!(server = %profile.name, "automatic reconnect skipped for a permanent error");
            break;
        }
        // Safe Mode and Offline Mode never reconnect on their own.
        if !may_retry(&policy) {
            tracing::info!(server = %profile.name, "network policy: no automatic reconnect");
            break;
        }
        let connected_duration = if connection_was_established {
            session_started.elapsed()
        } else {
            Duration::ZERO
        };
        let Some(delay) = reconnect.next_delay(connected_duration) else {
            let mut s = state.write().unwrap();
            let reason = s
                .last_error
                .as_deref()
                .unwrap_or("Соединение закрыто без подробностей");
            s.last_error = Some(format!(
                "{reason}. Автоматические переподключения остановлены после {MAX_AUTOMATIC_RECONNECT_ATTEMPTS} повторных попыток. Повтори подключение вручную."
            ));
            tracing::warn!(
                server = %profile.name,
                attempts = MAX_AUTOMATIC_RECONNECT_ATTEMPTS,
                "automatic reconnect attempts exhausted"
            );
            break;
        };
        // The manager aborts this task on a mode switch, which also cancels
        // this sleep. The check below covers a policy change without an abort.
        tokio::time::sleep(delay).await;
        if !may_retry(&policy) {
            tracing::info!(server = %profile.name, "network policy: backoff cancelled");
            break;
        }
    }
}

async fn session(
    profile: &ServerProfile,
    state: &Arc<RwLock<ServerState>>,
    rx: &mut mpsc::UnboundedReceiver<Command>,
    event_tx: &mpsc::UnboundedSender<client_events::Event>,
    policy: &NetPolicy,
    force_relay: bool,
) -> anyhow::Result<()> {
    // Direct app.port connections remain available for servers that still
    // accept them. Current Facepunch companion sockets require a separate
    // Steam Rust+ Auth Token; PlayerToken is not a substitute.
    let direct_ip = if force_relay {
        None
    } else {
        profile.ip.as_deref().map(str::trim).filter(|s| !s.is_empty())
    };
    let (url, direct, relay_auth) =
        match direct_ip {
            Some(ip) => {
                let port = profile.port.unwrap_or(28082);
                (format!("ws://{ip}:{port}"), true, None)
            }
            None => {
                let (url, auth) = companion_socket_auth(profile).map_err(anyhow::Error::msg)?;
                (url, false, Some(auth))
            }
        };
    let mut req = url.as_str().into_client_request()?;
    if !direct {
        req.headers_mut().insert(
            "Origin",
            HeaderValue::from_static("https://app.playrust.com"),
        );
        // Facepunch takes the Steam login token as the second subprotocol, base64url
        // encoded: the raw token has `=`, `+` and `/`, which are not valid protocol
        // tokens, and the socket then refuses the handshake with HTTP 401.
        let auth = relay_auth.as_deref().expect("relay auth was validated");
        req.headers_mut().insert(
            "Sec-WebSocket-Protocol",
            HeaderValue::from_str(&format!("rustplus.auth.v1, {}", base64_url(auth)))?,
        );
    }

    // Direct app.port is plain WebSocket (ws://); the Facepunch companion
    // socket uses TLS (wss://). connect_async selects the transport from URL.
    let (ws, _resp) = tokio::time::timeout(
        Duration::from_secs(15),
        tokio_tungstenite::connect_async(req),
    )
    .await
    .map_err(|_| {
        anyhow::anyhow!(
            "Истекло время ожидания подключения Rust+ (15 секунд). Проверьте сеть и доступность сервера."
        )
    })?
    .map_err(|error| {
        let detail = error.to_string();
        if !direct && detail.contains("401") {
            anyhow::anyhow!("Facepunch отверг Steam Rust+ Auth Token (HTTP 401). Токен истёк или относится к другому аккаунту; нажми «Настроить Rust+ через Steam», чтобы войти заново.")
        } else if !direct && detail.contains("403") {
            anyhow::anyhow!("Facepunch отверг Steam Rust+ Auth Token (HTTP 403). Токен неверный или истёк; выполните новый вход через Steam и вставьте свежий токен.")
        } else if !direct && detail.contains("404") {
            anyhow::anyhow!("Facepunch не нашёл Server ID (HTTP 404). Проверьте GUID из pairing notification или выполните повторное спаривание сервера.")
        } else if direct {
            anyhow::anyhow!("Не удалось открыть прямое Rust+ соединение. Проверьте app.publicip/app.port из app.info, доступность TCP-порта и firewall. Детали: {detail}")
        } else {
            anyhow::anyhow!("Не удалось подключиться к Facepunch Companion Socket. Проверьте интернет/доступ к companion-rust.facepunch.com. Детали: {detail}")
        }
    })?;
    let (mut sink, mut stream) = ws.split();

    {
        let mut s = state.write().unwrap();
        s.connected = true;
        s.last_error = None;
    }
    let _ = event_tx.send(client_events::Event::Connected(profile.name.clone()));
    tracing::info!(server = %profile.name, direct, "connected");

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
        }};
    }

    // Initial burst
    send_req!(get_info, AppEmpty {}, "getInfo");
    send_req!(get_map, AppEmpty {}, "getMap");
    send_req!(get_map_markers, AppEmpty {}, "getMapMarkers");
    send_req!(get_team_info, AppEmpty {}, "getTeamInfo");
    send_req!(get_time, AppEmpty {}, "getTime");
    // Safe Mode and Offline Mode do not want the server broadcast stream:
    // send an explicit opt-out instead of an unconditional subscribe. The
    // protocol is unchanged, only the flag value differs.
    let subscribe = policy.allow(Action::Broadcasts);
    send_req!(set_subscription, AppFlag { value: subscribe }, "setSubscription");

    let mut tick = tokio::time::interval(Duration::from_secs(15));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            _ = tick.tick(), if policy.allow(Action::BackgroundPoll) => {
                // Player counts, map and wipe info change during the day, so the
                // server description is refreshed with the other live values.
                send_req!(get_info, AppEmpty {}, "getInfo");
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
            }
            cmd = rx.recv() => {
                // Re-check the live policy immediately before any queued manual
                // command is sent. A mode switch may race with the UI command.
                if !policy.allow(Action::ManualRequest) {
                    tracing::info!(server = %profile.name, "network policy: queued command discarded");
                    break;
                }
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
                            apply_response(state, event_tx, &profile.name, pend.kind, pend.entity_id, resp);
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
    server: &str,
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
                event_tx
                    .send(client_events::Event::MarkersUpdated {
                        server: server.to_string(),
                        markers: mm.markers.clone(),
                    })
                    .ok();
                s.markers = mm.markers;
            }
        }
        "getTeamInfo" => {
            if let Some(ti) = resp.team_info {
                s.team = Some(ti);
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
        if s.chat.len() > 500 { s.chat.remove(0); }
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

/// Build the current Facepunch companion socket target and validate its
/// independent Steam login token. PlayerToken is sent in AppRequest messages,
/// never as the websocket auth token.
fn companion_socket_auth(profile: &ServerProfile) -> Result<(String, String), String> {
    let server_id = profile.server_id.trim();
    let valid_guid = server_id.len() == 36
        && server_id.chars().enumerate().all(|(index, ch)| {
            if [8, 13, 18, 23].contains(&index) {
                ch == '-'
            } else {
                ch.is_ascii_hexdigit()
            }
        });
    if !valid_guid {
        return Err("Для Facepunch relay нужен Server ID (GUID) из Rust+ pairing notification.".into());
    }

    let auth_token = profile
        .companion_auth_token
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| {
            "Для Facepunch relay нужен Steam Rust+ Auth Token. Он отличается от Player Token и истекает через 14 дней после входа в Steam.".to_string()
        })?;

    if auth_token.chars().any(|ch| ch.is_whitespace() || ch == ',') {
        return Err("Steam Rust+ Auth Token имеет недопустимый формат. Вставьте токен целиком, без пробелов и запятых.".into());
    }

    if let Some(expires_at) = companion_auth_token_expiry(auth_token) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        if expires_at <= now {
            return Err("Steam Rust+ Auth Token истёк. Выполните новый вход через Steam и сохраните свежий токен; срок действия обычно 14 дней.".into());
        }
    }

    Ok((
        format!("wss://{RELAY_HOST}/socket/{server_id}"),
        auth_token.to_string(),
    ))
}

/// Unpadded base64url (RFC 4648 §5) of the token bytes: the companion socket
/// accepts the auth token only as a valid WebSocket subprotocol token.
fn base64_url(value: &str) -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(value.as_bytes())
}

/// Reads the JWT exp claim without treating an undecodable/non-JWT token as
/// expired. Facepunch currently issues a JWT-like Steam login token.
fn companion_auth_token_expiry(token: &str) -> Option<u64> {
    use base64::Engine as _;

    let payload = token.split('.').nth(1)?;
    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(payload))
        .ok()?;
    let claims: serde_json::Value = serde_json::from_slice(&decoded).ok()?;
    claims.get("exp")?.as_u64()
}

#[cfg(test)]
mod companion_auth_tests {
    use super::companion_socket_auth;
    use crate::config::ServerProfile;

    fn profile() -> ServerProfile {
        ServerProfile {
            id: "server".into(),
            name: "test".into(),
            server_id: "12345678-1234-1234-1234-123456789abc".into(),
            player_token: 12345,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: None,
            pairing_port: None,
            companion_auth_token: None,
            demo: false,
            enabled: true,
        }
    }

    #[test]
    fn relay_requires_steam_auth_token_not_player_token() {
        let p = profile();
        let error = companion_socket_auth(&p).unwrap_err();
        assert!(error.contains("Steam Rust+ Auth Token"));
    }

    #[test]
    fn relay_uses_raw_steam_auth_token() {
        let mut p = profile();
        p.companion_auth_token = Some("eyJhbGciOi.test-token".into());
        let (url, token) = companion_socket_auth(&p).unwrap();
        assert_eq!(url, "wss://companion-rust.facepunch.com/socket/12345678-1234-1234-1234-123456789abc");
        assert_eq!(token, "eyJhbGciOi.test-token");
    }

    #[test]
    fn relay_rejects_malformed_server_id() {
        let mut p = profile();
        p.server_id = "server/../../other".into();
        p.companion_auth_token = Some("valid.token".into());
        assert!(companion_socket_auth(&p).is_err());
    }

    #[test]
    fn expired_jwt_token_is_rejected_before_network_request() {
        let mut p = profile();
        p.companion_auth_token = Some("header.eyJleHAiOjF9.signature".into());
        let error = companion_socket_auth(&p).unwrap_err();
        assert!(error.contains("истёк"));
    }

    #[test]
    fn auth_token_is_sent_as_base64url_subprotocol() {
        // `=` and `/` are not valid WebSocket protocol tokens; the socket answers 401.
        assert_eq!(super::base64_url("a+b/c="), "YStiL2M9");
        assert_eq!(super::base64_url("abc"), "YWJj");
    }

    #[test]
    fn jwt_expiration_is_read_from_payload() {
        assert_eq!(
            super::companion_auth_token_expiry("header.eyJleHAiOjEwMDAwMDB9.signature"),
            Some(1_000_000)
        );
    }
}

#[cfg(test)]
mod safe_mode_tests {
    use super::{
        background_polling_enabled, direct_endpoint_is_closed, may_retry, should_reconnect,
        should_retry_connection_error, ReconnectBackoff, MAX_AUTOMATIC_RECONNECT_ATTEMPTS,
    };
    use crate::net_policy::{NetPolicy, NetworkMode};
    use std::time::Duration;

    #[test]
    fn short_outages_have_a_finite_exponential_retry_budget() {
        let mut retries = ReconnectBackoff::default();
        let delays: Vec<u64> = (0..MAX_AUTOMATIC_RECONNECT_ATTEMPTS)
            .map(|_| retries.next_delay(Duration::from_secs(1)).unwrap().as_secs())
            .collect();

        assert_eq!(delays, vec![2, 4, 8, 16, 32]);
        assert_eq!(retries.next_delay(Duration::from_secs(1)), None);
    }

    #[test]
    fn a_stable_session_resets_the_retry_budget_and_delay() {
        let mut retries = ReconnectBackoff::default();
        assert_eq!(
            retries.next_delay(Duration::from_secs(1)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            retries.next_delay(Duration::from_secs(1)),
            Some(Duration::from_secs(4))
        );

        assert_eq!(
            retries.next_delay(Duration::from_secs(30)),
            Some(Duration::from_secs(2))
        );
        for _ in 1..MAX_AUTOMATIC_RECONNECT_ATTEMPTS {
            assert!(retries.next_delay(Duration::from_secs(1)).is_some());
        }
        assert_eq!(retries.next_delay(Duration::from_secs(1)), None);
    }

    #[test]
    fn safe_mode_disables_background_polling() {
        assert!(!background_polling_enabled(true));
        assert!(background_polling_enabled(false));
    }

    #[test]
    fn safe_mode_disables_automatic_reconnect() {
        assert!(!should_reconnect(true));
        assert!(should_reconnect(false));
    }

    #[test]
    fn permanent_auth_and_profile_errors_skip_retries() {
        assert!(!should_retry_connection_error("Steam Rust+ Auth Token истёк"));
        assert!(!should_retry_connection_error("Server ID (GUID) некорректен"));
        assert!(!should_retry_connection_error("Facepunch HTTP 401"));
        assert!(!should_retry_connection_error("Facepunch HTTP 403"));
        assert!(!should_retry_connection_error("Facepunch HTTP 404"));
    }

    #[test]
    fn only_a_closed_direct_endpoint_falls_back_to_the_relay() {
        assert!(direct_endpoint_is_closed(
            "Не удалось открыть прямое Rust+ соединение. Детали: IO error: No connection could be made because the target machine actively refused it. (os error 10061)"
        ));
        assert!(direct_endpoint_is_closed("Connection refused (os error 111)"));
        // A working direct session that dropped, or a protocol error, stays direct.
        assert!(!direct_endpoint_is_closed("connection reset by peer"));
        assert!(!direct_endpoint_is_closed("Истекло время ожидания подключения Rust+"));
        assert!(!direct_endpoint_is_closed("WebSocket protocol error"));
    }

    #[test]
    fn transient_network_errors_are_retried() {
        assert!(should_retry_connection_error("Истекло время ожидания подключения Rust+"));
        assert!(should_retry_connection_error("connection reset by peer"));
    }

    #[test]
    fn reconnect_is_tried_only_in_normal_mode() {
        assert!(may_retry(&NetPolicy::new(NetworkMode::Normal)));
        assert!(!may_retry(&NetPolicy::new(NetworkMode::Safe)));
        assert!(!may_retry(&NetPolicy::new(NetworkMode::Offline)));
    }

    #[test]
    fn mode_switch_cancels_a_pending_reconnect() {
        let policy = NetPolicy::new(NetworkMode::Normal);
        assert!(may_retry(&policy), "reconnect allowed before the switch");
        // Safe Mode is turned on while the task waits in backoff.
        policy.set_mode(NetworkMode::Safe);
        assert!(!may_retry(&policy), "pending reconnect must be cancelled");
    }
}
