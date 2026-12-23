#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod companion;
mod config;

use anyhow::Context;
use companion::client::{self, Command};
use companion::ServerState;
use config::{Config, ServerProfile};
use serde::Serialize;
use std::path::{Path, PathBuf};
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
    data_dir: PathBuf,
    config: Mutex<Config>,
    server: Mutex<Option<ServerHandle>>,
    tracked: Mutex<Vec<TrackedPlayer>>,
}

fn tracked_path(data_dir: &Path) -> PathBuf {
    data_dir.join("tracked.json")
}

fn load_tracked_from(path: &Path) -> Vec<TrackedPlayer> {
    match std::fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str(&raw).unwrap_or_else(|e| {
            tracing::warn!(
                path = %path.display(),
                error = %e,
                "tracked players file is not valid JSON; starting with an empty list"
            );
            Vec::new()
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => {
            tracing::warn!(path = %path.display(), error = %e, "cannot read tracked players file");
            Vec::new()
        }
    }
}

/// Writes the list to a temporary file first, then replaces the old file.
/// A crash during the write never leaves a half-written tracked.json behind.
fn save_tracked_to(path: &Path, players: &[TrackedPlayer]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let raw = serde_json::to_string_pretty(players)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, raw)?;
    std::fs::rename(&tmp, path)
}

fn save_tracked(data_dir: &Path, players: &[TrackedPlayer]) -> Result<(), String> {
    save_tracked_to(&tracked_path(data_dir), players)
        .map_err(|e| format!("Не удалось сохранить список игроков: {e}"))
}

fn upsert_tracked(players: &mut Vec<TrackedPlayer>, player: TrackedPlayer) {
    if let Some(existing) = players.iter_mut().find(|p| p.steam_id == player.steam_id) {
        *existing = player;
    } else {
        players.push(player);
    }
}

impl AppState {
    fn new(app: &tauri::AppHandle) -> anyhow::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Tokio runtime");

        // Use Tauri's native resolver instead of directories::ProjectDirs.
        // On Android this resolves to the app's private writable sandbox;
        // falling back to "." can point into the read-only packaged APK.
        let data_dir = app.path().app_data_dir()?;
        std::fs::create_dir_all(&data_dir)
            .with_context(|| format!("create app data directory {}", data_dir.display()))?;
        let config_path = data_dir.join("config.toml");

        // Preserve the previous desktop config location when upgrading desktop builds.
        #[cfg(not(target_os = "android"))]
        if !config_path.exists() {
            if let Some(legacy) = directories::ProjectDirs::from(
                "app", "rustcopilotpro", "RustCopilotPro"
            ).map(|d| d.config_dir().join("config.toml")) {
                if legacy.exists() {
                    if let Err(e) = std::fs::copy(&legacy, &config_path) {
                        tracing::warn!(error = %e, "could not migrate legacy config");
                    }
                }
            }
        }

        let config = Config::load_from(&config_path).unwrap_or_else(|e| {
            tracing::warn!(error = %e, "cannot load config; using defaults");
            Config::default()
        });
        let tracked = load_tracked_from(&tracked_path(&data_dir));

        Ok(Self {
            runtime,
            data_dir,
            config: Mutex::new(config),
            server: Mutex::new(None),
            tracked: Mutex::new(tracked),
        })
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
        let config_path = state.data_dir.join("config.toml");
        cfg.save_to(&config_path)
            .map_err(|e| format!("Не удалось сохранить настройки: {e}"))?;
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
    let data_dir = state.data_dir.clone();
    let mut list = state.tracked.lock().unwrap();
    upsert_tracked(&mut list, player);
    save_tracked(&data_dir, &list)?;
    Ok(message)
}

#[tauri::command]
fn untrack_player(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let data_dir = state.data_dir.clone();
    let mut list = state.tracked.lock().unwrap();
    list.retain(|p| p.steam_id != id);
    save_tracked(&data_dir, &list)
}

