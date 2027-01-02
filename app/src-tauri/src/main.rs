// RustCopilotPro — Tauri edition. Ядро: конфиг, подключение, бот, статусы.
// Остальные вкладки подключаются командами поверх этого же состояния.
// Без консольного окна в release-сборке.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod audio_booster;
mod bot;
mod cameras;
mod chat_commands;
mod companion;
mod config;
mod enemies;
mod genetics;
mod gene_scan;
mod items;
mod knowledge;
mod net_policy;
mod power;
mod recycler;
mod servers;
mod server_detection;
mod timers;
mod tracker;
mod tweaks;

use config::Config;
use net_policy::{Action, NetPolicy, NetworkMode};
use servers::ServerManager;
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc::UnboundedSender;

struct RustPlusSetupProcess {
    pid: u32,
    /// Режим helper'а: `--setup`, `--pair-existing` или `--diagnose`.
    mode: String,
    child: Child,
    stdin: Option<ChildStdin>,
}
impl Drop for RustPlusSetupProcess {
    fn drop(&mut self) {
        // Do not leave an FCM listener running after the desktop app exits.
        let _ = self.child.kill();
    }
}

pub struct AppState {
    pub runtime: tokio::runtime::Runtime,
    pub cfg: Mutex<Config>,
    /// One gate for every outgoing connection (Rust+, Telegram, Discord, Steam).
    pub policy: Arc<NetPolicy>,
    /// Temporary helper process used to register Rust+ and receive in-game pairing pushes.
    rustplus_setup: Mutex<Option<RustPlusSetupProcess>>,
    pub manager: Mutex<ServerManager>,
    pub alerts: Mutex<Option<alerts::AlertBus>>,
    pub bot_handle: Mutex<Option<bot::BotHandle>>,
    /// Канал ответов UI -> бот ( бот сам забирает их в Telegram).
    pub bot_reply_tx: Mutex<Option<UnboundedSender<String>>>,
    /// Имена умных устройств: [(entity_id, название)] — devices.json.
    pub devices: Mutex<Vec<(u32, String)>>,
    /// Отслеживаемые игроки (трекер) — tracked.json.
    pub tracked: Mutex<Vec<u64>>,
    /// Последние статусы отслеживаемых игроков.
    pub enemy_statuses: Mutex<Vec<enemies::EnemyStatus>>,
    /// Досье отслеживаемых: SteamID -> заметка (dossier.json).
    pub dossiers: Mutex<std::collections::HashMap<String, String>>,
    /// Последнее известное состояние: (онлайн, сервер) — для diff-событий.
    pub enemy_states: Mutex<std::collections::HashMap<u64, (bool, Option<String>)>>,
    /// Уже оповещённые метки взрывов: (сервер, marker id).
    pub seen_explosions: Mutex<std::collections::HashSet<(String, u32)>>,
    /// Последнее состояние сигнализаций: (сервер, entity id).
    pub alarm_states: Mutex<std::collections::HashMap<(String, u32), bool>>,
    /// Аудио-бустер: усиление звука системы.
    pub audio_booster: audio_booster::AudioBooster,
}

fn data_file(name: &str) -> std::path::PathBuf {
    let dir = Config::data_dir();
    std::fs::create_dir_all(&dir).ok();
    dir.join(name)
}

fn load_json<T: serde::de::DeserializeOwned + Default>(name: &str) -> T {
    std::fs::read_to_string(data_file(name))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_json<T: serde::Serialize>(name: &str, value: &T) {
    if let Ok(s) = serde_json::to_string_pretty(value) {
        let _ = std::fs::write(data_file(name), s);
    }
}

impl AppState {
    fn new(cfg: Config) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let handle = runtime.handle().clone();
        // Safe and Offline Mode forbid auto-connect and every request at launch.
        let policy = NetPolicy::new(cfg.network_mode());
        let manager = ServerManager::new_with_options(
            handle,
            &cfg.servers,
            cfg.auto_connect,
            policy.clone(),
        );
        let alerts = alerts::AlertBus::new(
            cfg.notifications.clone(),
            runtime.handle().clone(),
            policy.clone(),
        );
        Self {
            runtime,
            cfg: Mutex::new(cfg),
            policy,
            rustplus_setup: Mutex::new(None),
            manager: Mutex::new(manager),
            alerts: Mutex::new(Some(alerts)),
            bot_handle: Mutex::new(None),
            bot_reply_tx: Mutex::new(None),
            devices: Mutex::new(load_json::<Vec<(u32, String)>>("devices.json")),
            tracked: Mutex::new(load_json::<Vec<u64>>("tracked.json")),
            enemy_statuses: Mutex::new(Vec::new()),
            dossiers: Mutex::new(load_json::<std::collections::HashMap<String, String>>("dossier.json")),
            enemy_states: Mutex::new(std::collections::HashMap::new()),
            seen_explosions: Mutex::new(std::collections::HashSet::new()),
            alarm_states: Mutex::new(std::collections::HashMap::new()),
            audio_booster: audio_booster::AudioBooster::new(),
        }
    }
}



// ---------- автоматическое получение Rust+ credentials ----------

fn rustplus_setup_helper_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    let name = "RustCopilot.RustPlusSetup.exe";
    let mut candidates = Vec::new();

    if let Ok(resources) = app.path().resource_dir() {
        candidates.push(resources.join(name));
        candidates.push(resources.join("resources").join(name));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join(name));
            candidates.push(dir.join("resources").join(name));
        }
    }
    candidates.push(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../rustplus-setup/bin/Release/net10.0/win-x64/publish")
            .join(name),
    );

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            "Не найден встроенный Rust+ setup helper. Установщик должен содержать RustCopilot.RustPlusSetup.exe; для локальной сборки сначала опубликуй проект app/rustplus-setup.".to_string()
        })
}

/// Сохранённая регистрация FCM. Если она есть, ожидание сопряжения можно
/// включить без повторного входа через Steam.
fn rustplus_registration_exists() -> bool {
    Config::data_dir().join("rustplus-fcm.dat").is_file()
}

/// Держит ожидание сопряжения включённым: после первого входа через Steam и
/// после каждого нового сервера. Пользователю остаётся только нажать в Rust
/// Esc → Rust+ → Pair with Server; данные приходят сами.
fn arm_rustplus_pairing_listener(app: AppHandle, delay: std::time::Duration) {
    if !rustplus_registration_exists() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        {
            let state = app.state::<AppState>();
            if !state.policy.allow(Action::ManualRequest) {
                return;
            }
            // Уже работает другой helper (например, полный вход через Steam):
            // второй слушатель не запускаем и чужой процесс не заменяем.
            if state.rustplus_setup.lock().unwrap().is_some() {
                return;
            }
        }
        let _ = launch_rustplus_setup_with_option(
            app.clone(),
            &app.state::<AppState>(),
            "--pair-existing",
            false,
        );
    });
}

/// После события `paired` helper завершается не мгновенно: дожидаемся, пока
/// слот освободится, и только потом снова включаем ожидание следующего сервера.
fn rearm_rustplus_pairing_listener(app: AppHandle, delay: std::time::Duration) {
    if !rustplus_registration_exists() {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(delay);
        for _ in 0..40 {
            {
                let state = app.state::<AppState>();
                if !state.policy.allow(Action::ManualRequest) {
                    return;
                }
                if state.rustplus_setup.lock().unwrap().is_none() {
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        {
            let state = app.state::<AppState>();
            if !state.policy.allow(Action::ManualRequest) {
                return;
            }
            if state.rustplus_setup.lock().unwrap().is_some() {
                return;
            }
        }
        let _ = launch_rustplus_setup_with_option(
            app.clone(),
            &app.state::<AppState>(),
            "--pair-existing",
            false,
        );
    });
}

fn finish_rustplus_setup_process(app: &AppHandle, pid: u32) {
    let state = app.state::<AppState>();
    let process = {
        let mut slot = state.rustplus_setup.lock().unwrap();
        if slot.as_ref().map(|process| process.pid) != Some(pid) {
            // Another helper has taken the slot since (explicit setup): leave it alone.
            return;
        }
        slot.take().expect("checked above")
    };
    let mode = process.mode.clone();
    let mut process = process;
    // Outside the lock: a helper that closed its output but still runs must not
    // hold the slot. Its real exit code is read after that.
    let _ = process.child.kill();
    let code = process.child.wait().ok().and_then(|status| status.code());
    drop(process);
    // Успешный явный `--setup` (код 0) сам перевзводит слушатель событием
    // `paired`; код 2 — отмена пользователем, её уважаем. Во всех остальных
    // случаях (обрыв сети, ошибка helper'а, неудачный явный вход через Steam)
    // фоновое ожидание нужно вернуть, иначе следующий сервер уже не поймается.
    let paired_ok = code == Some(0) && mode != "--pair-existing";
    if code != Some(2) && !paired_ok {
        // A failed helper is retried more slowly so a broken setup does not
        // turn into a stream of error messages.
        let delay = if code == Some(1) { 60 } else { 5 };
        rearm_rustplus_pairing_listener(app.clone(), std::time::Duration::from_secs(delay));
    }
}

fn upsert_rustplus_server(
    cfg: &mut Config,
    name: &str,
    server_id: &str,
    steam_id: u64,
    player_token: i32,
    pairing_ip: &str,
    pairing_port: u16,
    auth_token: Option<String>,
) -> Result<(), String> {
    // All servers paired to the same Steam account share the Steam Rust+ auth token.
    // Reusing the registration also works with older DPAPI files: recover the token
    // from an already saved profile if the helper has no token in its stored payload.
    let existing_auth_token = cfg
        .servers
        .iter()
        .find(|profile| profile.steam_id == steam_id)
        .and_then(|profile| profile.companion_auth_token.clone());
    let final_auth_token = auth_token.or(existing_auth_token);

    // A token refresh should update every profile on this Steam account, not just
    // the server that happened to be paired during the refresh.
    if let Some(token) = &final_auth_token {
        for profile in cfg.servers.iter_mut().filter(|profile| profile.steam_id == steam_id) {
            profile.companion_auth_token = Some(token.clone());
        }
    }

    // Pairing a new server must not overwrite the user's current server profile.
    // Re-pairing the same GUID updates that profile and moves it to the top of the list.
    let existing_index = cfg
        .servers
        .iter()
        .position(|profile| profile.server_id.eq_ignore_ascii_case(server_id));
    let mut profile = existing_index
        .map(|index| cfg.servers.remove(index))
        .unwrap_or_default();

    if profile.id.trim().is_empty() {
        profile.id = uuid::Uuid::new_v4().to_string();
    }
    profile.name = name.to_string();
    profile.server_id = server_id.to_string();
    profile.player_token = player_token;
    profile.steam_id = steam_id;
    // Keep the pairing endpoint for reference, but use the modern Facepunch relay by default.
    // `ip`/`port` are reserved for the explicitly selected legacy direct WebSocket path.
    // A server may advertise no direct endpoint: the Facepunch relay needs only
    // Server ID, SteamID64 and Player Token, so an empty endpoint is valid.
    profile.pairing_ip = Some(pairing_ip.to_string()).filter(|value| !value.trim().is_empty());
    profile.pairing_port = Some(pairing_port).filter(|value| *value > 0);
    profile.ip = None;
    profile.port = None;
    profile.companion_auth_token = final_auth_token.clone();
    profile.demo = false;
    profile.enabled = true;

    cfg.servers.insert(0, profile);
    Ok(())
}

#[cfg(test)]
mod rustplus_setup_tests {
    use super::{upsert_rustplus_server, Config};
    use crate::config::ServerProfile;

    fn existing_server() -> ServerProfile {
        ServerProfile {
            id: "old-profile".into(),
            name: "Old server".into(),
            server_id: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(),
            player_token: 111,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: Some("192.0.2.10".into()),
            pairing_port: Some(28082),
            companion_auth_token: Some("old-auth-token".into()),
            demo: false,
            enabled: true,
        }
    }

    #[test]
    fn pairing_adds_a_second_server_without_overwriting_the_first() {
        let mut cfg = Config::default();
        cfg.servers.push(existing_server());

        upsert_rustplus_server(
            &mut cfg,
            "New server",
            "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb",
            76561198000000000,
            222,
            "192.0.2.20",
            28082,
            None,
        )
        .expect("same-account profile should reuse the stored auth token");

        assert_eq!(cfg.servers.len(), 2);
        assert_eq!(cfg.servers[0].name, "New server");
        assert_eq!(cfg.servers[0].player_token, 222);
        assert_eq!(cfg.servers[1].name, "Old server");
        assert_eq!(cfg.servers[1].server_id, "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa");
    }

    #[test]
    fn re_pairing_updates_the_matching_server_and_refreshes_account_tokens() {
        let mut cfg = Config::default();
        cfg.servers.push(existing_server());
        cfg.servers.push(ServerProfile {
            id: "second-profile".into(),
            name: "Second server".into(),
            server_id: "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb".into(),
            player_token: 222,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: None,
            pairing_port: None,
            companion_auth_token: Some("old-auth-token".into()),
            demo: false,
            enabled: true,
        });

        upsert_rustplus_server(
            &mut cfg,
            "Renamed server",
            "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
            76561198000000000,
            333,
            "192.0.2.30",
            28082,
            Some("refreshed-auth-token".into()),
        )
        .expect("fresh token should be accepted");

        assert_eq!(cfg.servers.len(), 2);
        assert_eq!(cfg.servers[0].name, "Renamed server");
        assert_eq!(cfg.servers[0].player_token, 333);
        assert_eq!(cfg.servers[1].name, "Second server");
        assert!(cfg.servers.iter().all(|profile| {
            profile.companion_auth_token.as_deref() == Some("refreshed-auth-token")
        }));
    }

    #[test]
    fn a_repeated_pairing_notification_is_recognised_as_already_saved() {
        use super::pairing_is_already_saved;
        let mut cfg = Config::default();
        cfg.servers.push(existing_server());

        let same = |token: Option<&str>| {
            pairing_is_already_saved(
                &cfg,
                "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
                111,
                76561198000000000,
                "Old server",
                token,
            )
        };

        // Same server (other letter case), token, account and name.
        assert!(same(None));
        assert!(same(Some("old-auth-token")));
        // A refreshed Steam token or a new player token is new information.
        assert!(!same(Some("refreshed-auth-token")));
        assert!(!pairing_is_already_saved(
            &cfg,
            "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
            222,
            76561198000000000,
            "Old server",
            None
        ));
        // Another server or account is a new pairing.
        assert!(!pairing_is_already_saved(
            &cfg,
            "BBBBBBBB-BBBB-BBBB-BBBB-BBBBBBBBBBBB",
            111,
            76561198000000000,
            "Old server",
            None
        ));
        assert!(!pairing_is_already_saved(
            &cfg,
            "AAAAAAAA-AAAA-AAAA-AAAA-AAAAAAAAAAAA",
            111,
            76561198000000001,
            "Old server",
            None
        ));
    }
}

/// A pairing notification repeats a saved server when the server, the player
/// token, the Steam account and the name are all the same, and it brings no new
/// Steam auth token. Such a notification changes nothing and must not restart
/// the connection.
fn pairing_is_already_saved(
    cfg: &Config,
    server_id: &str,
    player_token: i32,
    steam_id: u64,
    name: &str,
    auth_token: Option<&str>,
) -> bool {
    cfg.servers.iter().any(|profile| {
        profile.server_id.eq_ignore_ascii_case(server_id)
            && profile.player_token == player_token
            && profile.steam_id == steam_id
            && profile.name == name
            && auth_token.map_or(true, |token| {
                profile.companion_auth_token.as_deref() == Some(token)
            })
    })
}

fn save_rustplus_pairing(app: &AppHandle, payload: &serde_json::Value) -> Result<serde_json::Value, String> {
    // Not every pairing notification carries a direct Rust+ endpoint. The modern
    // Facepunch Companion Socket works from Server ID + SteamID64 + Player Token,
    // so a missing endpoint must not fail the whole pairing.
    let ip = payload
        .get("ip")
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_string();
    let port = payload
        .get("port")
        .and_then(|v| v.as_u64())
        .and_then(|v| u16::try_from(v).ok())
        .unwrap_or(0);
    let steam_id_text = payload
        .get("playerId")
        .or_else(|| payload.get("steamId"))
        .or_else(|| payload.get("steam_id"))
        .and_then(|v| v.as_str())
        .ok_or("Уведомление сопряжения не содержит SteamID64")?;
    let steam_id = steam_id_text
        .parse::<u64>()
        .map_err(|_| "SteamID64 в уведомлении некорректен")?;
    let player_token = payload
        .get("playerToken")
        .and_then(|v| v.as_i64())
        .and_then(|v| i32::try_from(v).ok())
        .ok_or("Player Token в уведомлении некорректен")?;
    let server_id = payload
        .get("serverId")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .ok_or("Уведомление сопряжения не содержит Server ID")?
        .to_string();
    let name = payload
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .unwrap_or("Rust Server")
        .to_string();
    let auth_token = payload
        .get("steamAuthToken")
        .or_else(|| payload.get("authToken"))
        .or_else(|| payload.get("companionAuthToken"))
        .or_else(|| payload.get("auth_token"))
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .map(str::to_string);

    let had_token = auth_token.is_some();
    let state = app.state::<AppState>();
    let (profiles, saved_name) = {
        let mut cfg = state.cfg.lock().unwrap();
        if pairing_is_already_saved(&cfg, &server_id, player_token, steam_id, &name, auth_token.as_deref()) {
            // The same pairing delivered a second time. Saving it again would restart
            // the Rust+ connection and clear the map for no change at all.
            return Ok(serde_json::json!({
                "name": name,
                "duplicate": true,
                "message": format!("Сервер «{name}» уже сохранён, новых данных нет."),
            }));
        }
        upsert_rustplus_server(
            &mut cfg,
            &name,
            &server_id,
            steam_id,
            player_token,
            &ip,
            port,
            auth_token,
        )?;
        cfg.save().map_err(|e| format!("Не удалось сохранить Rust+ профиль: {e}"))?;
        (cfg.servers.clone(), name.clone())
    };

    let restart_ok = match state.manager.lock().unwrap().restart(&profiles) {
        Ok(()) => true,
        Err(error) => {
            tracing::warn!(%error, "Rust+ profile saved, but automatic connection restart failed");
            false
        }
    };

    Ok(serde_json::json!({
        "name": saved_name,
        "ip": ip,
        "port": port,
        "steam_id": steam_id.to_string(),
        "message": if !had_token {
            "Параметры получены, но Steam Rust+ Auth Token не пришёл. Сервер сохранён; Facepunch relay недоступен, используйте IP и порт из app.info или настройте Rust+ через Steam заново."
        } else if restart_ok {
            "Параметры получены и сохранены. Подключение Rust+ перезапущено."
        } else {
            "Параметры получены и сохранены. Нажми «Подключиться», чтобы начать соединение."
        }
    }))
}

fn handle_rustplus_setup_line(app: &AppHandle, line: &str) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let Ok(event) = serde_json::from_str::<serde_json::Value>(line) else {
        // Surface unparseable helper output so a broken integration is visible
        // instead of silently swallowing every event.
        let _ = app.emit(
            "rustplus-setup-error",
            serde_json::json!({ "message": format!("Не удалось разобрать ответ helper'а: {}", line.chars().take(200).collect::<String>()) }),
        );
        return;
    };
    let kind = event.get("type").and_then(|v| v.as_str()).unwrap_or_default();
    let payload = event.get("payload").cloned().unwrap_or(serde_json::Value::Null);

    let emit_outcome = match kind {
        "status" => app.emit("rustplus-setup-progress", payload.clone()),
        "diagnostic" | "diagnostics_complete" => app.emit("rustplus-setup-diagnostic", payload.clone()),
        "fcm_diagnostic" => app.emit("rustplus-setup-fcm-diagnostic", payload.clone()),
        "login_url" => app.emit("rustplus-setup-login-url", payload.clone()),
        "manual_login_required" => app.emit("rustplus-setup-manual-login", payload.clone()),
        "paired" => match save_rustplus_pairing(app, &payload) {
            Ok(summary) => {
                // A repeated notification is not a new pairing: the map and the
                // connection stay as they are. Only the listener is armed again.
                let outcome = if summary.get("duplicate").and_then(|v| v.as_bool()) == Some(true) {
                    Ok(())
                } else {
                    app.emit("rustplus-setup-complete", summary)
                };
                // Helper завершается после первого сервера. Включаем ожидание
                // снова, чтобы следующий сервер тоже подхватился сам.
                rearm_rustplus_pairing_listener(app.clone(), std::time::Duration::from_secs(2));
                outcome
            }
            Err(error) => app.emit("rustplus-setup-error", serde_json::json!({ "message": error })),
        },
        "error" | "cancelled" => {
            app.emit(
                if kind == "error" { "rustplus-setup-error" } else { "rustplus-setup-cancelled" },
                payload.clone(),
            )
        }
        _ => Ok(()),
    };
    if let Err(error) = emit_outcome {
        tracing::warn!(%error, "Rust+ setup event could not reach the UI");
    }
}

fn rustplus_setup_started_message(mode: &str) -> String {
    match mode {
        "--diagnose" => "Проверка сетевой доступности запущена.".into(),
        "--pair-existing" => "Ожидаю сопряжение. В Rust нажмите Esc → Rust+ → Pair with Server. Данные придут сами.".into(),
        _ => "Запущена автоматическая настройка Rust+.".into(),
    }
}

fn launch_rustplus_setup(
    app: AppHandle,
    state: &AppState,
    mode: &str,
) -> Result<String, String> {
    launch_rustplus_setup_with_option(app, state, mode, true)
}

/// `replace_running = false` используется фоновым ожиданием: оно не должно
/// прерывать явно запущенную пользователем настройку. Явный запуск (кнопки)
/// заменяет фоновый `--pair-existing`, иначе полный вход через Steam был бы
/// заблокирован вечным слушателем.
fn launch_rustplus_setup_with_option(
    app: AppHandle,
    state: &AppState,
    mode: &str,
    replace_running: bool,
) -> Result<String, String> {
    ensure_manual_rustplus_allowed(&state.policy)?;

    {
        let mut slot = state.rustplus_setup.lock().unwrap();
        let running_mode = match slot.as_mut() {
            Some(process) => {
                let still_running = process
                    .child
                    .try_wait()
                    .map_err(|error| format!("Не удалось проверить процесс настройки Rust+: {error}"))?
                    .is_none();
                still_running.then(|| process.mode.clone())
            }
            None => None,
        };
        if let Some(running_mode) = running_mode {
            if running_mode == mode {
                // Тот же режим уже выполняется (например, фоновое ожидание
                // сопряжения): это не ошибка, просто сообщаем статус.
                return Ok(rustplus_setup_started_message(mode));
            }
            if !replace_running {
                return Err("Настройка Rust+ уже выполняется.".into());
            }
        }
        if slot.is_some() {
            // Завершившийся helper или заменяемый фоновый слушатель:
            // Drop структуры завершает дочерний процесс.
            slot.take();
        }
    }

    let helper = rustplus_setup_helper_path(&app)?;
    let state_dir = Config::data_dir();
    std::fs::create_dir_all(&state_dir).map_err(|e| format!("Не удалось создать папку данных: {e}"))?;

    let mut command = Command::new(&helper);
    command
        .arg(mode)
        .arg("--state-dir")
        .arg(&state_dir)
        .current_dir(helper.parent().unwrap_or_else(|| std::path::Path::new(".")))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }

    let mut child = command.spawn().map_err(|e| format!("Не удалось запустить Rust+ helper: {e}"))?;
    let pid = child.id();
    let stdout = child.stdout.take().ok_or("Не удалось открыть канал статуса Rust+ helper")?;
    let stderr = child.stderr.take();
    let stdin = child.stdin.take();

    {
        let mut slot = state.rustplus_setup.lock().unwrap();
        *slot = Some(RustPlusSetupProcess { pid, mode: mode.to_string(), child, stdin });
    }

    if let Some(stderr) = stderr {
        // Do not forward helper stderr: upstream diagnostics may contain credential material.
        std::thread::spawn(move || {
            for _line in BufReader::new(stderr).lines() {}
        });
    }

    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().flatten() {
            handle_rustplus_setup_line(&app, &line);
        }
        finish_rustplus_setup_process(&app, pid);
    });

    Ok(rustplus_setup_started_message(mode))
}

