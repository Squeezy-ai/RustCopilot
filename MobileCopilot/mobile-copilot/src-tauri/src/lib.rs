#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod companion;
mod config;

use companion::client::{self, Command};
use companion::ServerState;
use config::{Config, ServerProfile};
use serde::Serialize;
use std::sync::{Arc, Mutex, RwLock};
use tauri::{Manager, State};
use tokio::sync::mpsc;

struct ServerHandle {
    profile: ServerProfile,
    state: Arc<RwLock<ServerState>>,
    tx: mpsc::UnboundedSender<Command>,
}

#[derive(Clone, Serialize, serde::Deserialize)]
struct TrackedPlayer {
    steam_id: String,
    nickname: String,
    online: String,
    game: Option<String>,
    error: Option<String>,
}

struct AppState {
    runtime: tokio::runtime::Runtime,
    config: Mutex<Config>,
    server: Mutex<Option<ServerHandle>>,
    tracked: Mutex<Vec<TrackedPlayer>>,
}

fn tracked_path() -> std::path::PathBuf {
    Config::data_dir().join("tracked.json")
}

fn load_tracked() -> Vec<TrackedPlayer> {
    std::fs::read_to_string(tracked_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_tracked(players: &[TrackedPlayer]) {
    let path = tracked_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(s) = serde_json::to_string_pretty(players) {
        let _ = std::fs::write(path, s);
    }
}

impl AppState {
    fn new() -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Tokio runtime");
        let config = Config::load().unwrap_or_default();
        Self {
            runtime,
            config: Mutex::new(config),
            server: Mutex::new(None),
            tracked: Mutex::new(load_tracked()),
        }
    }
}

#[tauri::command]
fn get_config(state: State<'_, AppState>) -> Config {
    state.config.lock().unwrap().clone()
}

#[tauri::command]
fn connect_rustplus(
    state: State<'_, AppState>,
    ip: String,
    port: u16,
    steam_id: String,
    player_token: String,
    server_id: String,
    name: String,
    demo: bool,
) -> Result<(), String> {
    let steam_id_value = if demo {
        0
    } else {
        steam_id.trim().parse::<u64>().map_err(|_| "SteamID64 должен содержать 17 цифр".to_string())?
    };
    if !demo && steam_id.trim().len() != 17 {
        return Err("SteamID64 должен содержать 17 цифр".into());
    }
    let token_value = if demo {
        0
    } else {
        player_token.trim().parse::<i32>().map_err(|_| "Player Token должен быть целым числом".to_string())?
    };
    if !demo && server_id.trim().is_empty() {
        return Err("Не указан Rust+ Server ID. Нужен Server ID из привязки Rust+".into());
    }

    // Drop the previous sender first; its connection task exits cleanly.
    state.server.lock().unwrap().take();

    let profile = ServerProfile {
        id: uuid::Uuid::new_v4().to_string(),
        name: if name.trim().is_empty() { "Rust server".into() } else { name.trim().to_string() },
        server_id: server_id.trim().to_string(),
        player_token: token_value,
        steam_id: steam_id_value,
        ip: if ip.trim().is_empty() || ip == "0.0.0.0" { None } else { Some(ip.trim().to_string()) },
        port: if port == 0 { None } else { Some(port) },
        demo,
        enabled: true,
    };

    {
        let mut cfg = state.config.lock().unwrap();
        cfg.servers = vec![profile.clone()];
        cfg.save().map_err(|e| format!("Не удалось сохранить настройки: {e}"))?;
    }

    let shared = Arc::new(RwLock::new(ServerState::default()));
    let (tx, rx) = mpsc::unbounded_channel();
    if demo {
        state.runtime.spawn(run_demo(profile.clone(), shared.clone(), rx));
    } else {
        let events = mpsc::unbounded_channel().0;
        state.runtime.spawn(client::run_connection(profile.clone(), shared.clone(), rx, events));
    }
    *state.server.lock().unwrap() = Some(ServerHandle { profile, state: shared, tx });
    Ok(())
}

#[tauri::command]
fn disconnect_server(state: State<'_, AppState>) {
    state.server.lock().unwrap().take();
}

#[derive(Serialize)]
struct ServerStatus {
    ok: bool,
    connected: bool,
    name: String,
    players: u32,
    max_players: u32,
    queue: u32,
    time: Option<f32>,
    last_error: Option<String>,
}

#[tauri::command]
fn get_server_status(state: State<'_, AppState>) -> ServerStatus {
    let guard = state.server.lock().unwrap();
    let Some(server) = guard.as_ref() else {
        return ServerStatus {
            ok: true, connected: false, name: String::new(),
            players: 0, max_players: 0, queue: 0, time: None,
            last_error: Some("Сервер не подключён".into()),
        };
    };
    let current = server.state.read().unwrap();
    let info = current.info.as_ref();
    ServerStatus {
        ok: true,
        connected: current.connected,
        name: info.map(|v| v.name.clone()).unwrap_or_else(|| server.profile.name.clone()),
        players: info.map(|v| v.players).unwrap_or(0),
        max_players: info.map(|v| v.max_players).unwrap_or(0),
        queue: info.map(|v| v.queued_players).unwrap_or(0),
        time: current.time.as_ref().map(|v| v.time),
        last_error: current.last_error.clone(),
    }
}

#[derive(Serialize)]
struct ChatMessage {
    name: String,
    message: String,
    steam_id: String,
    time: u32,
}

#[derive(Serialize)]
struct ChatResult {
    ok: bool,
    messages: Vec<ChatMessage>,
}

#[tauri::command]
fn get_chat(state: State<'_, AppState>) -> ChatResult {
    let messages = state.server.lock().unwrap().as_ref().map(|server| {
        server.state.read().unwrap().chat.iter().map(|m| ChatMessage {
            name: m.name.clone(),
            message: m.message.clone(),
            steam_id: m.steam_id.to_string(),
            time: m.time,
        }).collect()
    }).unwrap_or_default();
    ChatResult { ok: true, messages }
}

#[tauri::command]
fn send_chat(state: State<'_, AppState>, text: String) -> Result<(), String> {
    let message = text.trim();
    if message.is_empty() {
        return Err("Сообщение пустое".into());
    }
    let guard = state.server.lock().unwrap();
    let server = guard.as_ref().ok_or("Сначала подключитесь к серверу")?;
    server.tx.send(Command::SendTeamMessage(message.to_string()))
        .map_err(|_| "Соединение с сервером закрыто".to_string())
}

#[derive(Serialize)]
struct TrackedResult {
    ok: bool,
    players: Vec<TrackedPlayer>,
}

#[tauri::command]
fn get_tracked(state: State<'_, AppState>) -> TrackedResult {
    TrackedResult { ok: true, players: state.tracked.lock().unwrap().clone() }
}

#[tauri::command]
async fn track_player(state: State<'_, AppState>, input: String) -> Result<String, String> {
    let normalized = normalize_player_input(&input)?;
    let player = resolve_player(&normalized).await?;
    let message = format!("Игрок добавлен: {}", player.nickname);
    let mut list = state.tracked.lock().unwrap();
    if let Some(existing) = list.iter_mut().find(|p| p.steam_id == player.steam_id) {
        *existing = player;
    } else {
        list.push(player);
    }
    save_tracked(&list);
    Ok(message)
}

#[tauri::command]
fn untrack_player(state: State<'_, AppState>, id: String) {
    let mut list = state.tracked.lock().unwrap();
    list.retain(|p| p.steam_id != id);
    save_tracked(&list);
}

fn normalize_player_input(input: &str) -> Result<String, String> {
    let value = input.trim();
    if value.len() == 17 && value.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(value.to_string());
    }
    for prefix in ["https://www.battlemetrics.com/players/", "https://battlemetrics.com/players/"] {
        if let Some(rest) = value.strip_prefix(prefix) {
            let id: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if !id.is_empty() {
                return Ok(format!("bm:{id}"));
            }
        }
    }
    Err("Введите SteamID64 (17 цифр) или ссылку BattleMetrics".into())
}