fn normalize_player_input(input: &str) -> Result<String, String> {
    let value = input.trim();
    if value.len() == 17 && value.bytes().all(|b| b.is_ascii_digit()) {
        return Ok(value.to_string());
    }
    let lower = value.to_ascii_lowercase();
    for prefix in [
        "https://www.battlemetrics.com/players/",
        "https://battlemetrics.com/players/",
        "http://www.battlemetrics.com/players/",
        "http://battlemetrics.com/players/",
    ] {
        if lower.starts_with(prefix) {
            let rest = &value[prefix.len()..];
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
        let response = client.get(url).send().await
            .map_err(|e| format!("BattleMetrics недоступен: {e}"))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err("Игрок не найден в BattleMetrics".into());
        }
        let json: serde_json::Value = response
            .error_for_status().map_err(|e| format!("BattleMetrics: {e}"))?
            .json().await.map_err(|e| format!("BattleMetrics: {e}"))?;
        let attrs = json.pointer("/data/attributes").ok_or("Игрок не найден в BattleMetrics")?;
        let nickname = attrs.get("nickname").and_then(|v| v.as_str()).unwrap_or("Unknown").to_string();
        let online = attrs.get("status").and_then(|v| v.as_str()).unwrap_or("unknown").to_ascii_lowercase();
        let game = json.get("included").and_then(|v| v.as_array()).and_then(|arr| arr.iter()
            .find(|item| item.get("type").and_then(|v| v.as_str()) == Some("server")))
            .and_then(|item| item.pointer("/attributes/name")).and_then(|v| v.as_str()).map(str::to_string);
        return Ok(TrackedPlayer { steam_id: bm_id.to_string(), nickname, online, game, error: None });
    }

    let url = format!("https://steamcommunity.com/profiles/{id}?xml=1");
    let response = client.get(url).send().await
        .map_err(|e| format!("Steam недоступен: {e}"))?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Err("Профиль Steam не найден или скрыт".into());
    }
    let xml = response
        .error_for_status().map_err(|e| format!("Steam: {e}"))?
        .text().await.map_err(|e| format!("Steam: {e}"))?;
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
            app.manage(AppState::new(app.handle())?);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(steam_id: &str, nickname: &str) -> TrackedPlayer {
        TrackedPlayer {
            steam_id: steam_id.into(),
            nickname: nickname.into(),
            online: "online".into(),
            game: None,
            error: None,
        }
    }

    fn temp_file(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mobilecopilot-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn tracked_players_roundtrip() {
        let path = temp_file("tracked.json");
        let players = vec![sample("76561198000000001", "Alpha"), sample("bm:12345", "Beta")];
        save_tracked_to(&path, &players).unwrap();
        let loaded = load_tracked_from(&path);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].steam_id, "76561198000000001");
        assert_eq!(loaded[1].nickname, "Beta");
        assert!(!path.with_extension("json.tmp").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tracked_missing_or_corrupt_file_gives_empty_list() {
        let path = temp_file("tracked.json");
        assert!(load_tracked_from(&path).is_empty());
        std::fs::write(&path, "{not json").unwrap();
        assert!(load_tracked_from(&path).is_empty());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn upsert_replaces_duplicate_player() {
        let mut list = vec![sample("1", "Old")];
        upsert_tracked(&mut list, sample("1", "New"));
        upsert_tracked(&mut list, sample("2", "Other"));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].nickname, "New");
        assert_eq!(list[1].steam_id, "2");
    }

    #[test]
    fn normalize_accepts_steam_and_battlemetrics_links() {
        assert_eq!(normalize_player_input(" 76561198000000000 ").unwrap(), "76561198000000000");
        for url in [
            "https://www.battlemetrics.com/players/12345",
            "https://battlemetrics.com/players/12345/",
            "http://www.battlemetrics.com/players/12345?ref=x",
            "http://battlemetrics.com/players/12345",
            "HTTPS://WWW.BattleMetrics.com/players/12345",
        ] {
            assert_eq!(normalize_player_input(url).unwrap(), "bm:12345", "{url}");
        }
        assert!(normalize_player_input("123").is_err());
        assert!(normalize_player_input("https://battlemetrics.com/players/").is_err());
        assert!(normalize_player_input("https://example.com/players/1").is_err());
    }

    #[test]
    fn extract_xml_tag_handles_plain_and_cdata() {
        let xml = "<response><steamID>Nick</steamID><onlineState><![CDATA[in-game]]></onlineState></response>";
        assert_eq!(extract_xml_tag(xml, "steamID").as_deref(), Some("Nick"));
        assert_eq!(extract_xml_tag(xml, "onlineState").as_deref(), Some("in-game"));
        assert_eq!(extract_xml_tag(xml, "missing"), None);
    }
}