#[tauri::command]
fn start_rustplus_setup(
    app: AppHandle,
    state: State<AppState>,
    reuse_registration: bool,
) -> Result<String, String> {
    let mode = if reuse_registration { "--pair-existing" } else { "--setup" };
    launch_rustplus_setup(app, &state, mode)
}

/// Состояние готовности Rust+ для плашки «Подключение в один клик».
#[derive(serde::Serialize)]
struct RustPlusSetupState {
    /// Есть ли сохранённая регистрация FCM (Steam уже связывался).
    registered: bool,
    /// Текущий режим helper'а: `--pair-existing`, `--setup`, `--diagnose` или null.
    mode: Option<String>,
}

/// Только читает слот, не забирая процесс: иначе поток чтения helper'а не
/// увидит свой PID и не перевзведёт фоновое ожидание сопряжения.
#[tauri::command]
fn rustplus_setup_state(state: State<AppState>) -> RustPlusSetupState {
    let mode = state
        .rustplus_setup
        .lock()
        .unwrap()
        .as_ref()
        .map(|process| process.mode.clone());
    RustPlusSetupState {
        registered: rustplus_registration_exists(),
        mode,
    }
}

/// Одна кнопка «Подключить сервер»: если Steam уже связан, сразу ждём
/// Pair with Server из игры; иначе запускаем полный вход через Steam.
#[tauri::command]
fn quick_connect_rustplus(app: AppHandle, state: State<AppState>) -> Result<String, String> {
    let mode = if rustplus_registration_exists() {
        "--pair-existing"
    } else {
        "--setup"
    };
    launch_rustplus_setup(app, &state, mode)
}

#[tauri::command]
fn diagnose_rustplus_setup(app: AppHandle, state: State<AppState>) -> Result<String, String> {
    launch_rustplus_setup(app, &state, "--diagnose")
}

#[tauri::command]
fn submit_rustplus_login_address(state: State<AppState>, address: String) -> Result<(), String> {
    let address = address.trim();
    if address.is_empty()
        || address.len() > 8192
        || address.chars().any(|character| character == '\r' || character == '\n')
        || !address.starts_with("rust-plus://rust-auth-session?")
    {
        return Err("Вставь одну строку полного адреса, начинающегося с rust-plus://rust-auth-session?".into());
    }
    let mut slot = state.rustplus_setup.lock().unwrap();
    let process = slot.as_mut().ok_or("Процесс настройки Rust+ уже завершился.")?;
    let stdin = process.stdin.as_mut().ok_or("Канал ввода Rust+ helper закрыт.")?;
    stdin.write_all(address.as_bytes()).map_err(|e| format!("Не удалось передать адрес авторизации: {e}"))?;
    stdin.write_all(b"\n").map_err(|e| format!("Не удалось завершить ввод адреса: {e}"))?;
    stdin.flush().map_err(|e| format!("Не удалось отправить адрес авторизации: {e}"))?;
    Ok(())
}

#[tauri::command]
fn cancel_rustplus_setup(state: State<AppState>) -> Result<(), String> {
    let mut slot = state.rustplus_setup.lock().unwrap();
    let process = slot.as_mut().ok_or("Сейчас настройка Rust+ не выполняется.")?;
    let stdin = process.stdin.as_mut().ok_or("Канал управления Rust+ helper закрыт.")?;
    stdin
        .write_all(b"__RUSTCOPILOT_CANCEL_SETUP__\n")
        .map_err(|e| format!("Не удалось отправить команду отмены Rust+: {e}"))?;
    stdin
        .flush()
        .map_err(|e| format!("Не удалось отправить команду отмены Rust+: {e}"))?;
    Ok(())
}

// ---------- команды ----------

#[tauri::command]
fn get_config(state: State<AppState>) -> Config {
    state.cfg.lock().unwrap().clone()
}

/// Applies notification settings to the live alert bus so saved changes take
/// effect without restarting the app.
fn apply_notifications(state: &AppState, cfg: &config::NotificationsCfg) {
    if let Some(bus) = state.alerts.lock().unwrap().as_mut() {
        bus.set_cfg(cfg.clone());
    }
}

/// Saves settings from the UI and applies the live network mode.
/// The live mode wins, so the saved settings never revert a mode change, and
/// the mode step writes nothing: no old copy can land on top of new settings.
#[tauri::command]
fn save_config(state: State<AppState>, cfg: Config) -> Result<(), String> {
    let mode = state.policy.mode();
    let cfg = merge_saved_config(cfg, mode);
    cfg.save().map_err(|e| e.to_string())?;
    apply_notifications(&state, &cfg.notifications);
    *state.cfg.lock().unwrap() = cfg;
    apply_network_mode(&state, mode);
    Ok(())
}

/// Puts the live network mode into settings that come from the UI.
fn merge_saved_config(mut cfg: Config, live_mode: NetworkMode) -> Config {
    cfg.set_network_mode(live_mode);
    cfg
}

/// Applies a network mode to the live app without writing the config file.
/// The caller stores the mode in the config and saves it once, so settings and
/// the mode cannot overwrite each other.
fn apply_network_mode(state: &AppState, mode: NetworkMode) {
    state.policy.set_mode(mode);
    if mode != NetworkMode::Normal {
        // Safe and Offline Mode stop the Telegram long poll at once.
        halt_bot(state);
    }
    state.manager.lock().unwrap().apply_mode(mode);
}

/// Writes the new mode with one save. `cfg` is updated only after the write
/// succeeds, so a failed save keeps the previous mode in memory and on disk.
fn persist_mode(
    cfg: &mut Config,
    mode: NetworkMode,
    save: impl FnOnce(&Config) -> anyhow::Result<()>,
) -> anyhow::Result<()> {
    let next = merge_saved_config(cfg.clone(), mode);
    save(&next)?;
    *cfg = next;
    Ok(())
}

/// Stores the mode in the config once and applies it. A failed save leaves the
/// previous mode in memory, on disk and in the network policy, so the UI can go
/// back to the mode that is in use.
fn set_mode_and_save(state: &AppState, mode: NetworkMode) -> Result<(), String> {
    {
        let mut cfg = state.cfg.lock().unwrap();
        persist_mode(&mut cfg, mode, |next| next.save()).map_err(|e| e.to_string())?;
    }
    apply_network_mode(state, mode);
    Ok(())
}

/// Sets the network mode (normal, safe or offline).
#[tauri::command]
fn set_network_mode(state: State<AppState>, mode: String) -> Result<(), String> {
    let mode = NetworkMode::parse(&mode)
        .ok_or_else(|| format!("неизвестный сетевой режим: {mode}"))?;
    set_mode_and_save(&state, mode)
}

/// Mode plus the list of allowed and stopped network actions for the UI.
#[tauri::command]
fn get_network_mode(state: State<AppState>) -> serde_json::Value {
    let mode = state.policy.mode();
    let actions: Vec<serde_json::Value> = state
        .policy
        .describe()
        .into_iter()
        .map(|(label, allowed, reason)| {
            serde_json::json!({ "label": label, "allowed": allowed, "reason": reason })
        })
        .collect();
    serde_json::json!({
        "mode": mode.as_str(),
        "label": mode.label(),
        "description": mode.description(),
        "actions": actions,
    })
}

/// Safe Mode wrapper kept for the first version of the setting.
/// Turning it off never connects anything by itself.
#[tauri::command]
fn set_safe_mode(state: State<AppState>, enabled: bool) -> Result<(), String> {
    set_mode_and_save(
        &state,
        if enabled {
            NetworkMode::Safe
        } else {
            NetworkMode::Normal
        },
    )
}

