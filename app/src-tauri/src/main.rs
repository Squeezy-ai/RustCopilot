// RustCopilotPro — Tauri edition. Ядро: конфиг, подключение, бот, статусы.
// Остальные вкладки подключаются командами поверх этого же состояния.

mod alerts;
mod bot;
mod cameras;
mod chat_commands;
mod companion;
mod config;
mod enemies;
mod genetics;
mod items;
mod knowledge;
mod power;
mod recycler;
mod servers;
mod timers;
mod tracker;
mod tweaks;

use config::Config;
use servers::ServerManager;
use std::sync::Mutex;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc::UnboundedSender;

pub struct AppState {
    pub runtime: tokio::runtime::Runtime,
    pub cfg: Mutex<Config>,
    pub manager: Mutex<ServerManager>,
    pub alerts: Mutex<Option<alerts::AlertBus>>,
    pub bot_handle: Mutex<Option<bot::BotHandle>>,
    /// Канал ответов UI -> бот ( бот сам забирает их в Telegram).
    pub bot_reply_tx: Mutex<Option<UnboundedSender<String>>>,
}

impl AppState {
    fn new(cfg: Config) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let handle = runtime.handle().clone();
        let manager = ServerManager::new(handle, &cfg.servers);
        let alerts = alerts::AlertBus::new(cfg.notifications.clone(), runtime.handle().clone());
        Self {
            runtime,
            cfg: Mutex::new(cfg),
            manager: Mutex::new(manager),
            alerts: Mutex::new(Some(alerts)),
            bot_handle: Mutex::new(None),
            bot_reply_tx: Mutex::new(None),
        }
    }
}

// ---------- команды ----------

#[tauri::command]
fn get_config(state: State<AppState>) -> Config {
    state.cfg.lock().unwrap().clone()
}

#[tauri::command]
fn save_config(state: State<AppState>, cfg: Config) -> Result<(), String> {
    cfg.save().map_err(|e| e.to_string())?;
    *state.cfg.lock().unwrap() = cfg;
    Ok(())
}

/// Сохраняет конфиг и перезапускает подключения к серверам.
#[tauri::command]
fn connect_server(state: State<AppState>, cfg: Config) -> Result<(), String> {
    cfg.save().map_err(|e| e.to_string())?;
    let profiles = cfg.servers.clone();
    *state.cfg.lock().unwrap() = cfg;
    state.manager.lock().unwrap().restart(&profiles);
    Ok(())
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
}

fn read_status(manager: &ServerManager) -> Vec<ServerStatus> {
    manager
        .servers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let st = h.state.read().unwrap();
            ServerStatus {
                index: i,
                name: h.name().to_string(),
                connected: st.connected,
                players: st.info.as_ref().map(|i| i.players).unwrap_or(0),
                max_players: st.info.as_ref().map(|i| i.max_players).unwrap_or(0),
                queue: st.info.as_ref().map(|i| i.queued_players).unwrap_or(0),
                time: st.time.as_ref().map(|t| t.time),
                last_error: st.last_error.clone(),
            }
        })
        .collect()
}

#[tauri::command]
fn get_status(state: State<AppState>) -> Vec<ServerStatus> {
    read_status(&state.manager.lock().unwrap())
}

/// Запуск Telegram-бота: команды бота прилетают событием "bot-cmd",
/// ответы уходят через send_bot_reply.
#[tauri::command]
fn start_bot(state: State<AppState>, app: AppHandle) -> Result<String, String> {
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

fn halt_bot(state: &State<AppState>) {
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

// ---------- калькуляторы / данные ----------

#[tauri::command]
fn calc_genes(input: String) -> String {
    let lines: Vec<String> = input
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
                    _ => continue,
                };
                let _ = app.emit("server-event", text);
            }
            let statuses = read_status(&st.manager.lock().unwrap());
            let _ = app.emit("status", statuses);
        }
    });
}

fn load_cfg() -> Config {
    Config::load().unwrap_or_default()
}

fn main() {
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
            connect_server,
            get_status,
            start_bot,
            stop_bot,
            send_bot_reply,
            server_command,
            calc_genes,
            recycler_data,
            recycler_calc,
            knowledge_data,
            tweaks_load,
            tweaks_set_dir,
            tweaks_apply,
            tweaks_restore,
        ])
        .setup(|app| {
            spawn_background(app.handle().clone());
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