async fn resolve_player(id: &str) -> Result<TrackedPlayer, String> {
    let client = reqwest::Client::builder()
        .user_agent("RustCopilotMobile/0.2")
        .timeout(std::time::Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())?;

    if let Some(bm_id) = id.strip_prefix("bm:") {
        let url = format!("https://battlemetrics.com/players/{bm_id}?include=server");
        let json: serde_json::Value = client.get(url).send().await
            .map_err(|e| format!("BattleMetrics недоступен: {e}"))?
            .error_for_status().map_err(|e| e.to_string())?
            .json().await.map_err(|e| e.to_string())?;
        let attrs = json.pointer("/data/attributes").ok_or("Игрок не найден в BattleMetrics")?;
        let nickname = attrs.get("nickname").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string();
        let online = attrs.get("status").and_then(|v| v.as_str()).unwrap_or("unknown").to_ascii_lowercase();
        let game = json.get("included").and_then(|v| v.as_array()).and_then(|arr| arr.iter()
            .find(|item| item.get("type").and_then(|v| v.as_str()) == Some("server")))
            .and_then(|item| item.pointer("/attributes/name")).and_then(|v| v.as_str()).map(str::to_string);
        return Ok(TrackedPlayer { steam_id: bm_id.to_string(), nickname, online, game, error: None });
    }

    let url = format!("https://steamcommunity.com/profiles/{id}?xml=1");
    let xml = client.get(url).send().await
        .map_err(|e| format!("Steam недоступен: {e}"))?
        .error_for_status().map_err(|e| e.to_string())?
        .text().await.map_err(|e| e.to_string())?;
    let nickname = extract_xml_tag(&xml, "steamID")
        .filter(|s| !s.is_empty())
        .ok_or("Профиль Steam не найден или скрыт")?;
    let state = extract_xml_tag(&xml, "onlineState").unwrap_or_else(|| "unknown".into());
    let online = match state.to_ascii_lowercase().as_str() {
        "online" | "in-game" => "online",
        "offline" => "offline",
        _ => "unknown",
    }.to_string();
    let game = xml.find("<inGameInfo>").and_then(|pos| extract_xml_tag(&xml[pos..], "gameName"))
        .filter(|s| !s.is_empty());
    Ok(TrackedPlayer { steam_id: id.to_string(), nickname, online, game, error: None })
}

fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&close)?;
    let value = xml[start..end].trim();
    let value = value.strip_prefix("<![CDATA[").and_then(|s| s.strip_suffix("]]>")).unwrap_or(value);
    Some(value.trim().to_string())
}

async fn run_demo(
    profile: ServerProfile,
    state: Arc<RwLock<ServerState>>,
    mut rx: mpsc::UnboundedReceiver<Command>,
) {
    {
        let mut current = state.write().unwrap();
        current.connected = true;
        current.info = Some(companion::proto::AppInfo {
            name: format!("{} (DEMO)", profile.name),
            header_image: String::new(), url: String::new(), map: "Procedural".into(),
            map_size: 4000, wipe_time: 0, players: 42, max_players: 200, queued_players: 0,
            seed: Some(12345), salt: Some(1), logo_image: None, nexus: None,
            nexus_id: None, nexus_zone: None,
        });
        current.time = Some(companion::proto::AppTime {
            day_length_minutes: 60.0, time_scale: 1.0, sunrise: 7.0, sunset: 19.0, time: 9.0,
        });
    }
    let mut tick = tokio::time::interval(std::time::Duration::from_secs(3));
    loop {
        tokio::select! {
            _ = tick.tick() => {
                let mut current = state.write().unwrap();
                if let Some(info) = current.info.as_mut() {
                    info.players = 35 + (chrono::Utc::now().timestamp() as u32 % 40);
                }
                if let Some(time) = current.time.as_mut() {
                    time.time = (time.time + 0.05) % 24.0;
                }
            }
            command = rx.recv() => match command {
                None => break,
                Some(Command::SendTeamMessage(text)) => {
                    let mut current = state.write().unwrap();
                    current.chat.push(companion::proto::AppTeamMessage {
                        steam_id: 0, name: "DemoBot".into(), message: format!("echo: {text}"),
                        color: String::new(), time: chrono::Utc::now().timestamp() as u32,
                    });
                }
                _ => {}
            }
        }
    }
    state.write().unwrap().connected = false;
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            app.manage(AppState::new());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_config,
            connect_rustplus,
            disconnect_server,
            get_server_status,
            get_chat,
            send_chat,
            track_player,
            get_tracked,
            untrack_player
        ])
        .run(tauri::generate_context!())
        .expect("error while running MobileCopilot");
}