/// Состояние режима для интерфейса: включён ли Safe Mode.
#[tauri::command]
fn get_safe_mode(state: State<AppState>) -> bool {
    state.manager.lock().unwrap().safe_mode()
}

/// Reject manual Rust+ requests when Offline Mode is active.
fn ensure_manual_rustplus_allowed(policy: &NetPolicy) -> Result<(), String> {
    if policy.allow(Action::ManualRequest) {
        Ok(())
    } else {
        Err(servers::offline_error())
    }
}

/// Сохраняет конфиг и перезапускает подключения к серверам.
#[tauri::command]
fn connect_server(state: State<AppState>, cfg: Config) -> Result<(), String> {
    // Offline Mode forbids the manual connection too: no socket at all.
    ensure_manual_rustplus_allowed(&state.policy)?;
    // The profile in the form is the server to connect. A half-filled profile
    // must fail loudly, so an older saved server never takes its place.
    match cfg.servers.first() {
        Some(profile) if servers::profile_is_usable(profile) => {}
        _ => return Err(
            "Сервер не подключён: нужны SteamID64, Player Token и адрес (IP + порт или Server ID). Проверьте поля формы.".into()
        ),
    }
    cfg.save().map_err(|e| e.to_string())?;
    let profiles = cfg.servers.clone();
    apply_notifications(&state, &cfg.notifications);
    *state.cfg.lock().unwrap() = cfg;
    state.manager.lock().unwrap().restart(&profiles)
}

/// Убирает сохранённый сервер из списка. Ошибка, если такого id нет.
fn remove_saved_server(cfg: &mut Config, id: &str) -> Result<(), String> {
    let before = cfg.servers.len();
    cfg.servers.retain(|profile| profile.id != id);
    if cfg.servers.len() == before {
        return Err("Сохранённый сервер не найден".into());
    }
    Ok(())
}

/// Делает сохранённый сервер активным: переносит его в начало списка.
fn activate_saved_server(cfg: &mut Config, id: &str) -> Result<(), String> {
    let index = cfg
        .servers
        .iter()
        .position(|profile| profile.id == id)
        .ok_or_else(|| "Сохранённый сервер не найден".to_string())?;
    let mut profile = cfg.servers.remove(index);
    profile.enabled = true;
    cfg.servers.insert(0, profile);
    Ok(())
}

/// Removes a saved server from config.toml and stops its connection.
/// The next saved server (if any) becomes active.
#[tauri::command]
fn delete_server(state: State<AppState>, id: String) -> Result<Config, String> {
    let cfg = {
        let mut cfg = state.cfg.lock().unwrap();
        remove_saved_server(&mut cfg, &id)?;
        cfg.save().map_err(|e| e.to_string())?;
        cfg.clone()
    };
    // Config is already saved; a blocked reconnect must not undo the delete.
    if let Err(error) = state.manager.lock().unwrap().restart(&cfg.servers) {
        tracing::warn!(%error, "server deleted, reconnect restarted later");
    }
    Ok(cfg)
}

/// Makes a saved server the active one: it moves to the front, so the form,
/// auto-connect and every live tab use this server only.
#[tauri::command]
fn set_active_server(state: State<AppState>, id: String) -> Result<Config, String> {
    let cfg = {
        let mut cfg = state.cfg.lock().unwrap();
        activate_saved_server(&mut cfg, &id)?;
        cfg.save().map_err(|e| e.to_string())?;
        cfg.clone()
    };
    // Выбор уже сохранён. В Offline Mode переподключение запрещено, но это не
    // должно отменять выбор: иначе UI вернул бы в списке старый сервер.
    if let Err(error) = state.manager.lock().unwrap().restart(&cfg.servers) {
        tracing::warn!(%error, "active server saved, live reconnect not started");
    }
    Ok(cfg)
}

#[derive(serde::Serialize, Clone)]
struct ServerStatus {
    index: usize,
    name: String,
    connected: bool,
    players: u32,
    max_players: u32,
    queue: u32,
    time: Option<f32>,
    last_error: Option<String>,
    /// The server description (GetInfo) has arrived: player counts are real.
    info_known: bool,
    /// Map name from the server, for example "Procedural Map".
    map: Option<String>,
    map_size: Option<u32>,
    seed: Option<u32>,
    wipe_time: Option<u64>,
    /// The map image is loaded and can be shown as a preview.
    has_map_image: bool,
    team_online: u32,
    team_total: u32,
    marker_count: usize,
}

fn read_status(manager: &ServerManager) -> Vec<ServerStatus> {
    manager
        .servers
        .iter()
        .enumerate()
        .map(|(i, h)| server_status(i, h.name(), &h.state.read().unwrap()))
        .collect()
}

fn server_status(index: usize, name: &str, st: &companion::ServerState) -> ServerStatus {
    let info = st.info.as_ref();
    let (team_online, team_total) = st
        .team
        .as_ref()
        .map(|t| {
            (
                t.members.iter().filter(|m| m.is_online).count() as u32,
                t.members.len() as u32,
            )
        })
        .unwrap_or((0, 0));
    ServerStatus {
        index,
        name: name.to_string(),
        connected: st.connected,
        players: info.map(|i| i.players).unwrap_or(0),
        max_players: info.map(|i| i.max_players).unwrap_or(0),
        queue: info.map(|i| i.queued_players).unwrap_or(0),
        time: st.time.as_ref().map(|t| t.time),
        last_error: st.last_error.clone(),
        info_known: info.is_some(),
        map: info.map(|i| i.map.clone()),
        map_size: info.map(|i| i.map_size),
        seed: info.and_then(|i| i.seed),
        wipe_time: info.map(|i| i.wipe_time as u64),
        has_map_image: st.map.as_ref().is_some_and(|m| !m.jpg.is_empty()),
        team_online,
        team_total,
        marker_count: st.markers.len(),
    }
}

#[cfg(test)]
mod server_status_tests {
    use super::server_status;
    use crate::companion::ServerState;
    use crate::companion::proto::{
        app_team_info::Member as AppTeamInfoMember, AppInfo, AppTeamInfo, AppTime,
    };

    #[test]
    fn a_connected_server_without_description_reports_unknown_counts() {
        let status = server_status(0, "CoolingLine", &ServerState::default());
        assert!(!status.connected);
        assert!(!status.info_known);
        assert_eq!(status.max_players, 0);
        assert!(!status.has_map_image);
        assert_eq!(status.map, None);
    }

    #[test]
    fn status_carries_the_server_description() {
        let mut st = ServerState::default();
        st.connected = true;
        st.info = Some(AppInfo {
            name: "CoolingLine".into(),
            map: "Procedural Map".into(),
            map_size: 4500,
            wipe_time: 1_800_000_000,
            players: 110,
            max_players: 200,
            queued_players: 5,
            seed: Some(123456),
            ..Default::default()
        });
        st.time = Some(AppTime::default());
        st.team = Some(AppTeamInfo {
            members: vec![
                AppTeamInfoMember {
                    is_online: true,
                    ..Default::default()
                },
                AppTeamInfoMember::default(),
            ],
            ..Default::default()
        });
        let status = server_status(0, "CoolingLine", &st);
        assert!(status.connected);
        assert!(status.info_known);
        assert_eq!(status.players, 110);
        assert_eq!(status.max_players, 200);
        assert_eq!(status.queue, 5);
        assert_eq!(status.map.as_deref(), Some("Procedural Map"));
        assert_eq!(status.map_size, Some(4500));
        assert_eq!(status.seed, Some(123456));
        assert_eq!(status.wipe_time, Some(1_800_000_000));
        assert_eq!((status.team_online, status.team_total), (1, 2));
    }
}

#[tauri::command]
fn get_status(state: State<AppState>) -> Vec<ServerStatus> {
    read_status(&state.manager.lock().unwrap())
}

/// Запуск Telegram-бота: команды бота прилетают событием "bot-cmd",
/// ответы уходят через send_bot_reply.
#[tauri::command]
fn start_bot(state: State<AppState>, app: AppHandle) -> Result<String, String> {
    if !state.policy.allow(Action::TelegramBot) {
        return Err(servers::offline_error());
    }
    let cfg = state.cfg.lock().unwrap().clone();
    let token = cfg.notifications.telegram.bot_token.trim().to_string();
    let chat = cfg.notifications.telegram.chat_id.trim().to_string();
    if token.is_empty() || chat.is_empty() {
        return Err("Укажите bot_token и chat_id в настройках".into());
    }
    halt_bot(&state);
    let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let (reply_tx, reply_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let handle = bot::spawn_bot(token, chat, cmd_tx, reply_rx, state.runtime.handle().clone());
    *state.bot_handle.lock().unwrap() = Some(handle);
    *state.bot_reply_tx.lock().unwrap() = Some(reply_tx);

    // Команды из Telegram -> UI
    state.runtime.spawn(async move {
        while let Some(cmd) = cmd_rx.recv().await {
            let _ = app.emit("bot-cmd", cmd);
        }
    });
    Ok("бот запущен".into())
}

#[tauri::command]
fn stop_bot(state: State<AppState>) {
    halt_bot(&state);
}

fn halt_bot(state: &AppState) {
    if let Some(h) = state.bot_handle.lock().unwrap().take() {
        h.stop();
    }
    *state.bot_reply_tx.lock().unwrap() = None;
}

/// Отправка сообщения в Telegram через цикл бота (reply-канал).
#[tauri::command]
fn send_bot_reply(state: State<AppState>, text: String) -> bool {
    match &*state.bot_reply_tx.lock().unwrap() {
        Some(tx) => tx.send(text).is_ok(),
        None => false,
    }
}

#[tauri::command]
fn server_command(state: State<AppState>, cmd: String) -> Result<(), String> {
    ensure_manual_rustplus_allowed(&state.policy)?;
    use companion::client::Command as C;
    let manager = state.manager.lock().unwrap();
    let Some(h) = manager.servers.first() else {
        return Err("нет подключённых серверов".into());
    };
    match cmd.as_str() {
        "refresh" => {
            h.send(C::RefreshMarkers);
            h.send(C::RefreshTeam);
        }
        "refresh_team" => h.send(C::RefreshTeam),
        "refresh_map" => h.send(C::RefreshMap),
        other => return Err(format!("неизвестная команда: {other}")),
    }
    Ok(())
}

// ---------- живые данные: карта, чат, электрика, трекер ----------

fn emit_alert(st: &AppState, title: &str, text: &str) {
    let alerts = st.alerts.lock().unwrap();
    if let Some(a) = &*alerts {
        a.alert(&format!("RustCopilotPro: {title}"), text);
    }
}

/// Возвращает новые метки взрывов (не виденные ранее на этом сервере).
fn alarm_transition(
    states: &mut std::collections::HashMap<(String, u32), bool>,
    server: &str,
    entity_id: u32,
    triggered: bool,
) -> bool {
    let key = (server.to_string(), entity_id);
    let was_on = states.get(&key).copied().unwrap_or(false);
    if triggered {
        states.insert(key, true);
    } else {
        states.remove(&key);
    }
    triggered && !was_on
}

fn new_explosion_ids(
    seen: &mut std::collections::HashSet<(String, u32)>,
    server: &str,
    markers: &[(u32, i32)],
) -> Vec<u32> {
    let explosion_type = companion::proto::AppMarkerType::Explosion as i32;
    let current: Vec<u32> = markers
        .iter()
        .filter(|(_, t)| *t == explosion_type)
        .map(|(id, _)| *id)
        .collect();
    // Удаляем исчезнувшие метки, чтобы множество не росло бесконечно.
    seen.retain(|(s, id)| s != server || current.contains(id));
    let mut fresh = Vec::new();
    for id in current {
        if seen.insert((server.to_string(), id)) {
            fresh.push(id);
        }
    }
    fresh
}

#[cfg(test)]
mod alert_tests {
    use super::{alarm_transition, new_explosion_ids};
    use std::collections::{HashMap, HashSet};

    #[test]
    fn alarm_states_are_isolated_per_server() {
        let mut states = HashMap::new();
        assert!(alarm_transition(&mut states, "A", 42, true));
        assert!(alarm_transition(&mut states, "B", 42, true));
        assert!(!alarm_transition(&mut states, "A", 42, true));
        assert!(!alarm_transition(&mut states, "B", 42, true));
        assert!(!alarm_transition(&mut states, "A", 42, false));
        // Resetting server A must not re-arm or clear server B.
        assert!(!alarm_transition(&mut states, "B", 42, true));
        assert!(alarm_transition(&mut states, "A", 42, true));
    }

    #[test]
    fn explosion_markers_alert_once_per_server_and_rearm() {
        let mut seen = HashSet::new();
        let explosion = crate::companion::proto::AppMarkerType::Explosion as i32;
        let cargo = crate::companion::proto::AppMarkerType::CargoShip as i32;
        assert_eq!(
            new_explosion_ids(&mut seen, "A", &[(1, explosion), (2, cargo)]),
            vec![1]
        );
        // Повторный снимок меток не шлёт алерт снова.
        assert!(new_explosion_ids(&mut seen, "A", &[(1, explosion)]).is_empty());
        // Второй сервер нумерует метки независимо.
        assert_eq!(
            new_explosion_ids(&mut seen, "B", &[(1, explosion)]),
            vec![1]
        );
        // Метка исчезла и появилась снова — опять алерт.
        assert!(new_explosion_ids(&mut seen, "A", &[]).is_empty());
        assert_eq!(
            new_explosion_ids(&mut seen, "A", &[(1, explosion)]),
            vec![1]
        );
    }
}

/// Один опрос трекера: обновляет статусы, шлёт алерты и сигнал UI.
async fn poll_watchers_once(app: AppHandle) {
    let st = app.state::<AppState>();
    let tracker_alerts = st.cfg.lock().unwrap().notifications.on_tracker;
    let ids = st.tracked.lock().unwrap().clone();
    for id in ids {
        let Ok(status) = enemies::resolve(id).await else {
            continue;
        };
        let online = status.is_online();
        let event = {
            let mut states = st.enemy_states.lock().unwrap();
            let prev = states.get(&id).cloned();
            let (ev, new_state) = enemies::diff_states(
                id,
                &status.nickname,
                prev.as_ref(),
                online,
                status.server_name.as_deref(),
            );
            states.insert(id, new_state);
            ev
        };
        {
            let mut list = st.enemy_statuses.lock().unwrap();
            if let Some(old) = list.iter_mut().find(|s| s.steam_id == id) {
                *old = status.clone();
            } else {
                list.push(status.clone());
            }
        }
        if let Some(ev) = event {
            if !tracker_alerts {
                continue;
            }
            let (title, text) = match &ev {
                enemies::EnemyEvent::CameOnline { steam_id, nickname } => {
                    ("враг в сети", format!("Враг {nickname} ({steam_id}) зашёл в сеть"))
                }
                enemies::EnemyEvent::ServerChanged { steam_id, nickname, server } => {
                    ("враг сменил сервер", format!("Враг {nickname} ({steam_id}) сменил сервер: {server}"))
                }
                enemies::EnemyEvent::WentOffline { steam_id, nickname } => {
                    ("враг оффлайн", format!("Враг {nickname} ({steam_id}) ушёл в оффлайн"))
                }
            };
            emit_alert(&st, title, &text);
        }
    }
    let _ = app.emit("enemy-status", ());
}

// ---------- оверлей прицела (внешний, как в V-Vision) ----------

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct CrosshairCfg {
    enabled: bool,
    style: String,
    color: String,
    size: u32,
    opacity: f32,
}

impl Default for CrosshairCfg {
    fn default() -> Self {
        Self { enabled: false, style: "cross-dot".into(), color: "#00ff88".into(), size: 24, opacity: 0.9 }
    }
}

#[tauri::command]
fn get_crosshair() -> CrosshairCfg {
    let mut cfg: CrosshairCfg = load_json("crosshair.json");
    if cfg.size == 0 {
        cfg.size = 24;
    }
    cfg
}

#[tauri::command]
async fn set_crosshair(app: AppHandle, cfg: CrosshairCfg) -> Result<(), String> {
    save_json("crosshair.json", &cfg);
    // Асинхронная команда: выполняется вне главного потока. Создание/уничтожение
    // окна из главного потока дедлочит цикл событий (UI зависает).
    apply_crosshair(&app, &cfg)
}

fn apply_crosshair(app: &AppHandle, cfg: &CrosshairCfg) -> Result<(), String> {
    if let Some(w) = app.get_webview_window("crosshair") {
        if !cfg.enabled {
            // destroy() синхронен: окно исчезает сразу и не блокирует повторное включение.
            let _ = w.destroy();
            return Ok(());
        }
        // Окно уже загружено — обновляем настройки событием.
        let _ = app.emit_to("crosshair", "crosshair-settings", cfg.clone());
        return Ok(());
    }
    if !cfg.enabled {
        return Ok(());
    }
    // Позиционируем поверх монитора, где главное окно.
    let main = app.get_webview_window("main").ok_or("нет главного окна")?;
    let monitor = main
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| main.primary_monitor().ok().flatten());
    let (mx, my, mw, mh) = match &monitor {
        Some(m) => (
            m.position().x,
            m.position().y,
            m.size().width,
            m.size().height,
        ),
        None => (0, 0, 1920, 1080),
    };
    let win = tauri::WebviewWindowBuilder::new(
        app,
        "crosshair",
        tauri::WebviewUrl::App("crosshair.html".into()),
    )
    .title("crosshair")
    .decorations(false)
    .transparent(true)
    .always_on_top(true)
    .skip_taskbar(true)
    .shadow(false)
    .resizable(false)
    .focused(false)
    .position(mx as f64, my as f64)
    .inner_size(mw as f64, mh as f64)
    .build()
    .map_err(|e| e.to_string())?;
    // Клик-сквозь: прицел не мешает играть.
    let _ = win.set_ignore_cursor_events(true);
    let _ = app.emit_to("crosshair", "crosshair-settings", cfg.clone());
    Ok(())
}

// ---------- глобальная цветокоррекция (гамма-рамп, весь экран) ----------

#[derive(serde::Serialize, serde::Deserialize, Clone)]
struct ColorCfg {
    enabled: bool,
    /// Яркость: -0.5..0.5 (через Magnification API).
    brightness: f32,
    /// Контраст: 0.5..1.5 (через Magnification API).
    contrast: f32,
    /// Гамма: 0.5..3.0 (гамма-рамп видеокарты, 1.0 = как есть).
    gamma: f32,
    /// Насыщенность: 0..2 (Magnification API, 1.0 = как есть).
    #[serde(default = "default_sat")]
    saturation: f32,
    /// Активный пресет V-Vision: normal/vvision/night/night_mild/night_balanced/
    /// night_warm/night_custom/antiglare.
    #[serde(default)]
    vision_preset: String,
    /// Night Mode strength: 0 = no effect, 1 = the values as set.
    #[serde(default = "default_one")]
    intensity: f32,
    /// Colour temperature: -1 cooler, 0 as is, +1 warmer.
    #[serde(default)]
    warmth: f32,
}

fn default_sat() -> f32 { 1.0 }
fn default_one() -> f32 { 1.0 }

impl Default for ColorCfg {
    fn default() -> Self {
        Self {
            enabled: false,
            brightness: 0.0,
            contrast: 1.0,
            gamma: 1.0,
            saturation: 1.0,
            vision_preset: "normal".into(),
            intensity: default_one(),
            warmth: 0.0,
        }
    }
}

#[tauri::command]
fn get_color_cfg() -> ColorCfg {
    let cfg: ColorCfg = load_json("color.json");
    cfg
}

/// Magnification API работает только из потока с очередью сообщений (главный
/// поток окна): с фонового потока `MagSetFullscreenColorEffect` возвращает
/// ERROR_NOT_READY (21). Поэтому применение фильтра выполняем на главном потоке.
fn on_main_thread<R: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce() -> R + Send + 'static,
) -> Result<R, String> {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    app.run_on_main_thread(move || {
        let _ = tx.send(f());
    })
    .map_err(|e| format!("Не удалось передать задачу в главный поток: {e}"))?;
    rx.recv()
        .map_err(|_| "Главный поток не ответил на запрос применения фильтра".to_string())
}

#[tauri::command]
async fn set_color_cfg(app: AppHandle, cfg: ColorCfg) -> Result<(), String> {
    let _guard = COLOR_LOCK.lock().await;
    on_main_thread(&app, move || set_color_cfg_locked(cfg))?
}

fn set_color_cfg_locked(cfg: ColorCfg) -> Result<(), String> {
    apply_color_cfg_now(&cfg)?;
    save_json("color.json", &cfg);
    Ok(())
}

fn apply_color_cfg_now(cfg: &ColorCfg) -> Result<(), String> {
    apply_color_params(&resolve_params(cfg))
}

/// Сериализует применения фильтра: слайдеры ночного режима и глобальной
/// коррекции могут прийти одновременно, а Magnification API не любит
/// параллельные вызовы.
static COLOR_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
/// true, если экран точно совпадает с APPLIED_COLOR (последнее применение
/// прошло успешно). После неудачного сброса при старте — false.
static COLOR_SYNCED: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

fn apply_color_params(p: &ColorParams) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    let prev = applied_color();
    // Повторное применение того же состояния не гоняем через API: лишние
    // вызовы Magnification API могут быть отклонены (Win32 87).
    if COLOR_SYNCED.load(Ordering::SeqCst) && prev == *p {
        return Ok(());
    }
    // Сначала матрица (насыщенность, контраст, яркость, тепло), потом гамма.
    // Если матрицу отклонили — экран не меняем вообще.
    apply_color_matrix(p)?;
    if let Err(e) = apply_color_ramp_params(p) {
        // Откатываем матрицу, чтобы не оставить половинчатый эффект.
        let _ = apply_color_matrix(&prev);
        return Err(e);
    }
    if let Ok(mut applied) = APPLIED_COLOR.lock() {
        *applied = *p;
    }
    COLOR_SYNCED.store(true, Ordering::SeqCst);
    Ok(())
}

/// Параметры, которые сейчас на экране. Переход начинается с них.
fn applied_color() -> ColorParams {
    APPLIED_COLOR.lock().map(|g| *g).unwrap_or(NEUTRAL_PARAMS)
}
/// Smooth on/off and slider changes: about 250 ms from the current state to
/// the new one, so the screen does not jump.
#[tauri::command]
async fn fade_color_cfg(app: AppHandle, cfg: ColorCfg) -> Result<(), String> {
    let _guard = COLOR_LOCK.lock().await;
    fade_color_cfg_locked(app, cfg).await
}

async fn fade_color_cfg_locked(app: AppHandle, cfg: ColorCfg) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    // Переход начинается с того, что сейчас на экране, а не из файла:
    // после неудачного сохранения картинка иначе прыгает.
    let from = applied_color();
    let to = resolve_params(&cfg);
    if from == to && COLOR_SYNCED.load(Ordering::SeqCst) {
        // Уже на экране — не дёргаем API лишний раз, только сохраняем.
        save_json("color.json", &cfg);
        return Ok(());
    }
    // 6 шагов вместо 12: меньше вызовов Magnification API за один переход.
    const STEPS: u32 = 6;
    for step in 1..=STEPS {
        let t = step as f32 / STEPS as f32;
        let params = lerp_params(from, to, t);
        if let Err(e) = on_main_thread(&app, move || apply_color_params(&params)) {
            // Не оставлять экран на середине перехода.
            let _ = on_main_thread(&app, move || apply_color_params(&from));
            return Err(e);
        }
        tokio::time::sleep(std::time::Duration::from_millis(35)).await;
    }
    save_json("color.json", &cfg);
    Ok(())
}
/// Night Mode presets: intensity, warmth, brightness, contrast and a label.
const NIGHT_PRESETS: &[(&str, f32, f32, f32, f32, &str)] = &[
    ("mild",     0.45, 0.20, 0.02, 1.03, "🌙 Mild — лёгкий эффект"),
    ("balanced", 0.70, 0.45, 0.04, 1.05, "🌙 Balanced — умеренный эффект"),
    ("warm",     0.75, 0.85, 0.04, 1.04, "🌙 Warm — теплее, без желтизны"),
];

#[tauri::command]
async fn set_night_preset(app: AppHandle, preset: String) -> Result<String, String> {
    let _guard = COLOR_LOCK.lock().await;
    on_main_thread(&app, move || set_night_preset_locked(preset))?
}

fn set_night_preset_locked(preset: String) -> Result<String, String> {
    let mut cfg: ColorCfg = load_json("color.json");
    if preset == "custom" {
        // Keep the user values and just enable the mode.
        cfg.enabled = true;
        cfg.vision_preset = "night_custom".into();
        set_color_cfg_locked(cfg)?;
        return Ok("🌙 Custom — ваши значения".into());
    }
    let Some((name, intensity, warmth, bri, con, msg)) =
        NIGHT_PRESETS.iter().find(|(n, ..)| *n == preset)
    else {
        return Err(format!("Неизвестный ночной пресет: {preset}"));
    };
    cfg.enabled = true;
    cfg.intensity = *intensity;
    cfg.warmth = *warmth;
    cfg.brightness = *bri;
    cfg.contrast = *con;
    // Mild gamma lift of shadows; higher values wash the picture out.
    cfg.gamma = 1.3;
    cfg.saturation = 1.0;
    cfg.vision_preset = format!("night_{name}");
    set_color_cfg_locked(cfg)?;
    Ok(format!("Активен режим: {msg}"))
}

/// Пресеты V-Vision: насыщенность + контраст + яркость через Magnification API
/// и гамма через гамма-рамп видеокарты — всё применяется вместе.
#[tauri::command]
async fn set_vision_preset(app: AppHandle, preset: String) -> Result<String, String> {
    let _guard = COLOR_LOCK.lock().await;
    on_main_thread(&app, move || set_vision_preset_locked(preset))?
}

fn set_vision_preset_locked(preset: String) -> Result<String, String> {
    // (имя, насыщенность, контраст, яркость, гамма, описание)
    let presets: &[(&str, f32, f32, f32, f32, f32, f32, &str)] = &[
        // (имя, насыщенность, контраст, яркость, гамма, intensity, warmth, описание)
        ("normal",    1.00, 1.00,  0.00, 1.00, 1.00, 0.00, "⚖️ Оригинал (Сброс)"),
        ("vvision",   1.55, 1.12,  0.02, 1.00, 1.00, 0.00, "👁️ V-Vision (Сочность + Чёткость)"),
        ("night",     1.00, 1.05,  0.04, 1.30, 0.70, 0.45, "🌙 Ночное зрение (Balanced)"),
        ("antiglare", 1.25, 1.16, -0.06, 0.85, 1.00, 0.00, "☀️ Анти-блик (День / Пустыня)"),
    ];
    let Some((name, sat, con, bri, gamma, intensity, warmth, msg)) =
        presets.iter().find(|(n, ..)| *n == preset)
    else {
        return Err(format!("Неизвестный пресет: {preset}"));
    };
    let enabled = *name != "normal";
    let cfg = ColorCfg {
        enabled,
        brightness: *bri,
        contrast: *con,
        gamma: *gamma,
        saturation: *sat,
        vision_preset: name.to_string(),
        intensity: *intensity,
        warmth: *warmth,
    };
    set_color_cfg_locked(cfg)?;
    Ok(format!("Активен режим: {msg}"))
}

// ---------- профили настроек ----------
fn profiles_dir() -> std::path::PathBuf {
    Config::data_dir().join("profiles")
}

fn profile_file(name: &str) -> Result<std::path::PathBuf, String> {
    let safe: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
        .collect();
    let safe = safe.trim();
    if safe.is_empty() {
        return Err("Пустое имя профиля".into());
    }
    Ok(profiles_dir().join(format!("{safe}.json")))
}

#[tauri::command]
fn profiles_list() -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(profiles_dir())
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().to_string();
                    name.strip_suffix(".json").map(|s| s.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

#[tauri::command]
fn profile_save(name: String, data: serde_json::Value) -> Result<(), String> {
    let path = profile_file(&name)?;
    std::fs::create_dir_all(profiles_dir()).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())?;
    std::fs::write(path, json).map_err(|e| e.to_string())
}

#[tauri::command]
fn profile_load(name: String) -> Result<serde_json::Value, String> {
    let path = profile_file(&name)?;
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
fn profile_delete(name: String) -> Result<(), String> {
    let path = profile_file(&name)?;
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

/// Итоговые параметры коррекции: значения из конфига, ослабленные Intensity.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorParams {
    pub brightness: f32,
    pub contrast: f32,
    pub saturation: f32,
    pub gamma: f32,
    pub gain_r: f32,
    pub gain_g: f32,
    pub gain_b: f32,
}

/// Neutral values: screen as is.
pub const NEUTRAL_PARAMS: ColorParams = ColorParams {
    brightness: 0.0,
    contrast: 1.0,
    saturation: 1.0,
    gamma: 1.0,
    gain_r: 1.0,
    gain_g: 1.0,
    gain_b: 1.0,
};

fn lerp_f(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn lerp_params(from: ColorParams, to: ColorParams, t: f32) -> ColorParams {
    ColorParams {
        brightness: lerp_f(from.brightness, to.brightness, t),
        contrast: lerp_f(from.contrast, to.contrast, t),
        saturation: lerp_f(from.saturation, to.saturation, t),
        gamma: lerp_f(from.gamma, to.gamma, t),
        gain_r: lerp_f(from.gain_r, to.gain_r, t),
        gain_g: lerp_f(from.gain_g, to.gain_g, t),
        gain_b: lerp_f(from.gain_b, to.gain_b, t),
    }
}

/// Counts the final parameters. The limits stop too much darkening (gamma
/// below 1.8), a lifted black level (brightness above 0.15) and a strong
/// colour cast (channel gain stays within ±15 %).
pub fn resolve_params(cfg: &ColorCfg) -> ColorParams {
    if !cfg.enabled {
        return NEUTRAL_PARAMS;
    }
    let warmth = cfg.warmth.clamp(-1.0, 1.0);
    let target = ColorParams {
        brightness: cfg.brightness.clamp(-0.15, 0.15),
        contrast: cfg.contrast.clamp(0.9, 1.3),
        saturation: cfg.saturation.clamp(0.5, 1.5),
        gamma: cfg.gamma.clamp(0.85, 1.8),
        // Warmth: red goes up, blue goes down, green stays. The picture gets
        // warmer, but there is no yellow veil.
        gain_r: 1.0 + 0.10 * warmth,
        gain_g: 1.0,
        gain_b: 1.0 - 0.08 * warmth,
    };
    lerp_params(NEUTRAL_PARAMS, target, cfg.intensity.clamp(0.0, 1.0))
}

/// Last parameters that reached the screen. A fade starts from here.
static APPLIED_COLOR: std::sync::Mutex<ColorParams> = std::sync::Mutex::new(NEUTRAL_PARAMS);

/// Windows Magnification colour matrix (5×5, row by row).
/// It holds saturation, contrast, brightness and the channel gains (warmth).
pub fn build_color_matrix(p: &ColorParams) -> [f32; 25] {
    let (lum_r, lum_g, lum_b) = (0.2126f32, 0.7152f32, 0.0722f32);
    let sat = p.saturation;
    let sr = (1.0 - sat) * lum_r;
    let sg = (1.0 - sat) * lum_g;
    let sb = (1.0 - sat) * lum_b;
    let c = p.contrast;
    let t = (1.0 - c) / 2.0 + p.brightness;
    let (gr, gg, gb) = (p.gain_r, p.gain_g, p.gain_b);
    [
        c * (sr + sat) * gr, c * sr * gr,         c * sr * gr,         0.0, 0.0,
        c * sg * gg,         c * (sg + sat) * gg, c * sg * gg,         0.0, 0.0,
        c * sb * gb,         c * sb * gb,         c * (sb + sat) * gb, 0.0, 0.0,
        0.0,                 0.0,                 0.0,                 1.0, 0.0,
        t,                   t,                   t,                   0.0, 1.0,
    ]
}

/// Colour matrix through the Windows Magnification API.
fn apply_color_matrix(p: &ColorParams) -> Result<(), String> {
    use windows::Win32::UI::Magnification::{
        MagInitialize, MagSetFullscreenColorEffect, MAGCOLOREFFECT,
    };
    // Windows иногда отвечает ERROR_NOT_READY (21), например сразу после
    // входа в систему, запуска игры или смены её режима экрана. Это
    // временное состояние — несколько коротких повторов его переживают.
    const ATTEMPTS: u32 = 8;
    let effect = MAGCOLOREFFECT {
        transform: build_color_matrix(p),
    };
    let mut last_code = 0u32;
    for attempt in 1..=ATTEMPTS {
        unsafe {
            if !MagInitialize().as_bool() {
                last_code = windows::Win32::Foundation::GetLastError().0;
                if last_code == 21 && attempt < ATTEMPTS {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    continue;
                }
                return Err(format!(
                    "Не удалось инициализировать Magnification API (код Windows {last_code})"
                ));
            }
            if MagSetFullscreenColorEffect(&effect).as_bool() {
                return Ok(());
            }
            last_code = windows::Win32::Foundation::GetLastError().0;
        }
        if last_code != 21 || attempt == ATTEMPTS {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(120));
    }
    if last_code == 21 {
        return Err(format!(
            "Magnification API отклонил цветовую матрицу (код Windows 21: устройство не готово). \
             Windows ещё не готов менять цветовой фильтр: попробуйте применить настройку \
             ещё раз через пару секунд"
        ));
    }
    Err(format!(
        "Magnification API отклонил цветовую матрицу (код Windows {last_code}). \
         Windows сейчас не принимает изменение цветового фильтра: \
         перезапустите игру в режиме «Оконный без рамки» или перезагрузите ПК"
    ))
}

/// Convert an 8-bit ramp index to the full 16-bit Windows gamma-ramp range.
fn gamma_ramp_identity_value(i: u32) -> u16 {
    ((i.min(255) as f32 / 255.0) * 65535.0).round() as u16
}

fn build_gamma_ramp(cfg: &ColorCfg) -> [u16; 768] {
    build_gamma_ramp_params(&resolve_params(cfg))
}

/// Gamma ramp for all three channels. Only gamma lives here; brightness,
/// contrast, saturation and warmth go through the colour matrix.
fn build_gamma_ramp_params(p: &ColorParams) -> [u16; 768] {
    let mut ramp = [0u16; 768];
    for i in 0..256u32 {
        let v = if (p.gamma - 1.0).abs() > f32::EPSILON {
            let x = i as f32 / 255.0;
            let v = x.powf(1.0 / p.gamma);
            (v.clamp(0.0, 1.0) * 65535.0) as u16
        } else {
            gamma_ramp_identity_value(i)
        };
        ramp[i as usize] = v;
        ramp[256 + i as usize] = v;
        ramp[512 + i as usize] = v;
    }
    ramp
}

/// Имена DC всех активных дисплеев (для нескольких мониторов).
fn display_dc_names() -> Vec<String> {
    use windows::Win32::Graphics::Gdi::{
        EnumDisplayDevicesW, DISPLAY_DEVICEW, DISPLAY_DEVICE_ATTACHED_TO_DESKTOP,
    };
    use windows::core::PCWSTR;
    let mut names = Vec::new();
    unsafe {
        let mut i = 0u32;
        loop {
            let mut dd = DISPLAY_DEVICEW::default();
            dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
            if !EnumDisplayDevicesW(PCWSTR::null(), i, &mut dd, 0).as_bool() {
                break;
            }
            i += 1;
            if dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP
                == windows::Win32::Graphics::Gdi::DISPLAY_DEVICE_STATE_FLAGS(0)
            {
                continue;
            }
            let end = dd
                .DeviceName
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(dd.DeviceName.len());
            if end == 0 {
                continue;
            }
            names.push(String::from_utf16_lossy(&dd.DeviceName[..end]));
        }
    }
    names
}

#[cfg(test)]
mod gamma_ramp_tests {
    use super::{
        build_color_matrix, build_gamma_ramp, build_gamma_ramp_params, gamma_ramp_identity_value,
        lerp_params, resolve_params, ColorCfg, NEUTRAL_PARAMS,
    };

    fn night_cfg() -> ColorCfg {
        ColorCfg {
            enabled: true,
            brightness: 0.04,
            contrast: 1.05,
            gamma: 1.3,
            saturation: 1.0,
            vision_preset: "night_balanced".into(),
            intensity: 0.7,
            warmth: 0.45,
        }
    }

    #[test]
    fn color_json_keeps_night_values() {
        let cfg = night_cfg();
        let text = serde_json::to_string(&cfg).expect("serialize");
        let back: ColorCfg = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back.intensity, cfg.intensity);
        assert_eq!(back.warmth, cfg.warmth);
        assert_eq!(back.vision_preset, cfg.vision_preset);
        // Старый color.json без intensity и warmth читается с нейтральными значениями.
        let old = r#"{"enabled":true,"brightness":0.16,"contrast":1.15,"gamma":2.2,"saturation":1.2,"vision_preset":"night"}"#;
        let old: ColorCfg = serde_json::from_str(old).expect("deserialize old");
        assert_eq!(old.intensity, 1.0);
        assert_eq!(old.warmth, 0.0);
        assert_eq!(resolve_params(&old).gain_r, 1.0);
    }

    #[test]
    fn identity_ramp_uses_full_windows_range() {
        assert_eq!(gamma_ramp_identity_value(0), 0);
        assert_eq!(gamma_ramp_identity_value(128), 32896);
        assert_eq!(gamma_ramp_identity_value(255), 65535);
    }

    #[test]
    fn disabled_or_neutral_config_builds_identity_ramp() {
        let mut cfg = ColorCfg::default();
        cfg.gamma = 2.2;
        let ramp = build_gamma_ramp(&cfg);
        assert_eq!(ramp[128], gamma_ramp_identity_value(128));
        cfg.enabled = true;
        cfg.gamma = 1.0;
        let ramp = build_gamma_ramp(&cfg);
        assert_eq!(ramp[128], gamma_ramp_identity_value(128));
    }

    #[test]
    fn neutral_params_give_identity_matrix_and_ramp() {
        let m = build_color_matrix(&NEUTRAL_PARAMS);
        for (i, want) in [(0usize, 1.0f32), (6, 1.0), (12, 1.0), (18, 1.0), (24, 1.0)] {
            assert!((m[i] - want).abs() < 1e-6, "matrix[{i}] = {}", m[i]);
        }
        let ramp = build_gamma_ramp_params(&NEUTRAL_PARAMS);
        for i in [0u32, 64, 128, 255] {
            let v = gamma_ramp_identity_value(i);
            assert_eq!(ramp[i as usize], v);
            assert_eq!(ramp[256 + i as usize], v);
            assert_eq!(ramp[512 + i as usize], v);
        }
    }

    #[test]
    fn zero_intensity_and_disabled_both_give_neutral() {
        let mut cfg = night_cfg();
        cfg.intensity = 0.0;
        assert_eq!(resolve_params(&cfg), NEUTRAL_PARAMS);
        let mut off = night_cfg();
        off.enabled = false;
        assert_eq!(resolve_params(&off), NEUTRAL_PARAMS);
    }

    #[test]
    fn night_mode_keeps_shadows_readable() {
        let p = resolve_params(&night_cfg());
        let ramp = build_gamma_ramp_params(&p);
        // Тени чуть светлее, но чёрный остаётся чёрным и белый не клиппуется.
        assert!(ramp[64] > gamma_ramp_identity_value(64));
        assert_eq!(ramp[0], 0);
        assert_eq!(ramp[255], 65535);
        // Никакого молочного подъёма чёрного.
        assert!(p.brightness <= 0.05, "brightness = {}", p.brightness);
        assert!(p.gamma <= 1.8);
        assert!(p.contrast >= 1.0);
    }

    #[test]
    fn extreme_values_are_clamped() {
        let mut cfg = night_cfg();
        cfg.gamma = 3.0;
        cfg.brightness = 0.5;
        cfg.contrast = 2.0;
        cfg.warmth = 4.0;
        let p = resolve_params(&cfg);
        assert!(p.gamma <= 1.8);
        assert!(p.brightness <= 0.15);
        assert!(p.contrast <= 1.3);
        assert!(p.gain_r <= 1.15);
        assert!(p.gain_b >= 0.85);
    }

    #[test]
    fn warmth_moves_red_and_blue_and_keeps_green() {
        let mut warm = night_cfg();
        warm.warmth = 1.0;
        let w = resolve_params(&warm);
        assert!(w.gain_r > 1.0);
        assert!(w.gain_b < 1.0);
        assert!((w.gain_g - 1.0).abs() < 1e-6);
        let mut cool = night_cfg();
        cool.warmth = -1.0;
        let c = resolve_params(&cool);
        assert!(c.gain_r < 1.0);
        assert!(c.gain_b > 1.0);
    }

    #[test]
    fn fade_endpoints_are_the_old_and_new_state() {
        let from = NEUTRAL_PARAMS;
        let to = resolve_params(&night_cfg());
        assert_eq!(lerp_params(from, to, 0.0), from);
        assert_eq!(lerp_params(from, to, 1.0), to);
        let mid = lerp_params(from, to, 0.5);
        assert!(mid.gamma > from.gamma && mid.gamma < to.gamma);
    }
}

/// Сброс фильтра в нейтраль (старт/выход приложения). Если Windows принял
/// нейтральную матрицу, отмечаем, что экран синхронизирован с APPLIED_COLOR.
fn reset_color_to_neutral() {
    use std::sync::atomic::Ordering;
    let _ = apply_color_ramp_params(&NEUTRAL_PARAMS);
    if apply_color_matrix(&NEUTRAL_PARAMS).is_ok() {
        if let Ok(mut applied) = APPLIED_COLOR.lock() {
            *applied = NEUTRAL_PARAMS;
        }
        COLOR_SYNCED.store(true, Ordering::SeqCst);
    }
}

fn apply_color_ramp_params(p: &ColorParams) -> Result<(), String> {
    use windows::Win32::Graphics::Gdi::{CreateDCW, DeleteDC};
    use windows::Win32::UI::ColorSystem::SetDeviceGammaRamp;
    use windows::core::PCWSTR;

    let ramp = build_gamma_ramp_params(p);
    let mut names = display_dc_names();
    if names.is_empty() {
        names.push("DISPLAY".to_string());
    }
    let mut applied = 0usize;
    let mut last_err: Option<String> = None;
    for name in &names {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            let hdc = CreateDCW(
                PCWSTR::from_raw(wide.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                None,
            );
            if hdc.is_invalid() {
                last_err = Some("не удалось получить контекст дисплея".into());
                continue;
            }
            let ok = SetDeviceGammaRamp(hdc, ramp.as_ptr() as *const core::ffi::c_void);
            let _ = DeleteDC(hdc);
            if ok.as_bool() {
                applied += 1;
            } else {
                last_err = Some(format!(
                    "драйвер отклонил гамма-рамп для {name} (слишком экстремальные значения?)"
                ));
            }
        }
    }
    if applied == 0 {
        return Err(last_err.unwrap_or_else(|| "не удалось применить гамма-рамп".into()));
    }
    Ok(())
}

#[tauri::command]
async fn test_discord(state: State<'_, AppState>, webhook: String) -> Result<String, String> {
    if !state.policy.allow(Action::Notifications) {
        return Err(format!("{}: тест Discord остановлен.", state.policy.reason(Action::Notifications)));
    }
    let wh = webhook.trim().to_string();
    if wh.is_empty() {
        return Err("Сначала вставьте Discord Webhook URL".into());
    }
    let embed = alerts::discord::DiscordEmbed {
        title: "✅ RustCopilot подключен!".into(),
        description: "Уведомления о рейдах и заходе врагов в сеть активированы.".into(),
        color: alerts::discord::COLOR_INFO,
    };
    alerts::discord::send_embed(&wh, &embed)
        .await
        .map_err(|e| format!("❌ Ошибка: {e:#}"))?;
    Ok("✅ Сообщение отправлено в Discord!".into())
}

#[tauri::command]
async fn test_telegram(
    state: State<'_, AppState>,
    bot_token: String,
    chat_id: String,
) -> Result<String, String> {
    if !state.policy.allow(Action::Notifications) {
        return Err(format!("{}: тест Telegram остановлен.", state.policy.reason(Action::Notifications)));
    }
    let token = bot_token.trim();
    let chat = chat_id.trim();
    if token.is_empty() || chat.is_empty() {
        return Err("Укажите Bot Token и Chat ID".into());
    }
    alerts::telegram::send(token, chat, "✅ RustCopilot подключён! Тестовое сообщение успешно доставлено.")
        .await
        .map_err(|e| format!("Не удалось отправить сообщение в Telegram: {e:#}"))?;
    Ok("✅ Тестовое сообщение отправлено в Telegram!".into())
}

/// Detect the active game endpoint from local Rust logs, or search a server name
/// in BattleMetrics as a fallback. The game endpoint is NOT assumed to be the
/// Rust+ Companion endpoint (app.publicip/app.port can be customized).
#[tauri::command]
async fn detect_game_server(
    state: State<'_, AppState>,
    query: String,
) -> Result<serde_json::Value, String> {
    if !state.policy.allow(Action::ServerLookup) {
        return Err(servers::offline_error());
    }

    let q = query.trim().to_string();
    // The local active-session log is authoritative for the game endpoint.
    // Never let an old BattleMetrics result, netstat CDN socket or old
    // CrashSessionMarker silently replace the address from the current log.
    if let Some(found) = server_detection::detect_current_game_server() {
        let estimated_app_port = estimated_rustplus_port(found.port);
        let marker_note = if found.marker_only {
            " Это только JSON-маркер сессии, адрес нужно перепроверить."
        } else {
            ""
        };
        return Ok(serde_json::json!({
            "ok": true,
            "game_ip": found.ip,
            "game_port": found.port,
            "source": found.source,
            "confidence": found.confidence,
            "marker_only": found.marker_only,
            "estimated_app_port": estimated_app_port,
            "message": format!(
                "✅ Найден игровой сервер: {}:{}\nИсточник: {}\nТочность: {}.{}",
                found.ip, found.port, found.source, found.confidence, marker_note
            )
        }));
    }

    // Search by server name only when no usable active local log was found.
    // BattleMetrics may expose rust_app_port; otherwise we show an estimate,
    // never claim that game-port + 67 is the exact Rust+ port.
    if !q.is_empty() {
        let q_enc: String = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("filter[game]", "rust")
            .append_pair("filter[search]", &q)
            .append_pair("page[size]", "1")
            .finish();
        let resp = reqwest::Client::new()
            .get(format!("https://api.battlemetrics.com/servers?{q_enc}"))
            .header("Accept", "application/json")
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await
            .map_err(|e| format!("❌ Ошибка поиска: {e}"))?;
        if resp.status().as_u16() == 403 {
            return Ok(serde_json::json!({
                "ok": false,
                "message": "❌ BattleMetrics не разрешил поиск по запросу. Запустите Rust и подключитесь к серверу, затем повторите поиск из активного игрового лога."
            }));
        }
        let js: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| format!("❌ Ошибка поиска: {e}"))?;
        if let Some(attr) = js["data"][0]["attributes"].as_object() {
            let game_ip = attr
                .get("ip")
                .and_then(|value| value.as_str())
                .unwrap_or("")
                .to_string();
            let game_port = attr
                .get("port")
                .and_then(|value| value.as_u64())
                .and_then(|value| u16::try_from(value).ok());
            let details = attr.get("details").cloned().unwrap_or_default();
            let exact_app_port = details
                .get("rust_app_port")
                .and_then(|value| {
                    value
                        .as_u64()
                        .or_else(|| value.as_str().and_then(|text| text.parse::<u64>().ok()))
                })
                .and_then(|value| u16::try_from(value).ok())
                .filter(|port| *port >= 10000);
            let estimated_app_port = game_port.and_then(estimated_rustplus_port);
            let name = attr
                .get("name")
                .and_then(|value| value.as_str())
                .unwrap_or(&q)
                .to_string();
            let app_note = match exact_app_port {
                Some(port) => format!("BattleMetrics сообщает Rust+ app.port: {port}."),
                None => format!(
                    "Точный app.port неизвестен; стандартная оценка: {}. Проверьте app.info.",
                    estimated_app_port
                        .map(|port| port.to_string())
                        .unwrap_or_else(|| "недоступна".into())
                ),
            };
            return Ok(serde_json::json!({
                "ok": true,
                "game_ip": game_ip,
                "game_port": game_port,
                "source": "BattleMetrics",
                "confidence": "средняя — сервер найден по названию",
                "exact_app_port": exact_app_port,
                "estimated_app_port": estimated_app_port,
                "message": format!(
                    "✅ Найден сервер: {name}\nИгровой endpoint: {game_ip}:{}\n{app_note}\nIP Rust+ может отличаться из-за app.publicip.",
                    game_port.map(|port| port.to_string()).unwrap_or_else(|| "?".into())
                )
            }));
        }
        return Ok(serde_json::json!({
            "ok": false,
            "message": format!("❌ Сервер «{q}» не найден в BattleMetrics.")
        }));
    }

    Ok(serde_json::json!({
        "ok": false,
        "message": "❌ Не удалось подтвердить активное подключение. Запустите Rust и зайдите на сервер. Старый IP/порт в настройках оставлен без изменений."
    }))
}

fn estimated_rustplus_port(game_port: u16) -> Option<u16> {
    // Facepunch default: max(server.port, rcon.port) + 67.
    // The client log contains only server.port, so this is a lower-bound
    // estimate unless the RCON port is known. app.info is authoritative.
    let estimate = game_port.checked_add(67)?;
    (estimate >= 10000).then_some(estimate)
}

/// Первая подключённая страница сервера (для всех живых вкладок).
fn first_server<'a>(manager: &'a ServerManager) -> Result<&'a servers::ServerHandle, String> {
    manager
        .servers
        .first()
        .ok_or_else(|| "нет подключённых серверов — подключитесь на вкладке «Подключение»".to_string())
}

#[tauri::command]
fn get_map(state: State<AppState>) -> serde_json::Value {
    use base64::Engine;
    let manager = state.manager.lock().unwrap();
    let h = match first_server(&manager) {
        Ok(h) => h,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }),
    };
    let st = h.state.read().unwrap();
    let Some(map) = &st.map else {
        return serde_json::json!({
            "ok": false,
            "error": "карта ещё не загружена — подключитесь и нажмите «Обновить карту»",
        });
    };
    let to_px = |x: f32, y: f32| st.world_to_map_px(x, y).unwrap_or((x, y));

    // Игроки без известной позиции приходят с координатами 0:0 и раньше
    // сваливались в левый верхний угол карты.
    let map_size = st.info.as_ref().map(|i| i.map_size as f32).unwrap_or(0.0);
    let known_pos = |x: f32, y: f32| !(x == 0.0 && y == 0.0) && (map_size <= 0.0 || (x >= 0.0 && y >= 0.0 && x <= map_size && y <= map_size));
    let mut monuments: Vec<serde_json::Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for (name, x, y) in map.monuments.iter() {
        // `*_link` — служебные точки связи между входами, это не монументы.
        if name.ends_with("_link") {
            continue;
        }
        // Служебные токены без нормального имени (`monument`, `dungeonbase`)
        // на карту не рисуем.
        if !crate::items::is_known_monument(name) {
            continue;
        }
        let (px, py) = to_px(*x, *y);
        if px < 0.0 || py < 0.0 || px > map.width as f32 || py > map.height as f32 {
            continue;
        }
        let label = crate::items::monument_label(name);
        // Один монумент может прийти несколько раз (каждый вход в тоннель).
        // Оставляем одну точку и одно имя на монумент.
        if !seen.insert(label.clone()) {
            continue;
        }
        monuments.push(serde_json::json!({
            "name": label,
            "name_en": crate::items::monument_label_en(name),
            "token": name,
            "x": px,
            "y": py,
        }));
    }
    let team: Vec<serde_json::Value> = st
        .team
        .as_ref()
        .map(|t| {
            t.members
                .iter()
                .filter(|m| known_pos(m.x, m.y))
                .map(|m| {
                    let (px, py) = to_px(m.x, m.y);
                    serde_json::json!({
                        "steam_id": m.steam_id, "name": m.name, "online": m.is_online,
                        "alive": m.is_alive, "x": px, "y": py,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let markers: Vec<serde_json::Value> = st
        .markers
        .iter()
        .filter(|m| known_pos(m.x, m.y))
        .map(|m| {
            let (px, py) = to_px(m.x, m.y);
            serde_json::json!({
                "id": m.id, "type": m.r#type, "x": px, "y": py,
                "name": m.name.clone().unwrap_or_default(),
                "color1": m.color1.as_ref().and_then(|c| c.x).unwrap_or(1.0),
                "alpha": m.alpha.unwrap_or(1.0),
            })
        })
        .collect();
    serde_json::json!({
        "ok": true,
        "width": map.width,
        "height": map.height,
        "ocean_margin": map.ocean_margin,
        "jpg": base64::engine::general_purpose::STANDARD.encode(&map.jpg),
        "monuments": monuments,
        "team": team,
        "markers": markers,
        "time": st.time.as_ref().map(|t| t.time),
    })
}

/// Короткая сводка для панели «Обзор» на карте: время сервера и вся команда
/// (включая участников без известной позиции на карте).
#[tauri::command]
fn get_overview(state: State<AppState>) -> serde_json::Value {
    let manager = state.manager.lock().unwrap();
    let h = match first_server(&manager) {
        Ok(h) => h,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }),
    };
    let st = h.state.read().unwrap();
    let team: Vec<serde_json::Value> = st
        .team
        .as_ref()
        .map(|t| {
            t.members
                .iter()
                .map(|m| {
                    serde_json::json!({
                        "steam_id": m.steam_id,
                        "name": m.name,
                        "online": m.is_online,
                        "alive": m.is_alive,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "ok": true,
        "connected": st.connected,
        "time": st.time.as_ref().map(|t| t.time),
        "team": team,
    })
}

#[tauri::command]
fn get_chat(state: State<AppState>) -> serde_json::Value {
    let manager = state.manager.lock().unwrap();
    let h = match first_server(&manager) {
        Ok(h) => h,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }),
    };
    let st = h.state.read().unwrap();
    let messages: Vec<serde_json::Value> = st
        .chat
        .iter()
        .rev()
        .take(50)
        .rev()
        .map(|m| {
            serde_json::json!({
                "steam_id": m.steam_id, "name": m.name,
                "message": m.message, "color": m.color, "time": m.time,
            })
        })
        .collect();
    serde_json::json!({ "ok": st.connected, "messages": messages })
}

#[tauri::command]
fn send_chat(state: State<AppState>, text: String) -> Result<(), String> {
    ensure_manual_rustplus_allowed(&state.policy)?;
    use companion::client::Command as C;
    let manager = state.manager.lock().unwrap();
    first_server(&manager)?.send(C::SendTeamMessage(text));
    Ok(())
}

#[tauri::command]
fn get_entities(state: State<AppState>) -> serde_json::Value {
    let manager = state.manager.lock().unwrap();
    let h = match first_server(&manager) {
        Ok(h) => h,
        Err(e) => return serde_json::json!({ "ok": false, "error": e }),
    };
    let st = h.state.read().unwrap();
    let devices = state.devices.lock().unwrap();
    let entities: Vec<serde_json::Value> = st
        .entities
        .iter()
        .map(|e| {
            let name = devices
                .iter()
                .find(|(id, _)| *id == e.entity_id)
                .map(|(_, n)| n.clone())
                .unwrap_or_else(|| format!("#{}", e.entity_id));
            let items: Vec<serde_json::Value> = e
                .items
                .iter()
                .map(|(item_id, qty)| {
                    let name = items::item_name(*item_id).unwrap_or("item");
                    serde_json::json!({ "name": name, "item_id": item_id, "qty": qty })
                })
                .collect();
            serde_json::json!({
                "id": e.entity_id, "name": name, "value": e.value,
                "has_protection": e.has_protection,
                "protection_expiry": e.protection_expiry,
                "items": items,
            })
        })
        .collect();
    serde_json::json!({ "ok": true, "connected": st.connected, "entities": entities })
}

#[tauri::command]
fn add_entity(state: State<AppState>, id: u32, name: String) -> Result<(), String> {
    ensure_manual_rustplus_allowed(&state.policy)?;
    use companion::client::Command as C;
    let manager = state.manager.lock().unwrap();
    {
        let h = first_server(&manager)?;
        let mut st = h.state.write().unwrap();
        if !st.entities.iter().any(|e| e.entity_id == id) {
            let mut e = companion::EntityState::default();
            e.entity_id = id;
            st.entities.push(e);
        }
        h.send(C::WatchEntity(id));
    }
    let mut devices = state.devices.lock().unwrap();
    devices.retain(|(eid, _)| *eid != id);
    devices.push((id, name));
    save_json("devices.json", &*devices);
    Ok(())
}

#[tauri::command]
fn remove_entity(state: State<AppState>, id: u32) -> Result<(), String> {
    ensure_manual_rustplus_allowed(&state.policy)?;
    use companion::client::Command as C;
    let manager = state.manager.lock().unwrap();
    let h = first_server(&manager)?;
    h.state.write().unwrap().entities.retain(|e| e.entity_id != id);
    h.send(C::UnwatchEntity(id));
    {
        let mut devices = state.devices.lock().unwrap();
        devices.retain(|(eid, _)| *eid != id);
        save_json("devices.json", &*devices);
    }
    Ok(())
}

#[tauri::command]
fn set_entity(state: State<AppState>, id: u32, value: bool) -> Result<(), String> {
    ensure_manual_rustplus_allowed(&state.policy)?;
    use companion::client::Command as C;
    let manager = state.manager.lock().unwrap();
    first_server(&manager)?.send(C::SetEntityValue { entity_id: id, value });
    Ok(())
}

#[tauri::command]
fn track_player(state: State<AppState>, app: AppHandle, input: String) -> Result<String, String> {
    let id = enemies::parse_player_input(&input)
        .ok_or("Нужен 17-значный SteamID64 или ссылка BattleMetrics")?;
    {
        let mut tracked = state.tracked.lock().unwrap();
        if !tracked.contains(&id) {
            tracked.push(id);
            save_json("tracked.json", &*tracked);
        }
    }
    // Сразу опросить статус, чтобы не ждать минуту.
    // Safe Mode keeps this manual poll; Offline Mode skips the network call.
    if state.policy.allow(Action::TrackerManual) {
        state.runtime.spawn(poll_watchers_once(app));
    }
    // SteamID64 не помещается в JS-number (2^53), поэтому возвращаем строкой,
    // иначе UI показал бы искажённый последний разряд.
    Ok(id.to_string())
}

#[tauri::command]
fn untrack_player(state: State<AppState>, id: String) -> Result<(), String> {
    // SteamID64 не помещается в JS-number (2^53), поэтому приходит строкой.
    let id: u64 = id
        .parse()
        .map_err(|_| "Некорректный SteamID".to_string())?;
    let mut tracked = state.tracked.lock().unwrap();
    tracked.retain(|&t| t != id);
    save_json("tracked.json", &*tracked);
    drop(tracked);
    state.enemy_statuses.lock().unwrap().retain(|s| s.steam_id != id);
    state.enemy_states.lock().unwrap().remove(&id);
    Ok(())
}

#[tauri::command]
fn refresh_enemies(state: State<AppState>, app: AppHandle) -> Result<(), String> {
    // Немедленный опрос статусов (кнопка «Обновить статус»).
    if !state.policy.allow(Action::TrackerManual) {
        return Err(servers::offline_error());
    }
    state.runtime.spawn(poll_watchers_once(app));
    Ok(())
}

#[tauri::command]
fn get_dossier(state: State<AppState>, id: String) -> String {
    state.dossiers.lock().unwrap().get(&id).cloned().unwrap_or_default()
}

#[tauri::command]
fn save_dossier(state: State<AppState>, id: String, note: String) -> Result<(), String> {
    {
        let mut d = state.dossiers.lock().unwrap();
        if note.trim().is_empty() {
            d.remove(&id);
        } else {
            d.insert(id.clone(), note);
        }
    }
    save_json("dossier.json", &*state.dossiers.lock().unwrap());
    Ok(())
}

#[tauri::command]
fn get_tracked(state: State<AppState>) -> serde_json::Value {
    let statuses = state.enemy_statuses.lock().unwrap();
    let tracked = state.tracked.lock().unwrap();
    // Отдаём всех отслеживаемых: у кого статус ещё не получен (ошибка сети,
    // скрытый профиль) — заглушка, чтобы строка не пропадала из списка.
    let list: Vec<serde_json::Value> = tracked
        .iter()
        .map(|id| match statuses.iter().find(|s| s.steam_id == *id) {
            Some(s) => serde_json::json!({
                // SteamID64 как строка: JS-number теряет точность после 2^53.
                "steam_id": s.steam_id.to_string(), "nickname": s.nickname,
                "online": s.online_state, "server": s.server_name,
                "bm_url": s.bm_url, "game": s.game_name,
                "vac_banned": s.vac_banned, "member_since": s.member_since,
                "realname": s.realname, "location": s.location,
                "avatar": s.avatar,
            }),
            None => serde_json::json!({
                "steam_id": id.to_string(), "nickname": "", "online": "unknown",
                "server": null, "bm_url": null, "game": null,
                "vac_banned": false, "member_since": "", "realname": "",
                "location": "", "avatar": "",
            }),
        })
        .collect();
    serde_json::json!({ "ok": true, "players": list })
}

// ---------- калькуляторы / данные ----------

/// Скан генов по скриншоту: снимок экрана -> OCR -> последовательности.
#[tauri::command]
fn scan_genes_screenshot() -> Result<Vec<String>, String> {
    gene_scan::scan_genes()
}

#[tauri::command]
fn calc_genes(input: String) -> String {    let lines: Vec<String> = input
        .lines()
        .map(|l| l.trim().to_uppercase())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return "Итог: нужно минимум 2 строки — свой саженец и хотя бы один сосед.".into();
    }
    let own = lines[0].clone();
    let mut nb: [String; 4] = Default::default();
    for (i, n) in lines.iter().skip(1).take(4).enumerate() {
        nb[i] = n.clone();
    }
    match genetics::cross(&own, [&nb[0], &nb[1], &nb[2], &nb[3]]) {
        Ok(res) => format!("Итог: {res} — {}", genetics::gene_summary(&res)),
        Err(e) => format!("Итог: ошибка — {e}"),
    }
}

#[tauri::command]
fn recycler_data() -> serde_json::Value {
    let places: Vec<serde_json::Value> = recycler::PLACES
        .iter()
        .map(|name| serde_json::json!({ "name": name }))
        .collect();
    let db: Vec<serde_json::Value> = recycler::RECYCLER_DB
        .iter()
        .map(|(item, outputs)| {
            serde_json::json!({
                "item": item,
                "outputs": outputs.iter().map(|(n, c)| serde_json::json!({"name": n, "count": c})).collect::<Vec<_>>(),
            })
        })
        .collect();
    serde_json::json!({ "places": places, "db": db })
}

#[tauri::command]
fn recycler_calc(place: usize, fuses: u32, list: Vec<(String, u32)>) -> serde_json::Value {
    let Some((mult, cycle)) = recycler::recycler_mode(place, fuses) else {
        return serde_json::json!({
            "error": "Красный переработчик работает только на максимальной мощности электростанции (18+ Heavy Fuse)."
        });
    };
    let mut scrap: u32 = 0;
    let mut items: Vec<(String, u32)> = Vec::new();
    for (name, count) in list {
        if let Some(res) = recycler::recycle_line(&name, count, mult) {
            scrap += res.scrap;
            for (iname, icount) in res.items {
                if let Some(e) = items.iter_mut().find(|(n, _)| *n == iname) {
                    e.1 += icount;
                } else {
                    items.push((iname, icount));
                }
            }
        }
    }
    serde_json::json!({ "scrap": scrap, "items": items, "mult": mult, "cycle": cycle })
}

// ---------- игровые твики (client.cfg) ----------

/// Файл, где храним ручной путь до папки Rust (если автопоиск не нашёл).
fn tweaks_cfg_path() -> std::path::PathBuf {
    Config::dir().join("tweaks.json")
}

/// Найти client.cfg: ручной путь из tweaks.json или автопоиск по библиотекам Steam.
fn tweaks_resolve() -> Option<std::path::PathBuf> {
    let tcfg = tweaks::TweakCfg::load(&tweaks_cfg_path());
    let manual = tcfg
        .rust_dir
        .as_ref()
        .map(|d| std::path::PathBuf::from(d).join("cfg").join("client.cfg"))
        .filter(|p| p.exists());
    manual.or_else(tweaks::find_rust_cfg)
}

#[tauri::command]
fn tweaks_load() -> serde_json::Value {
    let tcfg = tweaks::TweakCfg::load(&tweaks_cfg_path());
    match tweaks_resolve() {
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(text) => serde_json::json!({
                "found": true,
                "path": p.to_string_lossy(),
                "text": text,
                "rust_dir": tcfg.rust_dir.unwrap_or_default(),
            }),
            Err(e) => serde_json::json!({
                "found": false, "path": p.to_string_lossy(),
                "error": format!("не удалось прочитать: {e}"),
                "rust_dir": tcfg.rust_dir.unwrap_or_default(),
            }),
        },
        None => serde_json::json!({
            "found": false,
            "error": "client.cfg не найден",
            "rust_dir": tcfg.rust_dir.unwrap_or_default(),
        }),
    }
}

#[tauri::command]
fn tweaks_set_dir(dir: String) -> Result<(), String> {
    let path = tweaks_cfg_path();
    let mut c = tweaks::TweakCfg::load(&path);
    c.rust_dir = if dir.trim().is_empty() {
        None
    } else {
        Some(dir.trim().to_string())
    };
    c.save(&path).map_err(|e| e.to_string())
}

#[tauri::command]
fn tweaks_apply(text: String) -> Result<String, String> {
    let path = tweaks_resolve().ok_or("client.cfg не найден — укажи папку Rust вручную")?;
    tweaks::backup_once(&path).map_err(|e| e.to_string())?;
    std::fs::write(&path, &text).map_err(|e| format!("write {}: {e}", path.display()))?;
    Ok(path.to_string_lossy().to_string())
}

#[tauri::command]
fn tweaks_restore() -> Result<String, String> {
    let path = tweaks_resolve().ok_or("client.cfg не найден — укажи папку Rust вручную")?;
    match tweaks::restore_backup(&path) {
        Ok(true) => Ok("Настройки восстановлены из бэкапа.".to_string()),
        Ok(false) => Ok("Бэкап ещё не создавался.".to_string()),
        Err(e) => Err(e.to_string()),
    }
}

#[tauri::command]
fn knowledge_data() -> serde_json::Value {
    let crafts: Vec<serde_json::Value> = knowledge::crafts()
        .iter()
        .map(|c| {
            serde_json::json!({
                "name": c.name, "category": c.category, "info": c.craft,
                "where": c.where_find, "extra": c.extra,
            })
        })
        .collect();
    let buildings: Vec<serde_json::Value> = knowledge::buildings()
        .iter()
        .map(|b| {
            serde_json::json!({
                "name": b.name, "hp": b.hp, "raid": b.raid, "decay_hours": b.decay_hours,
            })
        })
        .collect();
    let components: Vec<serde_json::Value> = knowledge::components()
        .iter()
        .map(|c| {
            serde_json::json!({
                "name": c.name, "where": c.where_find, "recycle": c.recycle,
                "used_for": c.used_for,
                "verified": matches!(c.confidence, knowledge::Confidence::Verified),
            })
        })
        .collect();
    let cctv: Vec<serde_json::Value> = knowledge::cctv_codes()
        .iter()
        .map(|(monument, codes)| serde_json::json!({ "monument": monument, "codes": codes }))
        .collect();
    serde_json::json!({ "crafts": crafts, "buildings": buildings, "components": components, "cctv": cctv })
}

// ---------- фоновые задачи ----------

fn spawn_background(app: AppHandle) {
    let st = app.state::<AppState>();
    let runtime = st.runtime.handle().clone();
    drop(st);

    // Опрос статусов отслеживаемых игроков (раз в минуту).
    // В Safe Mode фоновый опрос не выполняется; кнопка «Обновить статус» работает.
    let enemy_app = app.clone();
    runtime.spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(60));
        loop {
            tick.tick().await;
            let allowed = {
                enemy_app
                    .state::<AppState>()
                    .policy
                    .allow(Action::TrackerBackground)
            };
            if !allowed {
                continue;
            }
            poll_watchers_once(enemy_app.clone()).await;
        }
    });

    // События подключения/отключения и статусы каждые 2 секунды.
    runtime.spawn(async move {
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
        loop {
            tick.tick().await;
            let st = app.state::<AppState>();
            let events = st.manager.lock().unwrap().drain_events();
            for ev in events {
                let text = match ev {
                    companion::client_events::Event::Connected(name) => format!("connected:{name}"),
                    companion::client_events::Event::Disconnected(name) => format!("disconnected:{name}"),
                    companion::client_events::Event::TeamMessage { message: m, .. } => {
                        // Игровой чат-бот: команды в тимчате с префиксом «!».
                        if m.message.starts_with('!') && !m.message.starts_with("🤖") {
                            if let Some(cmd) = chat_commands::parse(&m.message, '!') {
                                if let Some(reply) = chat_bot_reply(&app, &st, &cmd) {
                                    let mgr = st.manager.lock().unwrap();
                                    if let Ok(h) = first_server(&mgr) {
                                        h.send(companion::client::Command::SendTeamMessage(reply));
                                    }
                                }
                            }
                        }
                        continue;
                    }
                    companion::client_events::Event::MarkersUpdated { server, markers } => {
                        // Взрывы (возможный рейд): оповещаем один раз на метку.
                        let on_raid = st.cfg.lock().unwrap().notifications.on_raid;
                        let pairs: Vec<(u32, i32)> = markers.iter().map(|m| (m.id, m.r#type)).collect();
                        let fresh = {
                            let mut seen = st.seen_explosions.lock().unwrap();
                            new_explosion_ids(&mut seen, &server, &pairs)
                        };
                        if on_raid {
                            for id in fresh {
                                emit_alert(
                                    &st,
                                    "рейд",
                                    &format!("Взрыв на сервере {server} (метка #{id})"),
                                );
                            }
                        }
                        continue;
                    }
                    companion::client_events::Event::EntityChanged {
                        server,
                        entity_id,
                        value,
                        ..
                    } => {
                        let on_alarm = st.cfg.lock().unwrap().notifications.on_alarm;
                        let triggered = value == Some(true);
                        let newly_triggered = {
                            let mut states = st.alarm_states.lock().unwrap();
                            alarm_transition(&mut states, &server, entity_id, triggered)
                        };
                        if on_alarm && newly_triggered {
                            emit_alert(
                                &st,
                                "сигнализация",
                                &format!("Устройство #{entity_id} сработало на сервере {server}"),
                            );
                        }
                        continue;
                    }
                };
                let _ = app.emit("server-event", text);
            }
            let statuses = read_status(&st.manager.lock().unwrap());
            let _ = app.emit("status", statuses);
            // Всплывающие уведомления из AlertBus -> окно.
            let toasts = {
                let alerts = st.alerts.lock().unwrap();
                alerts
                    .as_ref()
                    .map(|bus| bus.try_popups())
                    .unwrap_or_default()
            };
            for toast in toasts {
                let _ = app.emit(
                    "toast",
                    serde_json::json!({ "title": toast.title, "body": toast.body }),
                );
            }
        }
    });
}

fn load_cfg() -> Config {
    match Config::load() {
        Ok(cfg) => cfg,
        Err(e) => {
            tracing::error!("failed to load config, using defaults: {e:#}");
            Config::default()
        }
    }
}

/// Ответ игрового чат-бота на команду «!...» из тимчата.
fn chat_bot_reply(
    app: &tauri::AppHandle,
    st: &State<AppState>,
    cmd: &chat_commands::ChatCommand,
) -> Option<String> {
    use chat_commands::ChatCommand;
    let fmt_time = |t: f32| {
        let h = (t % 24.0) as u32;
        let min = ((t - t.floor()) * 60.0) as u32;
        format!("{:02}:{:02}", h, min)
    };
    Some(match cmd {
        ChatCommand::Time => {
            let mgr = st.manager.lock().unwrap();
            match first_server(&mgr)
                .ok()
                .and_then(|h| h.state.read().unwrap().time.clone())
            {
                Some(t) => format!("🤖 🕐 Игровое время: {}", fmt_time(t.time)),
                None => "🤖 ⛔ Время сервера пока неизвестно.".into(),
            }
        }
        ChatCommand::Pop => {
            let mgr = st.manager.lock().unwrap();
            match first_server(&mgr)
                .ok()
                .and_then(|h| h.state.read().unwrap().info.clone())
            {
                Some(i) => format!(
                    "🤖 📊 Онлайн: {}/{} (очередь: {})",
                    i.players, i.max_players, i.queued_players
                ),
                None => "🤖 ⛔ Онлайн сервера пока неизвестен.".into(),
            }
        }
        ChatCommand::Team => {
            let mgr = st.manager.lock().unwrap();
            let team = first_server(&mgr)
                .ok()
                .and_then(|h| h.state.read().unwrap().team.clone());
            match team {
                Some(t) if !t.members.is_empty() => {
                    let online = t.members.iter().filter(|m| m.is_online).count();
                    let lines: Vec<String> = t
                        .members
                        .iter()
                        .map(|m| {
                            format!(
                                "{} {}",
                                if m.is_online { "🟢" } else { "⚫" },
                                m.name
                            )
                        })
                        .collect();
                    format!(
                        "🤖 👥 Команда ({online}/{}):\n{}",
                        t.members.len(),
                        lines.join("\n")
                    )
                }
                _ => "🤖 ⛔ Данные команды недоступны.".into(),
            }
        }
        ChatCommand::Help => "🤖 Команды: !time — время, !pop — онлайн, !team — состав команды, !timer 5m — таймер, !help — справка.".into(),
        ChatCommand::Timer { seconds } => {
            let secs = (*seconds).clamp(5.0, 86_400.0);
            let mins = secs / 60.0;
            let label = if mins >= 1.0 {
                format!("{:.0} мин", mins)
            } else {
                format!("{:.0} сек", secs)
            };
            let app2 = app.clone();
            st.runtime.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs_f64(secs)).await;
                let st = app2.state::<AppState>();
                let mgr = st.manager.lock().unwrap();
                if let Ok(h) = first_server(&mgr) {
                    h.send(companion::client::Command::SendTeamMessage(
                        "🤖 ⏰ Таймер закончился!".into(),
                    ));
                }
            });
            format!("🤖 ⏱ Таймер на {label} запущен.")
        }
    })
}

/// Найти системный Evergreen-рантайм: вернуть папку с msedgewebview2.exe.
/// Проверяем и реестр (pv), и файлы на диске — битая установка оставляет
/// ключ pv без файлов и ломает загрузку WebView2
/// («You may have it installed on another user account»).
fn find_system_webview2() -> Option<std::path::PathBuf> {
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
        REG_VALUE_TYPE,
    };
    // ВРЕМЕННАЯ ОТЛАДКА (wvdbg): битность процесса через env не узнать; пропускаем
    const CLIENTS: &[(HKEY, PCWSTR)] = &[
        (
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients"),
        ),
        (
            HKEY_LOCAL_MACHINE,
            w!("SOFTWARE\\Microsoft\\EdgeUpdate\\Clients"),
        ),
        (
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\EdgeUpdate\\Clients"),
        ),
    ];
    // GUID — это ПОДКЛЮЧ внутри Clients, версия хранится в значении "pv".
    const GUID: &str = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    for (root, base) in CLIENTS {
        // Собираем полный путь подключа: <base>\<GUID>
        let base_str: String = unsafe { base.to_string().unwrap_or_default() };
        let full: Vec<u16> = base_str
            .encode_utf16()
            .chain(std::iter::once(b'\\' as u16))
            .chain(GUID.encode_utf16())
            .chain(std::iter::once(0))
            .collect();
        let subkey_full = PCWSTR(full.as_ptr());
        let mut buf = [0u16; 64];
        let mut len = (buf.len() * 2) as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let res = unsafe {
            RegGetValueW(
                *root,
                subkey_full,
                w!("pv"),
                RRF_RT_REG_SZ,
                Some(&mut kind),
                Some(buf.as_mut_ptr().cast()),
                Some(&mut len),
            )
        };
        if res.is_ok() && len >= 2 {
            let chars = (len as usize / 2).saturating_sub(1).min(buf.len());
            let pv = String::from_utf16_lossy(&buf[..chars]);
            let pv = pv.trim().to_string();
            if pv.is_empty() {
                continue;
            }
            for base in [
                r"C:\Program Files (x86)\Microsoft\EdgeWebView\Application",
                r"C:\Program Files\Microsoft\EdgeWebView\Application",
            ] {
                let dir = std::path::Path::new(base).join(&pv);
                if dir.join("msedgewebview2.exe").exists() {
                    return Some(dir);
                }
            }
        }
    }
    None
}

/// Скачивает официальный бутстраппер Evergreen (~2 МБ) и тихо устанавливает
/// его (UAC-запрос). Возвращает true, если после установки рантайм найден.
fn install_webview2() -> bool {
    use std::process::Command;
    let tmp = std::env::temp_dir().join("MicrosoftEdgeWebview2Setup.exe");
    let _ = std::fs::remove_file(&tmp);
    // 1) скачивание (go.microsoft.com — официальная ссылка Microsoft на
    //    свежий Evergreen Bootstrapper, ссылка постоянная).
    let dl = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "[Net.ServicePointManager]::SecurityProtocol='Tls12'; \
             Invoke-WebRequest -Uri 'https://go.microsoft.com/fwlink/?linkid=2124703' \
             -OutFile \"$env:TEMP\\MicrosoftEdgeWebview2Setup.exe\" -UseBasicParsing",
        ])
        .status();
    if !dl.map(|s| s.success()).unwrap_or(false) || !tmp.exists() {
        return false;
    }
    // 2) установка: /silent /install, через RunAs — Windows покажет UAC.
    let inst = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "Start-Process -FilePath \"$env:TEMP\\MicrosoftEdgeWebview2Setup.exe\" \
             -ArgumentList '/silent','/install' -Verb RunAs -Wait",
        ])
        .status();
    if !inst.map(|s| s.success()).unwrap_or(false) {
        return false;
    }
    // Реестр обновляется не мгновенно — даём установщику дописать ключи.
    for _ in 0..10 {
        if find_system_webview2().is_some() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    find_system_webview2().is_some()
}

/// Safe and Offline modes forbid automatic WebView2 downloads at startup.
/// Install the runtime manually before launching in either restricted mode.
pub(crate) fn webview_download_allowed(mode: NetworkMode) -> bool {
    NetPolicy::new(mode).allow(Action::WebViewInstall)
}

/// Ни встроенного, ни системного рантайма: предложить автоустановку в один
/// клик, при отказе — инструкция для ручной установки.
/// Restricted modes do not download: show manual installation instructions.
fn warn_no_webview2(found_local: bool, bad_env: Option<String>, allow_download: bool) -> ! {
    use windows::core::{w, PCWSTR};
    use windows::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, MB_ICONERROR, MB_ICONQUESTION, MB_OK, MB_SETFOREGROUND, MB_YESNO, IDYES,
    };

    // Переменная среды указывает на папку без рантайма — это конфигурация
    // пользователя, автоустановкой не лечится.
    if let Some(env) = bad_env {
        let text = format!(
            "Переменная среды WEBVIEW2_BROWSER_EXECUTABLE_FOLDER указывает на папку без msedgewebview2.exe:\n{env}\n\nУдалите эту переменную, либо укажите её на папку с WebView2 Runtime.\nВстроенная папка WebView2Runtime рядом с программой: {}.",
            if found_local { "найдена" } else { "не найдена" }
        );
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(wide.as_ptr()),
                w!("RustCopilotPro — WebView2 Runtime"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
        std::process::exit(1);
    }

    // Offline Mode: no download and no other network action at start-up.
    if !allow_download {
        let text = format!(
            "Не найден Microsoft Edge WebView2 Runtime (нужен для интерфейса программы).\n\nСейчас включён ограниченный сетевой режим (Safe/Offline): автоматическая загрузка запрещена.\n\n1) Установите WebView2 при подключении к интернету:\nhttps://developer.microsoft.com/microsoft-edge/webview2\n2) Либо положите папку WebView2Runtime рядом с программой (встроенная папка: {}).\n3) Либо задайте network_mode = \"normal\" в config.toml и запустите программу снова.",
            if found_local { "найдена" } else { "не найдена" }
        );
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        unsafe {
            MessageBoxW(
                None,
                PCWSTR(wide.as_ptr()),
                w!("RustCopilotPro — WebView2 Runtime"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
        std::process::exit(1);
    }

    // Защита от цикла: после попытки автоустановки второй раз не спрашиваем.
    if std::env::var_os("RUSTCOPILOT_WV2_INSTALL_DONE").is_some() {
        unsafe {
            MessageBoxW(
                None,
                w!("Установка WebView2 Runtime не помогла.\n\n1) Скачайте Evergreen Bootstrapper вручную:\nhttps://developer.microsoft.com/microsoft-edge/webview2\n2) Установите и запустите программу снова.\n\nЕсли не помогает — перезагрузите ПК после установки."),
                w!("RustCopilotPro — WebView2 Runtime"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
        std::process::exit(1);
    }

    let q = w!("Не найден Microsoft Edge WebView2 Runtime (нужен для интерфейса программы).\n\nСкачать и установить автоматически?\n(~2 МБ, нужен интернет; Windows попросит подтвердить установку)\n\n«Нет» — открою инструкцию для ручной установки.");
    let answer = unsafe {
        MessageBoxW(
            None,
            q,
            w!("RustCopilotPro — первый запуск"),
            MB_YESNO | MB_ICONQUESTION | MB_SETFOREGROUND,
        )
    };
    if answer == IDYES && install_webview2() {
        // Рантайм установлен — перезапускаем программу (с меткой попытки,
        // чтобы при неудаче не зациклиться на вопросе об установке).
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe)
                .env("RUSTCOPILOT_WV2_INSTALL_DONE", "1")
                .spawn();
        }
        std::process::exit(0);
    }
    if answer == IDYES {
        unsafe {
            MessageBoxW(
                None,
                w!("Не удалось установить автоматически.\n\nСкачайте Evergreen Bootstrapper вручную:\nhttps://developer.microsoft.com/microsoft-edge/webview2\nи запустите его, затем откройте программу снова."),
                w!("RustCopilotPro — WebView2 Runtime"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    } else {
        unsafe {
            MessageBoxW(
                None,
                w!("Установите WebView2 Runtime одним из способов:\n\n1) Скачайте Evergreen Bootstrapper (2 МБ):\nhttps://developer.microsoft.com/microsoft-edge/webview2\n\n2) Либо скопируйте программу целиком, вместе с папкой WebView2Runtime (лежит рядом с rustcopilotpro-tauri.exe) — встроенного рантайма достаточно."),
                w!("RustCopilotPro — WebView2 Runtime"),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }
    std::process::exit(1);
}

fn main() {
    // This check runs before any other set-up, so read the stored network mode
    // first (a plain file read). Offline Mode must not download WebView2.
    let allow_webview_download = webview_download_allowed(Config::stored_network_mode());

    // Встроенный WebView2 Runtime рядом с exe: для систем без установленного
    // рантайма (например LTSC). Папка WebView2Runtime лежит рядом с exe
    // в бандле или в src-tauri/ при запуске из target/release.
    let local_runtime = std::env::current_exe().ok().and_then(|p| {
        p.parent().map(|dir| dir.join("WebView2Runtime").join("msedgewebview2.exe").exists())
    }).unwrap_or(false);

    // ВАЖНО: всегда подставляем ПРОВЕРЕННЫЙ рантайм и игнорируем чужие
    // значения переменной. Пользователи, пытавшиеся чинить WebView2, часто
    // оставляют системную WEBVIEW2_BROWSER_EXECUTABLE_FOLDER, указывающую
    // на пустую папку или вообще на копию браузера Edge (версию загрузчик
    // прочитает, а движок создать — нет). Приоритет: встроенная папка
    // WebView2Runtime рядом с exe → системный Evergreen из реестра →
    // автоустановка/инструкция.
    let local = std::env::current_exe().ok().and_then(|p| {
        let dir = p.parent()?;
        [dir.join("WebView2Runtime"), dir.join("..").join("..").join("WebView2Runtime")]
            .into_iter()
            .find(|c| c.join("msedgewebview2.exe").exists())
            .map(|c| c.canonicalize().unwrap_or(c))
    });
    match local.or_else(find_system_webview2) {
        Some(dir) => std::env::set_var("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER", dir),
        None => warn_no_webview2(local_runtime, None, allow_webview_download),
    }

    // Очистка HTTP-кэша WebView2: без этого после обновления exe WebView2
    // может показывать старый фронтенд из кэша. localStorage (темы, настройки)
    // лежит в другой папке и не затрагивается.
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let base = std::path::PathBuf::from(local)
            .join("app.rustcopilotpro/EBWebView/Default");
        for d in ["Cache", "Code Cache"] {
            let _ = std::fs::remove_dir_all(base.join(d));
        }
    }

    tracing_subscriber::fmt().with_env_filter(
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
    ).init();

    let cfg = load_cfg();
    let state = AppState::new(cfg);

    tauri::Builder::default()
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            get_config,
            save_config,
            set_network_mode,
            get_network_mode,
            set_safe_mode,
            get_safe_mode,
            connect_server,
            set_active_server,
            delete_server,
            get_status,
            start_bot,
            stop_bot,
            send_bot_reply,
            server_command,
            calc_genes,
            scan_genes_screenshot,
            recycler_data,
            recycler_calc,
            knowledge_data,
            tweaks_load,
            tweaks_set_dir,
            tweaks_apply,
            tweaks_restore,
            get_map,
    get_overview,
            get_chat,
            send_chat,
            get_entities,
            add_entity,
            remove_entity,
            set_entity,
            track_player,
            untrack_player,
            get_tracked,
            refresh_enemies,
            get_dossier,
            save_dossier,
            get_crosshair,
            set_crosshair,
            get_color_cfg,
            set_color_cfg,
            test_discord,
            test_telegram,
            detect_game_server,
            start_rustplus_setup,
            rustplus_setup_state,
            quick_connect_rustplus,
            diagnose_rustplus_setup,
            submit_rustplus_login_address,
            cancel_rustplus_setup,
            set_vision_preset,
            profiles_list,
            profile_save,
            profile_load,
            profile_delete,
            audio_boost_start,
            audio_boost_devices,
            audio_boost_stop,
            audio_boost_set_gain,
            audio_boost_status,
        ])
        .setup(|app| {
            spawn_background(app.handle().clone());
            // Если Steam уже связан, ждём уведомление о сопряжении без нажатия кнопок.
            arm_rustplus_pairing_listener(app.handle().clone(), std::time::Duration::from_secs(6));
            // Если прошлая сессия завершилась аварийно (например, процесс убили),
            // гамма-рамп или цветовая матрица могли остаться применёнными — сбрасываем.
            reset_color_to_neutral();
            // Восстановить прицел, если был включён в прошлой сессии.
            let cfg: CrosshairCfg = load_json("crosshair.json");
            if cfg.enabled {
                let _ = apply_crosshair(app.handle(), &cfg);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
                .run(|_app, event| {
            // При выходе вернуть глобальные цвета и матрицу в норму.
            if let tauri::RunEvent::Exit = event {
                reset_color_to_neutral();
                let _ = _app.try_state::<AppState>().map(|s| s.audio_booster.stop());
            }
        });
}

// ---------- Аудио-бустер ----------

#[tauri::command]
fn audio_boost_start(
    state: tauri::State<'_, AppState>,
    gain: f32,
    device: Option<String>,
) -> Result<audio_booster::AudioBoostStatus, String> {
    state.audio_booster.start(gain, device)
}

#[tauri::command]
fn audio_boost_devices() -> Result<Vec<audio_booster::AudioDeviceInfo>, String> {
    audio_booster::list_output_devices()
}

#[tauri::command]
fn audio_boost_stop(state: tauri::State<'_, AppState>) {
    state.audio_booster.stop();
}

#[tauri::command]
fn audio_boost_set_gain(state: tauri::State<'_, AppState>, gain: f32) {
    state.audio_booster.set_gain(gain);
}

#[tauri::command]
fn audio_boost_status(state: tauri::State<'_, AppState>) -> audio_booster::AudioBoostStatus {
    state.audio_booster.status()
}

#[cfg(test)]
mod startup_tests {
    use super::*;

    fn temp_path(name: &str) -> (std::path::PathBuf, std::path::PathBuf) {
        let dir = std::env::temp_dir()
            .join(format!("rustcopilotpro_{name}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        (dir, path)
    }

    #[test]
    fn manual_rustplus_requests_are_rejected_only_in_offline_mode() {
        assert!(ensure_manual_rustplus_allowed(&NetPolicy::new(NetworkMode::Normal)).is_ok());
        assert!(ensure_manual_rustplus_allowed(&NetPolicy::new(NetworkMode::Safe)).is_ok());
        assert!(ensure_manual_rustplus_allowed(&NetPolicy::new(NetworkMode::Offline)).is_err());
    }

    #[test]
    fn restricted_modes_never_allow_the_webview_download() {
        assert!(!webview_download_allowed(NetworkMode::Offline));
        assert!(!webview_download_allowed(NetworkMode::Safe));
        assert!(webview_download_allowed(NetworkMode::Normal));
    }

    #[test]
    fn offline_mode_blocks_every_startup_network_action() {
        // Nothing that the start-up path can start is allowed in Offline.
        let policy = NetPolicy::new(NetworkMode::Offline);
        for action in [
            Action::AutoConnect,
            Action::BackgroundPoll,
            Action::Broadcasts,
            Action::TrackerBackground,
            Action::TelegramBot,
            Action::Notifications,
            Action::WebViewInstall,
        ] {
            assert!(!policy.allow(action), "{:?} must be blocked in Offline", action);
        }
    }

    #[test]
    fn settings_save_and_mode_change_keep_each_other() {
        let (dir, path) = temp_path("save_and_mode");
        // 1. The UI saves settings while the live mode is Offline.
        let mut incoming = Config::default();
        incoming.auto_connect = false;
        incoming.ui.theme = "Light".into();
        incoming.notifications.discord_webhook = "https://example.invalid/new".into();
        let saved = merge_saved_config(incoming, NetworkMode::Offline);
        saved.save_to(&path).unwrap();

        // 2. The user then changes the mode. Only the mode changes on disk.
        let changed = merge_saved_config(saved, NetworkMode::Safe);
        changed.save_to(&path).unwrap();

        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Safe);
        assert!(loaded.safe_mode, "legacy flag must follow the mode");
        assert_eq!(loaded.ui.theme, "Light");
        assert_eq!(
            loaded.notifications.discord_webhook,
            "https://example.invalid/new"
        );
        assert!(!loaded.auto_connect);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_settings_does_not_revert_the_live_mode() {
        let (dir, path) = temp_path("mode_wins");
        // The mode is Offline, but the UI still holds an old config copy.
        let mut stale = Config::default();
        stale.network_mode = Some("normal".into());
        stale.ui.font_scale = 1.25;
        let saved = merge_saved_config(stale, NetworkMode::Offline);
        saved.save_to(&path).unwrap();

        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Offline);
        assert_eq!(loaded.ui.font_scale, 1.25);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn old_config_still_migrates_after_the_save_path_changes() {
        let (dir, path) = temp_path("old_config");
        std::fs::write(&path, "servers = []\nsafe_mode = true\n[ui]\ntheme = \"Dark\"\n").unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Safe);
        assert_eq!(loaded.ui.theme, "PRO Dark");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod mode_save_tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir()
            .join(format!("rustcopilotpro_{name}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn mode_save_success_writes_the_file_and_keeps_the_settings() {
        let dir = temp_dir("mode_save_ok");
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.auto_connect = false;
        cfg.ui.theme = "Keep".into();
        cfg.notifications.discord_webhook = "https://example.invalid/keep".into();

        persist_mode(&mut cfg, NetworkMode::Offline, |next| next.save_to(&path))
            .expect("save must work in a writable folder");
        assert_eq!(cfg.network_mode(), NetworkMode::Offline);
        assert!(cfg.safe_mode);

        // Reload: the mode and every other setting are on disk.
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Offline);
        assert!(loaded.safe_mode);
        assert!(!loaded.auto_connect);
        assert_eq!(loaded.ui.theme, "Keep");
        assert_eq!(
            loaded.notifications.discord_webhook,
            "https://example.invalid/keep"
        );

        // Switch again: other settings stay as they are.
        persist_mode(&mut cfg, NetworkMode::Safe, |next| next.save_to(&path)).unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Safe);
        assert_eq!(loaded.ui.theme, "Keep");
        assert_eq!(
            loaded.notifications.discord_webhook,
            "https://example.invalid/keep"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_mode_save_keeps_the_previous_mode_in_memory_and_on_disk() {
        let dir = temp_dir("mode_save_err");
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.set_network_mode(NetworkMode::Safe);
        cfg.ui.theme = "Keep".into();
        cfg.save_to(&path).unwrap();

        // A folder in place of config.toml makes the write fail for real.
        let blocked = dir.join("blocked.toml");
        std::fs::create_dir_all(&blocked).unwrap();
        let err = persist_mode(&mut cfg, NetworkMode::Offline, |next| next.save_to(&blocked));
        assert!(err.is_err(), "save into a folder must fail");

        // Memory keeps the old mode, so the UI can go back to it.
        assert_eq!(cfg.network_mode(), NetworkMode::Safe);
        assert!(cfg.safe_mode);

        // The real file is untouched.
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Safe);
        assert_eq!(loaded.ui.theme, "Keep");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mode_change_never_reverts_a_saved_setting() {
        let dir = temp_dir("mode_keeps_settings");
        let path = dir.join("config.toml");
        // The UI saved new settings while the mode was Normal.
        let mut saved = Config::default();
        saved.ui.theme = "Light".into();
        saved.save_to(&path).unwrap();

        // The user then changes the mode only.
        let mut cfg = Config::load_from(&path).unwrap();
        persist_mode(&mut cfg, NetworkMode::Offline, |next| next.save_to(&path)).unwrap();

        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Offline);
        assert_eq!(loaded.ui.theme, "Light");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
