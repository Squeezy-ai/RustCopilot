use crate::alerts::rules::Deduper;
use crate::alerts::{AlertBus, Toast};
use crate::assistant::Assistant;
use crate::bot;
use crate::companion::client::Command;
use crate::companion::client_events::Event;
use crate::companion::proto;
use crate::companion::ServerState;
use crate::config::{Config, ServerProfile};
use crate::genetics;
use crate::items;
use crate::servers::{marker_label, ServerManager};
use crate::theme::Theme;
use crate::timers::{TimerKind, Timers};
use crate::tracker::{Tracker, TrackerEvent};
use eframe::egui;
use egui::{Align2, Color32, ColorImage, FontId, Pos2, Rect, RichText, Vec2};
use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

/// Навигация сайдбара: (иконка, подпись). Индекс = номер вкладки.
const NAV: &[(&str, &str)] = &[
    ("🔌", "Подключение и Бот"),
    ("🗺", "Интерактивная карта"),
    ("👥", "Трекер игроков"),
    ("💬", "Командный чат"),
    ("⚡", "Умная электрика"),
    ("🔔", "События"),
    ("🎯", "Враги онлайн"),
    ("🧬", "Скрещивание генов"),
    ("🔋", "Калькулятор электрики"),
    ("⏳", "Калькулятор гниения"),
    ("♻", "Переработчик"),
    ("🎮", "Игровые твики"),
    ("📖", "Справочник предметов"),
    ("📷", "Камеры наблюдения"),
    ("🤖", "Ассистент"),
];

/// Команды UI -> фоновый вотчер врагов.
enum EnemyCmd {
    Track(u64),
    Untrack(u64),
}

/// Сообщения фонового вотчера врагов -> UI.
enum EnemyMsg {
    Resolved(crate::enemies::EnemyStatus),
    Event(crate::enemies::EnemyEvent),
    Failed(u64),
}

fn tracker_event_text(ev: &TrackerEvent) -> String {
    match ev {
        TrackerEvent::CameOnline { name, .. } => format!("{name} came online"),
        TrackerEvent::WentOffline { name, .. } => format!("{name} went offline"),
        TrackerEvent::Died { name, .. } => format!("{name} died"),
    }
}

fn fmt_seconds(seconds: f64) -> String {
    if seconds >= 3600.0 {
        let h = (seconds / 3600.0).floor() as u32;
        let m = ((seconds % 3600.0) / 60.0).round() as u32;
        if m > 0 { format!("{h}h {m}m") } else { format!("{h}h") }
    } else if seconds >= 60.0 {
        format!("{:.0}m", seconds / 60.0)
    } else {
        format!("{seconds:.0}s")
    }
}

fn batteries_name(idx: usize) -> &'static str {
    crate::power::BATTERIES[idx.min(crate::power::BATTERIES.len() - 1)].0
}

pub struct RustCopilotApp {
    runtime: tokio::runtime::Runtime,
    cfg: Config,
    theme: Theme,
    manager: ServerManager,
    alerts: AlertBus,
    assistant: Assistant,
    timers: Timers,
    tracker: Tracker,
    tracker_path: std::path::PathBuf,
    timers_path: std::path::PathBuf,
    last_tracker_save: std::time::Instant,

    tab: usize,
    server_idx: usize,
    map_layers: MapLayers,
    map_textures: HashMap<usize, (usize, egui::TextureHandle)>,
    seen_explosions: HashMap<u32, ()>,

    // genetics tab
    gene_text: String,
    gene_result: String,

    // assistant tab
    ai_input: String,
    ai_busy: bool,
    ai_rx: Option<mpsc::Receiver<anyhow::Result<String>>>,

    // devices tab
    entity_input: String,
    device_name: String,
    /// Имена устройств по Entity ID (пersistent в devices.json).
    device_names: Vec<(u32, String)>,
    devices_path: std::path::PathBuf,

    // timers tab
    timer_name: String,
    timer_minutes: String,

    // events log
    event_log: Vec<(chrono::DateTime<chrono::Local>, String)>,

    chat_draft: String,
    tracker_query: String,
    tracker_sort_by_last_seen: bool,

    // power calculator: counts per consumer/source, battery choice
    power_loads: Vec<(String, f64, i32)>,
    power_sources: Vec<(String, i32)>,
    power_battery: usize,
    power_count: i32,

    cameras: crate::cameras::CameraBook,
    cameras_path: std::path::PathBuf,
    camera_name: String,
    camera_code: String,

    // recycler tab
    recycler_idx: usize,
    recycler_count: u32,
    recycler_safe: bool,
    recycler_list: Vec<(&'static str, u32)>,
    // decay tab
    decay_sel: usize,
    decay_hp_text: String,
    // knowledge tab
    kb_search: String,
    kb_cat: usize,
    // game tweaks tab
    tweaks_cfg: crate::tweaks::TweakCfg,
    tweaks_path: std::path::PathBuf,
    tweaks_cfg_file: Option<std::path::PathBuf>,
    tweaks_text: Option<String>,
    tweaks_status: String,

    // enemies tab
    enemy_input: String,
    enemy_tracked: Vec<u64>,
    enemy_statuses: Vec<crate::enemies::EnemyStatus>,
    enemy_tx: Option<tokio::sync::mpsc::UnboundedSender<EnemyCmd>>,
    enemy_rx: Option<tokio::sync::mpsc::UnboundedReceiver<EnemyMsg>>,
    toasts: Vec<Toast>,

    // telegram bot
    bot_handle: Option<bot::BotHandle>,
    bot_cmd_rx: Option<tokio::sync::mpsc::UnboundedReceiver<String>>,
    bot_reply_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    deduper: Deduper,
    rate: crate::alerts::rules::RateLimiter,
}

#[derive(Default, Clone, Copy)]
struct MapLayers {
    team: bool,
    players: bool,
    vending: bool,
    vehicles: bool,
    explosions: bool,
    monuments: bool,
    heat: bool,
}

impl RustCopilotApp {
    pub fn new(cc: &eframe::CreationContext<'_>, cfg: Config) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("tokio runtime");
        let handle = runtime.handle().clone();

        let theme = Theme::from_cfg(&cfg.ui.theme, cfg.ui.font_scale);
        theme.apply(&cc.egui_ctx);

        let manager = ServerManager::new(handle.clone(), &cfg.servers);
        let alerts = AlertBus::new(cfg.notifications.clone(), handle);
        let assistant = Assistant::new(cfg.ai.clone());

        let tracker_path = Config::data_dir().join("tracker.json");
        let tracker = Tracker::load(&tracker_path).unwrap_or_default();
        let timers_path = Config::data_dir().join("timers.json");
        let timers = Timers::load(&timers_path).unwrap_or_default();

        let mut app = Self {
            runtime,
            cfg,
            theme,
            manager,
            alerts,
            assistant,
            timers,
            tracker,
            tracker_path,
            timers_path,
            last_tracker_save: std::time::Instant::now(),
            tab: 0,
            server_idx: 0,
            map_layers: MapLayers {
                team: true,
                players: true,
                vending: true,
                vehicles: true,
                explosions: true,
                monuments: true,
                heat: false,
            },
            map_textures: HashMap::new(),
            seen_explosions: HashMap::new(),
            gene_text: String::new(),
            gene_result: String::new(),
            ai_input: String::new(),
            ai_busy: false,
            ai_rx: None,
            entity_input: String::new(),
            timer_name: String::new(),
            timer_minutes: "30".into(),
            event_log: Vec::new(),
            chat_draft: String::new(),
            tracker_query: String::new(),
            tracker_sort_by_last_seen: false,
            power_loads: crate::power::consumers()
                .into_iter()
                .filter(|(n, _)| ["Auto Turret", "SAM Site", "Ceiling Light", "CCTV Camera", "Storage Monitor"].contains(n))
                .map(|(n, w)| (n.to_string(), w, 0i32))
                .collect(),
            power_sources: vec![("Ветрогенератор".to_string(), 1)],
            power_battery: 0,
            power_count: 0,
            cameras: Default::default(),
            cameras_path: Config::data_dir().join("cameras.json"),
            camera_name: String::new(),
            camera_code: String::new(),
            recycler_idx: 0,
            recycler_count: 1,
            recycler_safe: false,
            recycler_list: Vec::new(),
            decay_sel: 0,
            decay_hp_text: "250".into(),
            kb_search: String::new(),
            kb_cat: 0,
            device_name: String::new(),
            device_names: std::fs::read_to_string(Config::data_dir().join("devices.json"))
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default(),
            devices_path: Config::data_dir().join("devices.json"),
            tweaks_cfg: crate::tweaks::TweakCfg::load(&Config::data_dir().join("tweaks.json")),
            tweaks_path: Config::data_dir().join("tweaks.json"),
            tweaks_cfg_file: None,
            tweaks_text: None,
            tweaks_status: String::new(),
            enemy_input: String::new(),
            enemy_tracked: Vec::new(),
            enemy_statuses: Vec::new(),
            enemy_tx: None,
            enemy_rx: None,
            toasts: Vec::new(),
            bot_handle: None,
            bot_cmd_rx: None,
            bot_reply_tx: None,
            deduper: Deduper::new(),
            rate: crate::alerts::rules::RateLimiter::new(),
        };
        app.start_bot();
        app.start_enemy_watcher();
        app
    }

    /// Фоновый вотчер врагов: держит EnemyWatcher и раз в минуту опрашивает
    /// Steam XML (fallback BattleMetrics), события шлёт в UI-канал.
    fn start_enemy_watcher(&mut self) {
        let (msg_tx, msg_rx) = tokio::sync::mpsc::unbounded_channel::<EnemyMsg>();
        let (cmd_tx, mut cmd_rx) = tokio::sync::mpsc::unbounded_channel::<EnemyCmd>();
        self.runtime.handle().spawn(async move {
            let mut watcher = crate::enemies::EnemyWatcher::default();
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    cmd = cmd_rx.recv() => match cmd {
                        None => break,
                        Some(EnemyCmd::Track(id)) => match crate::enemies::resolve(id).await {
                            Ok(status) => {
                                watcher.track(id);
                                let _ = msg_tx.send(EnemyMsg::Resolved(status));
                            }
                            Err(_) => {
                                let _ = msg_tx.send(EnemyMsg::Failed(id));
                            }
                        },
                        Some(EnemyCmd::Untrack(id)) => watcher.untrack(id),
                    },
                    _ = interval.tick() => {
                        for ev in watcher.poll_once().await {
                            let _ = msg_tx.send(EnemyMsg::Event(ev));
                        }
                    }
                }
            }
        });
        self.enemy_tx = Some(cmd_tx);
        self.enemy_rx = Some(msg_rx);
    }

    fn start_bot(&mut self) {
        let token = self.cfg.notifications.telegram.bot_token.trim().to_string();
        if token.is_empty() {
            return;
        }
        let chat = self.cfg.notifications.telegram.chat_id.trim().to_string();
        let (cmd_tx, cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (reply_tx, reply_rx) = tokio::sync::mpsc::unbounded_channel();
        let handle = bot::spawn_bot(token, chat, cmd_tx, reply_rx, self.runtime.handle().clone());
        self.bot_handle = Some(handle);
        self.bot_cmd_rx = Some(cmd_rx);
        self.bot_reply_tx = Some(reply_tx);
        self.log("telegram bot started");
    }

    fn pump_bot(&mut self) {
        let mut cmds = Vec::new();
        if let Some(rx) = &mut self.bot_cmd_rx {
            while let Ok(c) = rx.try_recv() {
                cmds.push(c);
            }
        }
        for c in cmds {
            self.handle_bot_command(&c);
        }
    }

    /// In-game chat bot (ported from RustAssist): team members type
    /// `!time`, `!team`, `!pop`, `!timer 5m` in the team chat.
    fn handle_ingame_command(&mut self, server: &str, text: &str) {
        let Some(cmd) = crate::chat_commands::parse(text, '!') else {
            return;
        };
        let reply = match cmd {
            crate::chat_commands::ChatCommand::Time => self
                .with_state_named(server, |s| {
                    s.time.as_ref().map(|t| {
                        format!("Сейчас {:.1} (рассвет {}, закат {})", t.time, t.sunrise, t.sunset)
                    })
                })
                .flatten()
                .unwrap_or_else(|| "Нет данных о времени (нет подключения)".into()),
            crate::chat_commands::ChatCommand::Team => self
                .with_state_named(server, |s| {
                    s.team.as_ref().map(|team| {
                        let online: Vec<&str> = team
                            .members
                            .iter()
                            .filter(|m| m.is_online)
                            .map(|m| m.name.as_str())
                            .collect();
                        format!(
                            "Онлайн команды ({}/{}): {}",
                            online.len(),
                            team.members.len(),
                            if online.is_empty() { "—".to_string() } else { online.join(", ") }
                        )
                    })
                })
                .flatten()
                .unwrap_or_else(|| "Нет данных о команде".into()),
            crate::chat_commands::ChatCommand::Pop => self
                .with_state_named(server, |s| {
                    s.info.as_ref().map(|i| format!("Игроков на сервере: {}/{}", i.players, i.max_players))
                })
                .flatten()
                .unwrap_or_else(|| "Нет данных о сервере".into()),
            crate::chat_commands::ChatCommand::Help => {
                "Команды: !time, !team, !pop, !timer 5m".to_string()
            }
            crate::chat_commands::ChatCommand::Timer { seconds } => {
                let name = format!("[{server}] ⏰ Таймер истёк");
                self.timers.add_custom(name, seconds / 60.0);
                format!("Таймер на {} запущен", fmt_seconds(seconds))
            }
        };
        if let Some(h) = self.manager.servers.iter().find(|h| h.name() == server) {
            h.send(Command::SendTeamMessage(reply));
        }
    }

    /// In-game reply for expired timers created via `!timer`.
    fn pump_timer_replies(&mut self) {
        let now = chrono::Local::now();
        let due: Vec<(String, String, String)> = self
            .timers
            .items
            .iter()
            .filter(|t| {
                t.name.starts_with('[')
                    && t.ends_at.map(|e| e < now).unwrap_or(false)
            })
            .map(|t| {
                let rest = t.name.trim_start_matches('[');
                let (server, label) = rest.split_once("] ").unwrap_or((rest, "⏰ Таймер истёк"));
                (server.to_string(), label.to_string(), t.id.clone())
            })
            .collect();
        for (server, label, id) in due {
            self.timers.remove(&id);
            if let Some(h) = self.manager.servers.iter().find(|h| h.name() == server) {
                h.send(Command::SendTeamMessage(label));
            }
        }
    }

    fn with_state_named<R>(&self, server: &str, f: impl FnOnce(&ServerState) -> R) -> Option<R> {
        let h = self.manager.servers.iter().find(|h| h.name() == server)?;
        let guard = h.state.read().unwrap();
        Some(f(&guard))
    }

    fn handle_bot_command(&mut self, text: &str) {
        // Telegram inline switch callbacks from the smart-electric keyboard
        if let Some(id) = text.strip_prefix("sw_on_") {
            if let Ok(eid) = id.parse::<u32>() {
                if let Some(h) = self.manager.servers.get(self.server_idx) {
                    h.send(Command::SetEntityValue { entity_id: eid, value: true });
                    self.log(format!("tg: switch {eid} -> ON"));
                }
            }
            return;
        }
        if let Some(id) = text.strip_prefix("sw_off_") {
            if let Ok(eid) = id.parse::<u32>() {
                if let Some(h) = self.manager.servers.get(self.server_idx) {
                    h.send(Command::SetEntityValue { entity_id: eid, value: false });
                    self.log(format!("tg: switch {eid} -> OFF"));
                }
            }
            return;
        }        let reply = |s: &mut Self, msg: String| {
            if let Some(tx) = &s.bot_reply_tx {
                tx.send(msg).ok();
            }
        };
        let cmd = text.trim().to_lowercase();
        match cmd.as_str() {
            "/help" | "help" => reply(self, "Commands: /status, /time, /players".into()),
            "/status" | "status" => {
                let mut msg = String::from("RustCopilotPro status:\n");
                for h in &self.manager.servers {
                    let st = h.state.read().unwrap();
                    let conn = if st.connected { "online" } else { "offline" };
                    let players = st.info.as_ref().map(|i| format!("{}/{}", i.players, i.max_players)).unwrap_or_else(|| "?".into());
                    msg.push_str(&format!("• {} — {}, players: {}\n", h.name(), conn, players));
                }
                reply(self, msg);
            }
            "/time" | "time" => {
                let t = self.with_state(|s| s.time.as_ref().map(|t| t.time)).flatten();
                match t {
                    Some(t) => {
                        let h = t as u32;
                        let mnt = ((t - h as f32) * 60.0) as u32;
                        reply(self, format!("In-game time: {h:02}:{mnt:02}"));
                    }
                    None => reply(self, "No time data (not connected?)".into()),
                }
            }
            "/players" | "players" => {
                let team = self.with_state(|s| s.team.clone()).flatten();
                match team {
                    Some(team) => {
                        let mut msg = String::from("Team:\n");
                        for m in &team.members {
                            let status = if !m.is_online { "offline" } else if m.is_alive { "online" } else { "dead" };
                            msg.push_str(&format!("• {} ({status})\n", m.name));
                        }
                        reply(self, msg);
                    }
                    None => reply(self, "No team info".into()),
                }
            }
            // Кнопки главного меню клавиатуры (перенесены из старой версии).
            "онлайн и время" => {
                let mut msg = String::new();
                if let Some(h) = self.manager.servers.get(self.server_idx) {
                    let st = h.state.read().unwrap();
                    match (&st.info, &st.time) {
                        (Some(info), Some(t)) => {
                            let online_team = st.team.as_ref().map(|team| {
                                team.members.iter().filter(|m| m.is_online).count()
                            });
                            msg.push_str(&format!(
                                "🖥 {}: {}/{}{}\n",
                                h.name(),
                                info.players,
                                info.max_players,
                                online_team.map(|n| format!(", онлайн команды {n}")).unwrap_or_default()
                            ));
                            let hh = t.time as u32;
                            let mm = ((t.time - hh as f32) * 60.0) as u32;
                            msg.push_str(&format!(
                                "🕐 Время: {hh:02}:{mm:02} (рассвет {}, закат {})",
                                t.sunrise, t.sunset
                            ));
                        }
                        _ => msg.push_str("Нет подключения к серверу"),
                    }
                } else {
                    msg.push_str("Нет подключения к серверу");
                }
                reply(self, msg);
            }
            "команда" => {
                let team = self.with_state(|s| s.team.clone()).flatten();
                match team {
                    Some(team) if !team.members.is_empty() => {
                        let mut msg = format!("👥 Команда ({}/{}):\n",
                            team.members.iter().filter(|m| m.is_online).count(),
                            team.members.len());
                        for m in &team.members {
                            let status = if !m.is_online { "⚪ offline" } else if m.is_alive { "🟢 онлайн" } else { "💀 мёртв" };
                            msg.push_str(&format!("• {} — {status}\n", m.name));
                        }
                        reply(self, msg);
                    }
                    Some(_) => reply(self, "Нет данных о команде".into()),
                    None => reply(self, "Нет данных о команде".into()),
                }
            }
            "умная электрика" => {
                let entries: Vec<(String, bool)> = self
                    .with_state(|s| {
                        s.entities
                            .iter()
                            .filter(|e| e.type_ == 1)
                            .map(|e| (e.entity_id.to_string(), e.value.unwrap_or(false)))
                            .collect()
                    })
                    .unwrap_or_default();
                if entries.is_empty() {
                    reply(self, "Нет отслеживаемых выключателей. Добавьте их на вкладке «⚡ Умная электрика».".into());
                } else {
                    let kb = bot::encode_switch_kb(&entries);
                    reply(self, format!("kbdsw:{kb}"));
                }
            }
            "враги онлайн" => {
                if self.enemy_tracked.is_empty() {
                    reply(self, "Враги не отслеживаются".into());
                } else {
                    let mut msg = String::from("🎯 Враги:\n");
                    for id in &self.enemy_tracked {
                        match self.enemy_statuses.iter().find(|s| s.steam_id == *id) {
                            Some(st) => {
                                if st.online_state.eq_ignore_ascii_case("online") {
                                    let server = st.server_name.as_deref().unwrap_or("сервер неизвестен");
                                    msg.push_str(&format!("• {} — 🟢 онлайн на {server}\n", st.nickname));
                                } else {
                                    msg.push_str(&format!("• {} — ⚫ оффлайн\n", st.nickname));
                                }
                            }
                            None => msg.push_str(&format!("• {id} — ⚠ не удалось проверить\n")),
                        }
                    }
                    reply(self, msg);
                }
            }
            "коды камер" => {
                let mut msg = String::from("📷 CCTV-коды:\n");
                for (monument, codes) in crate::knowledge::cctv_codes() {
                    msg.push_str(&format!("• {monument}: {}\n", codes.join(", ")));
                }
                reply(self, msg);
            }
            other => reply(self, format!("Unknown command: {other}. Try /help")),
        }
    }

    fn state(&self) -> Option<std::sync::Arc<std::sync::RwLock<ServerState>>> {
        self.manager.servers.get(self.server_idx).map(|h| h.state.clone())
    }

    fn with_state<R>(&self, f: impl FnOnce(&ServerState) -> R) -> Option<R> {
        let st = self.state()?;
        let guard = st.read().unwrap();
        Some(f(&guard))
    }

    fn log(&mut self, msg: impl Into<String>) {
        self.event_log.push((chrono::Local::now(), msg.into()));
        if self.event_log.len() > 400 {
            self.event_log.remove(0);
        }
    }

    /// Сохраняет имена устройств (devices.json).
    fn save_device_names(&self) {
        if let Ok(s) = serde_json::to_string_pretty(&self.device_names) {
            let _ = std::fs::write(&self.devices_path, s);
        }
    }
}

impl eframe::App for RustCopilotApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.theme.apply(&ctx);
        self.pump_events();
        self.pump_bot();
        self.pump_ai();
        self.pump_timer_replies();
        self.pump_enemies();

        self.sidebar(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);

            match self.tab {
                0 => self.show_settings(ui),
                1 => self.show_map(ui),
                2 => self.show_team(ui),
                3 => self.show_chat(ui),
                4 => self.show_devices(ui),
                5 => self.show_events(ui),
                6 => self.show_enemies(ui),
                7 => self.show_genetics(ui),
                8 => self.show_power(ui),
                9 => self.show_decay(ui),
                10 => self.show_recycler(ui),
                11 => self.show_tweaks(ui),
                12 => self.show_knowledge(ui),
                13 => self.show_cameras(ui),
                _ => self.show_assistant(ui),
            }
        });

        self.draw_toasts(&ctx);
        ctx.request_repaint_after(Duration::from_secs(1));
    }

    fn on_exit(&mut self) {
        let _ = self.tracker.save(&self.tracker_path);
        let _ = self.timers.save(&self.timers_path);
        let _ = self.cfg.save();
    }
}

impl RustCopilotApp {
    // ---------- background pump ----------

    fn pump_events(&mut self) {
        let now = chrono::Local::now();
        for ev in self.manager.drain_events() {
            match ev {
                Event::Connected(name) => {
                    self.toasts.push(Toast { title: format!("{name}: connected"), body: String::new(), time: now });
                    self.log(format!("connected to {name}"));
                }
                Event::Disconnected(name) => {
                    self.toasts.push(Toast { title: format!("{name}: disconnected"), body: String::new(), time: now });
                    self.log(format!("lost connection to {name}"));
                }
                Event::MarkersUpdated(markers) => {
                    for m in &markers {
                        let kind = match m.r#type {
                            t if t == proto::AppMarkerType::CargoShip as i32 => Some(TimerKind::CargoShip),
                            t if t == proto::AppMarkerType::PatrolHelicopter as i32 => Some(TimerKind::PatrolHeli),
                            t if t == proto::AppMarkerType::Ch47 as i32 => Some(TimerKind::Ch47),
                            t if t == proto::AppMarkerType::Explosion as i32 => Some(TimerKind::Explosion),
                            _ => None,
                        };
                        if let Some(kind) = kind {
                            if kind == TimerKind::Explosion && self.seen_explosions.insert(m.id, ()).is_none() {
                                self.log(format!("raid/explosion marker at {:.0}/{:.0}", m.x, m.y));
                                if self.cfg.notifications.on_raid {
                                    self.alerts.alert("RustCopilotPro: raid?", &format!("Explosion at {:.0}/{:.0}", m.x, m.y));
                                }
                            }
                            self.timers.observe_event(kind, m.id, now);
                        }
                    }
                    self.timers.expire_finished(now);
                }
                Event::TeamMessage { server, message } => {
                    if self.cfg.notifications.popup_enabled {
                        self.toasts.push(Toast {
                            title: format!("team: {}", message.name),
                            body: message.message.clone(),
                            time: now,
                        });
                    }
                    self.handle_ingame_command(&server, &message.message);
                }
                Event::EntityChanged { server, entity_id, value, .. } => {
                    if value == Some(true) && self.cfg.notifications.on_alarm {
                        self.alerts.alert("RustCopilotPro: alarm", &format!("{server}: device {entity_id} triggered"));
                        self.log(format!("{server}: alarm on entity {entity_id}"));
                    }
                }
            }
        }
        self.toasts.retain(|t| (chrono::Local::now() - t.time).num_seconds() < 8);
    }

    fn pump_ai(&mut self) {
        if self.ai_busy {
            if let Some(rx) = &self.ai_rx {
                if let Ok(res) = rx.try_recv() {
                    self.ai_busy = false;
                    self.ai_rx = None;
                    match res {
                        Ok(_) => {}
                        Err(e) => self.log(format!("assistant error: {e}")),
                    }
                }
            }
        }
        // feed tracker from team info of the selected server
        let now = chrono::Local::now();
        if let Some(idx) = self.manager.servers.get(self.server_idx).map(|h| h.profile.name.clone()) {
            if let Some(st) = self.state() {
                let guard = st.read().unwrap();
                if let Some(team) = &guard.team {
                    for m in &team.members {
                        if let Some(ev) = self.tracker.update_player(m.steam_id, &m.name, &idx, m.is_online, m.is_alive, now) {
                            self.log(tracker_event_text(&ev));
                            if self.cfg.notifications.on_tracker {
                                let key = crate::alerts::rules::hash_key(&format!("{ev:?}"));
                                if self.deduper.allow(key, chrono::Duration::minutes(10))
                                    && self.rate.allow(crate::alerts::rules::hash_key("tracker"), 30)
                                {
                                    self.alerts.alert("RustCopilotPro: tracker", &tracker_event_text(&ev));
                                }
                            }
                        }
                    }
                }
            }
        }
        if self.last_tracker_save.elapsed() >= std::time::Duration::from_secs(10) {
            self.last_tracker_save = std::time::Instant::now();
            let _ = self.tracker.save(&self.tracker_path);
            let _ = self.timers.save(&self.timers_path);
        }
    }

    // ---------- top bar ----------

    // ---------- theme helpers ----------

    /// Карточка как в старом PRO: #1e222b, обводка #2a2f3d, радиус 10, отступ 18.
    fn card<R>(theme: &Theme, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        egui::Frame::new()
            .fill(theme.card())
            .corner_radius(10.0)
            .inner_margin(18.0)
            .stroke(egui::Stroke::new(1.0, theme.card_stroke()))
            .show(ui, |ui| add(ui))
            .inner
    }

    /// Тёмный результат-бокс с оранжевой полосой слева (класс `.result-box`).
    fn result_box(theme: &Theme, ui: &mut egui::Ui, content: impl Into<String>) {
        let accent = theme.accent();
        let bg = match theme.name.as_str() {
            "Light" => Color32::from_rgb(245, 243, 238),
            _ => Color32::from_rgb(15, 17, 21), // #0f1115
        };
        let resp = egui::Frame::new()
            .fill(bg)
            .corner_radius(6.0)
            .inner_margin(14.0)
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width() - 4.0);
                ui.label(
                    RichText::new(content.into())
                        .font(egui::FontId::monospace(13.0)),
                );
            });
        let r = resp.response.rect;
        ui.painter()
            .rect_filled(Rect::from_min_size(r.left_top(), egui::vec2(3.0, r.height())), 1.0, accent);
    }

    /// Тёмная строка-элемент списка (класс `.device-item` / `.cctv-item`).
    fn dark_item(theme: &Theme, ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
        let bg = match theme.name.as_str() {
            "Light" => Color32::from_rgb(245, 243, 238),
            _ => Color32::from_rgb(15, 17, 21), // #0f1115
        };
        egui::Frame::new()
            .fill(bg)
            .corner_radius(6.0)
            .inner_margin(egui::Margin::symmetric(10, 8))
            .stroke(egui::Stroke::new(1.0, theme.card_stroke()))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width() - 4.0);
                add(ui);
            });
        ui.add_space(6.0);
    }

    /// Второстепенная кнопка (класс `.secondary`): панельный фон, обводка.
    fn secondary_button(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(text).color(Color32::WHITE))
                .fill(self.theme.side())
                .stroke(egui::Stroke::new(1.0, self.theme.card_stroke()))
                .corner_radius(6.0),
        )
    }

    /// Акцентная (оранжевая) кнопка как в старой версии.
    fn primary_button(&self, ui: &mut egui::Ui, text: &str) -> egui::Response {
        Self::accent_button(ui, text, self.theme.accent())
    }

    /// Акцентная кнопка без заимствования self — доступна из замыканий карточек.
    fn accent_button(ui: &mut egui::Ui, text: &str, accent: Color32) -> egui::Response {
        ui.add(
            egui::Button::new(RichText::new(text).color(Color32::WHITE).strong())
                .fill(accent)
                .corner_radius(6.0),
        )
    }

    /// Боковая панель навигации с иконками (стиль старой версии).
    fn sidebar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::left("sidebar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(self.theme.side())
                    .inner_margin(egui::Margin { left: 12, right: 12, top: 18, bottom: 18 })
                    .stroke(egui::Stroke::new(1.0, self.theme.card_stroke())),
            )
            .show(ui, |ui| {
                ui.set_width(221.0); // 221 + 2*12 = 245 как в старом PRO
                ui.label(RichText::new("🦀 RustCopilotPro").strong().size(20.0).color(Color32::WHITE));
                ui.add_space(20.0);

                // Выбор сервера + игровое время + ошибки связи
                if self.manager.servers.is_empty() {
                    ui.label(RichText::new("Нет серверов — откройте «🔌 Подключение и Бот»").small().weak());
                } else {
                    let names: Vec<String> = self
                        .manager
                        .servers
                        .iter()
                        .map(|h| h.name().to_string())
                        .collect();
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("server_sel")
                            .selected_text(
                                names
                                    .get(self.server_idx)
                                    .map(|s| s.as_str())
                                    .unwrap_or("?"),
                            )
                            .show_ui(ui, |ui| {
                                for (i, n) in names.iter().enumerate() {
                                    ui.selectable_value(&mut self.server_idx, i, n.clone());
                                }
                            });
                        if ui.button("↻").clicked() {
                            if let Some(h) = self.manager.servers.get(self.server_idx) {
                                h.send(Command::RefreshMarkers);
                                h.send(Command::RefreshTeam);
                            }
                        }
                    });
                    if let Some(t) = self.with_state(|s| s.time.as_ref().map(|t| t.time)).flatten() {
                        let hh = t as u32;
                        let mm = ((t - hh as f32) * 60.0) as u32;
                        ui.label(RichText::new(format!("🕐 {hh:02}:{mm:02}")).small().weak());
                    }
                    if let Some(err) = self.with_state(|s| s.last_error.clone()).flatten() {
                        ui.label(
                            RichText::new(err)
                                .small()
                                .color(Color32::from_rgb(220, 120, 120)),
                        );
                    }
                }
                ui.add_space(8.0);

                for (i, (icon, label)) in NAV.iter().enumerate() {
                    let selected = self.tab == i;
                    let text = RichText::new(format!("{icon}  {label}"))
                        .size(13.5)
                        .color(if selected { Color32::WHITE } else { self.theme.muted() });
                    let btn = egui::Button::new(text)
                        .fill(if selected { self.theme.accent() } else { Color32::TRANSPARENT })
                        .corner_radius(8.0)
                        .min_size(egui::vec2(ui.available_width(), 30.0));
                    if ui.add(btn).clicked() {
                        self.tab = i;
                    }
                    ui.add_space(4.0);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.add_space(8.0);
                    // Статус-бокс как в старом PRO: карточка с точкой соединения.
                    let connected = self.with_state(|s| s.connected).unwrap_or(false);
                    let dot = if connected {
                        Color32::from_rgb(46, 204, 113) // #2ecc71
                    } else {
                        Color32::from_rgb(231, 76, 60) // #e74c3c
                    };
                    egui::Frame::new()
                        .fill(self.theme.card())
                        .corner_radius(8.0)
                        .inner_margin(12.0)
                        .stroke(egui::Stroke::new(1.0, self.theme.card_stroke()))
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width() - 4.0);
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(dot).size(12.0));
                                ui.label(
                                    RichText::new(if connected { "Подключено к Rust+" } else { "Отключено от Rust+" })
                                        .size(12.0),
                                );
                            });
                        });
                    ui.add_space(8.0);
                    // Кнопка смены режима окна (secondary с обводкой).
                    if ui
                        .add(
                            egui::Button::new(RichText::new("🔄 Сменить режим окна").color(Color32::WHITE).size(12.5))
                                .fill(Color32::TRANSPARENT)
                                .stroke(egui::Stroke::new(1.0, self.theme.card_stroke()))
                                .corner_radius(8.0)
                                .min_size(egui::vec2(ui.available_width(), 30.0)),
                        )
                        .clicked()
                    {
                        let fs = ui.input(|i| i.viewport().fullscreen.unwrap_or(false));
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
                    }
                });
            });
    }

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        // Верхний бар убран: выбор сервера и статус переехали в сайдбар.
        let _ = (self, ui);
    }

    // ---------- map ----------

    fn show_map(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.map_layers.team, "Team");
            ui.checkbox(&mut self.map_layers.players, "Players");
            ui.checkbox(&mut self.map_layers.vending, "Vending");
            ui.checkbox(&mut self.map_layers.vehicles, "Vehicles");
            ui.checkbox(&mut self.map_layers.explosions, "Explosions");
            ui.checkbox(&mut self.map_layers.monuments, "Monuments");
            ui.checkbox(&mut self.map_layers.heat, "Heatmap");
        });
        ui.separator();

        let Some(state) = self.state() else {
            ui.centered_and_justified(|ui| ui.label("No server selected"));
            return;
        };
        let guard = state.read().unwrap();
        let Some(map) = guard.map.clone() else {
            ui.centered_and_justified(|ui| {
                ui.label(if guard.connected { "Loading map..." } else { "Not connected" });
            });
            return;
        };

        // texture cache
        let tex = match self.map_textures.get(&self.server_idx) {
            Some((len, tex)) if *len == map.jpg.len() => tex.clone(),
            _ => match image::load_from_memory(&map.jpg) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let ci = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                    let tex = ui.ctx().load_texture("map", ci, egui::TextureOptions::LINEAR);
                    self.map_textures.insert(self.server_idx, (map.jpg.len(), tex.clone()));
                    tex
                }
                Err(_) => {
                    ui.label("Bad map image");
                    return;
                }
            },
        };

        let avail = ui.available_size();
        let scale = (avail.x / map.width as f32).min(avail.y / map.height as f32);
        let size = Vec2::new(map.width as f32 * scale, map.height as f32 * scale);
        let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
        let painter = ui.painter_at(rect);

        painter.image(
            tex.id(),
            rect,
            Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
            Color32::WHITE,
        );

        let to_px = |s: &ServerState, x: f32, y: f32| -> Option<Pos2> {
            s.world_to_map_px(x, y).map(|(px, py)| Pos2::new(rect.left() + px * scale, rect.top() + py * scale))
        };

        let mut tooltips: Vec<(Pos2, String)> = Vec::new();

        if self.map_layers.monuments {
            for (token, x, y) in &map.monuments {
                if let Some(p) = to_px(&guard, *x, *y) {
                    let color = match items::monument_kind(token) {
                        items::MonumentKind::Town => Color32::from_rgb(255, 200, 90),
                        items::MonumentKind::Industrial => Color32::from_rgb(180, 180, 190),
                        items::MonumentKind::Military => Color32::from_rgb(255, 90, 90),
                        items::MonumentKind::Rad => Color32::from_rgb(140, 255, 120),
                        items::MonumentKind::Other => Color32::from_rgb(200, 160, 255),
                    };
                    painter.circle_filled(p, 3.0, color);
                    tooltips.push((p, items::monument_name(token).to_string()));
                }
            }
        }

        for m in &guard.markers {
            let t = m.r#type;
            let layer_on = match t {
                t if t == proto::AppMarkerType::Player as i32 => self.map_layers.players,
                t if t == proto::AppMarkerType::VendingMachine as i32 => self.map_layers.vending,
                t if t == proto::AppMarkerType::CargoShip as i32
                    || t == proto::AppMarkerType::PatrolHelicopter as i32
                    || t == proto::AppMarkerType::Ch47 as i32
                    || t == proto::AppMarkerType::Crate as i32 => self.map_layers.vehicles,
                t if t == proto::AppMarkerType::Explosion as i32 => self.map_layers.explosions,
                _ => false,
            };
            if !layer_on {
                continue;
            }
            let Some(p) = to_px(&guard, m.x, m.y) else { continue };
            let color = match t {
                t if t == proto::AppMarkerType::Player as i32 => Color32::from_rgb(90, 170, 255),
                t if t == proto::AppMarkerType::Explosion as i32 => Color32::from_rgb(255, 60, 60),
                t if t == proto::AppMarkerType::CargoShip as i32 => Color32::from_rgb(90, 220, 220),
                t if t == proto::AppMarkerType::PatrolHelicopter as i32 => Color32::from_rgb(255, 160, 60),
                t if t == proto::AppMarkerType::Ch47 as i32 => Color32::from_rgb(220, 120, 255),
                t if t == proto::AppMarkerType::VendingMachine as i32 => Color32::from_rgb(120, 230, 120),
                _ => Color32::GRAY,
            };
            painter.circle_filled(p, 4.0, color);
            if t == proto::AppMarkerType::Explosion as i32 {
                painter.circle_stroke(p, 9.0, (2.0, color));
            }
            let mut label = marker_label(t).to_string();
            if let Some(n) = &m.name {
                label = format!("{label}: {n}");
            }
            tooltips.push((p, label));
        }

        if self.map_layers.team {
            if let Some(team) = &guard.team {
                for mem in &team.members {
                    let Some(p) = to_px(&guard, mem.x, mem.y) else { continue };
                    let c = if mem.is_alive { Color32::from_rgb(120, 255, 120) } else { Color32::from_rgb(150, 150, 150) };
                    painter.circle_filled(p, 5.0, c);
                    painter.text(
                        p + Vec2::new(0.0, -9.0),
                        Align2::CENTER_BOTTOM,
                        &mem.name,
                        FontId::proportional(11.0),
                        c,
                    );
                }
            }
        }

        if self.map_layers.heat {
            for m in &guard.markers {
                if m.r#type == proto::AppMarkerType::VendingMachine as i32
                    || m.r#type == proto::AppMarkerType::Player as i32
                {
                    if let Some(p) = to_px(&guard, m.x, m.y) {
                        painter.circle_filled(p, 18.0, Color32::from_rgba_unmultiplied(255, 80, 30, 40));
                    }
                }
            }
        }

        if ui.ui_contains_pointer() && !tooltips.is_empty() {
            if let Some(hover) = ui.input(|i| i.pointer.hover_pos()) {
                let best = tooltips
                    .iter()
                    .min_by_key(|(p, _)| (p.x - hover.x).hypot(p.y - hover.y) as i64);
                if let Some((p, label)) = best {
                    if (p.x - hover.x).hypot(p.y - hover.y) < 12.0 {
                        painter.text(
                            *p + Vec2::new(0.0, -14.0),
                            Align2::CENTER_BOTTOM,
                            label,
                            FontId::proportional(12.0),
                            Color32::WHITE,
                        );
                    }
                }
            }
        }
    }

    // ---------- team / tracker ----------

    fn show_team(&mut self, ui: &mut egui::Ui) {
        ui.heading("Team & Tracker");
        ui.separator();
        let now = chrono::Local::now();
        let Some(state) = self.state() else { return };
        let guard = state.read().unwrap();
        if let Some(team) = &guard.team {
            egui::Grid::new("team_grid").striped(true).show(ui, |ui| {
                ui.strong("Name");
                ui.strong("Status");
                ui.strong("Steam");
                ui.end_row();
                for m in &team.members {
                    let status = if !m.is_online {
                        "offline"
                    } else if m.is_alive {
                        "online"
                    } else {
                        "dead"
                    };
                    let c = match status {
                        "online" => Color32::from_rgb(120, 255, 120),
                        "dead" => Color32::from_rgb(255, 90, 90),
                        _ => Color32::GRAY,
                    };
                    ui.label(&m.name);
                    ui.label(RichText::new(status).color(c));
                    ui.hyperlink_to("profile", Tracker::steam_profile_url(m.steam_id));
                    ui.end_row();

                    let srv = self.manager.servers.get(self.server_idx).map(|h| h.name().to_string()).unwrap_or_default();
                    let _ = self.tracker.update_player(m.steam_id, &m.name, &srv, m.is_online, m.is_alive, now);
                }
            });
        } else {
            ui.label("No team info yet");
        }
        drop(guard);

        ui.add_space(12.0);
        ui.horizontal(|ui| {
            ui.heading("Tracked players");
            ui.add(egui::TextEdit::singleline(&mut self.tracker_query).desired_width(180.0).hint_text("🔍 search"));
            egui::ComboBox::from_id_salt("tracker_sort")
                .selected_text(if self.tracker_sort_by_last_seen { "by last seen" } else { "by steam id" })
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.tracker_sort_by_last_seen, false, "by steam id");
                    ui.selectable_value(&mut self.tracker_sort_by_last_seen, true, "by last seen");
                });
        });
        ui.separator();
        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("tracker_grid").striped(true).show(ui, |ui| {
                ui.strong("Name");
                ui.strong("Server");
                ui.strong("Last seen");
                ui.strong("Deaths");
                ui.strong("Steam");
                ui.end_row();
                let ids = if self.tracker_query.trim().is_empty() {
                    if self.tracker_sort_by_last_seen {
                        self.tracker.sorted_by_last_seen()
                    } else {
                        let mut v: Vec<u64> = self.tracker.players.keys().copied().collect();
                        v.sort_unstable();
                        v
                    }
                } else {
                    self.tracker.search(&self.tracker_query)
                };
                for id in ids {
                    if let Some(r) = self.tracker.players.get(&id) {
                        ui.label(r.names.last().cloned().unwrap_or_else(|| id.to_string()));
                        ui.label(r.last_server.clone().unwrap_or_default());
                        ui.label(r.last_seen.map(|d| d.format("%m-%d %H:%M").to_string()).unwrap_or_default());
                        ui.label(r.death_count.to_string());
                        ui.hyperlink_to("profile", Tracker::steam_profile_url(id));
                        ui.end_row();
                    }
                }
            });
        });
        let _ = self.tracker.save(&self.tracker_path);
    }

    // ---------- chat ----------

    fn show_chat(&mut self, ui: &mut egui::Ui) {
        ui.heading("💬 Командный чат Rust+");
        ui.add_space(8.0);
        let Some(state) = self.state() else {
            ui.label(RichText::new("Нет подключения к серверу — чат недоступен.").weak());
            return;
        };
        let guard = state.read().unwrap();
        let mut send_clicked = false;
        let mut refresh_clicked = false;
        Self::card(&self.theme, ui, |ui| {
            // Чат-бокс на самом тёмном фоне, как в старом PRO.
            let chat_bg = match self.theme.name.as_str() {
                "Light" => Color32::from_rgb(245, 243, 238),
                _ => Color32::from_rgb(15, 17, 21), // #0f1115
            };
            egui::Frame::new()
                .fill(chat_bg)
                .corner_radius(6.0)
                .inner_margin(10.0)
                .stroke(egui::Stroke::new(1.0, self.theme.card_stroke()))
                .show(ui, |ui| {
                    if guard.chat.is_empty() {
                        ui.set_min_height(220.0);
                        ui.label(RichText::new("Сообщений пока нет (или сервер не подключён).").weak());
                    } else {
                        egui::ScrollArea::vertical()
                            .stick_to_bottom(true)
                            .max_height(320.0)
                            .show(ui, |ui| {
                                for m in &guard.chat {
                                    let time = chrono::DateTime::from_timestamp(m.time as i64, 0)
                                        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
                                        .unwrap_or_default();
                                    ui.label(
                                        RichText::new(format!("[{time}] {}", m.name))
                                            .strong()
                                            .color(Color32::from_rgb(255, 190, 120)),
                                    );
                                    ui.label(&m.message);
                                    ui.add_space(2.0);
                                }
                            });
                    }
                });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let width = ui.available_width() - 190.0;
                ui.add_sized([width, 28.0], egui::TextEdit::singleline(&mut self.chat_draft).hint_text("Написать сообщение в тимчат…"));
                send_clicked = Self::accent_button(ui, "Отправить", self.theme.accent()).clicked();
                refresh_clicked = ui.button("Обновить").clicked();
            });
        });
        if send_clicked {
            let msg = self.chat_draft.trim().to_string();
            if !msg.is_empty() {
                self.chat_draft.clear();
                if let Some(h) = self.manager.servers.get(self.server_idx) {
                    h.send(Command::SendTeamMessage(msg));
                }
            }
        }
        if refresh_clicked {
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::RefreshTeam);
            }
        }
    }

    // ---------- devices ----------

    fn show_devices(&mut self, ui: &mut egui::Ui) {
        ui.heading("⚡ Умная электрика (Smart Switches)");
        ui.add_space(8.0);
        let Some(state) = self.state() else {
            ui.label(RichText::new("Нет подключения к серверу — устройства недоступны.").weak());
            return;
        };
        let mut guard = state.write().unwrap();
        let w = ((ui.available_width() - 16.0) / 2.0).max(300.0);
        let mut new_id: Option<u32> = None;
        let mut to_remove: Option<u32> = None;
        let mut cmds: Vec<(u32, bool)> = Vec::new();
        ui.horizontal(|ui| {
            // ---------- левая карточка: добавление ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.set_min_height(150.0);
                ui.label(RichText::new("Добавить переключатель").strong().size(15.0));
                ui.add_space(8.0);
                ui.label(RichText::new("Название (Например: Турели периметра)").weak());
                ui.add(egui::TextEdit::singleline(&mut self.device_name).desired_width(f32::INFINITY));
                ui.add_space(4.0);
                ui.label(RichText::new("Entity ID устройства (из игры)").weak());
                ui.add(
                    egui::TextEdit::singleline(&mut self.entity_input)
                        .desired_width(f32::INFINITY)
                        .hint_text("12345678"),
                );
                ui.add_space(8.0);
                if Self::accent_button(ui, "Добавить устройство", self.theme.accent()).clicked() {
                    if let Ok(id) = self.entity_input.trim().parse::<u32>() {
                        new_id = Some(id);
                    }
                }
            });
            ui.add_space(16.0);
            // ---------- правая карточка: управление ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.set_min_height(150.0);
                ui.label(RichText::new("Управление устройствами").strong().size(15.0));
                ui.add_space(8.0);
                if guard.entities.is_empty() {
                    ui.label("Нет добавленных устройств.");
                    return;
                }
                egui::ScrollArea::vertical().max_height(340.0).show(ui, |ui| {
                    for e in &mut guard.entities {
                        let label = self
                            .device_names
                            .iter()
                            .find(|(eid, _)| *eid == e.entity_id)
                            .map(|(_, n)| n.clone())
                            .unwrap_or_else(|| format!("#{}", e.entity_id));
                        Self::dark_item(&self.theme, ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(&label).strong());
                                if let Some(mut v) = e.value {
                                    if ui.checkbox(&mut v, "").changed() {
                                        cmds.push((e.entity_id, v));
                                    }
                                }
                                if let Some(exp) = e.has_protection {
                                    ui.label(if exp { "🛡 защищён" } else { "⚠ без защиты" });
                                }
                                if let Some(t) = e.protection_expiry {
                                    let until = chrono::DateTime::from_timestamp(t as i64, 0)
                                        .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                                        .unwrap_or_default();
                                    ui.label(RichText::new(format!("щиток до {until}")).weak());
                                }
                                if ui.small_button("✖").clicked() {
                                    to_remove = Some(e.entity_id);
                                }
                            });
                            if !e.items.is_empty() {
                                ui.indent(e.entity_id, |ui| {
                                    for (item_id, qty) in &e.items {
                                        let name = items::item_name(*item_id).unwrap_or("item");
                                        ui.label(RichText::new(format!("{name} (#{item_id}): ×{qty}")).weak());
                                    }
                                });
                            }
                        });
                    }
                });
            });
        });
        // ---------- применение действий ----------
        if let Some(id) = new_id {
            if !guard.entities.iter().any(|e| e.entity_id == id) {
                let mut e = crate::companion::EntityState::default();
                e.entity_id = id;
                guard.entities.push(e);
            }
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::WatchEntity(id));
            }
            let name = if self.device_name.trim().is_empty() {
                format!("Устройство {id}")
            } else {
                self.device_name.trim().to_string()
            };
            self.device_names.retain(|(eid, _)| *eid != id);
            self.device_names.push((id, name));
            self.save_device_names();
            self.device_name.clear();
            self.entity_input.clear();
        }
        if let Some(id) = to_remove {
            guard.entities.retain(|e| e.entity_id != id);
            self.device_names.retain(|(eid, _)| *eid != id);
            self.save_device_names();
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::UnwatchEntity(id));
            }
        }
        for (id, v) in cmds {
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::SetEntityValue { entity_id: id, value: v });
            }
        }
        // Telegram-клавиатуры (как раньше).
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("📱 TG: главное меню").clicked() {
                if let Some(tx) = &self.bot_reply_tx {
                    tx.send("kbd:Умная электрика".to_string()).ok();
                }
            }
            if ui.button("📱 TG: выключатели").clicked() {
                let entries: Vec<(String, bool)> = guard
                    .entities
                    .iter()
                    .filter(|e| e.type_ == 1)
                    .map(|e| (e.entity_id.to_string(), e.value.unwrap_or(false)))
                    .collect();
                if let Some(tx) = &self.bot_reply_tx {
                    let kb = bot::encode_switch_kb(&entries);
                    tx.send(format!("kbdsw:{kb}")).ok();
                }
            }
        });
    }

    // ---------- events / timers ----------

    fn show_events(&mut self, ui: &mut egui::Ui) {
        ui.heading("Events & timers");
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("Timer:");
            ui.add(egui::TextEdit::singleline(&mut self.timer_name).desired_width(160.0));
            ui.add(egui::TextEdit::singleline(&mut self.timer_minutes).desired_width(50.0));
            ui.label("min");
            if ui.button("Start").clicked() {
                if let Ok(min) = self.timer_minutes.trim().parse::<f64>() {
                    let name = if self.timer_name.trim().is_empty() { "timer".into() } else { self.timer_name.trim().to_string() };
                    self.timers.add_custom(name, min);
                }
            }
        });
        ui.add_space(8.0);
        let now = chrono::Local::now();
        let mut to_remove: Option<String> = None;
        egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
            for t in self.timers.active(now) {
                ui.horizontal(|ui| {
                    let left = t.ends_at.map(|e| e - now);
                    let left_s = match left {
                        Some(l) if l.num_seconds() >= 0 => format!("{}:{:02}", l.num_minutes(), l.num_seconds() % 60),
                        Some(_) => "done".into(),
                        None => "—".into(),
                    };
                    ui.label(format!("{} — {}", t.kind.label(), t.name));
                    ui.strong(left_s);
                    if t.kind != TimerKind::Custom && ui.small_button("✖").clicked() {
                        to_remove = Some(t.id.clone());
                    }
                });
            }
        });
        if let Some(id) = to_remove {
            self.timers.remove(&id);
        }

        ui.add_space(12.0);
        ui.heading("Event log");
        ui.separator();
        egui::ScrollArea::vertical().stick_to_bottom(true).show(ui, |ui| {
            for (t, msg) in self.event_log.iter().rev().take(120) {
                ui.label(format!("[{}] {msg}", t.format("%m-%d %H:%M:%S")));
            }
        });
    }

    // ---------- genetics ----------

    fn show_genetics(&mut self, ui: &mut egui::Ui) {
        ui.heading("🧬 Помощник скрещивания растений");
        ui.add_space(8.0);
        Self::card(&self.theme, ui, |ui| {
            ui.label(RichText::new("Введите гены саженцев (по 6 букв каждый с новой строки)").weak());
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.gene_text)
                    .desired_rows(4)
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace)
                    .hint_text("GGGYYY\nGGYYH\nXGGYYY"),
            );
            ui.add_space(8.0);
            if Self::accent_button(ui, "Рассчитать итоговый ген", self.theme.accent()).clicked() {
                let lines: Vec<String> = self
                    .gene_text
                    .lines()
                    .map(|l| l.trim().to_uppercase())
                    .filter(|l| !l.is_empty())
                    .collect();
                if lines.len() >= 2 {
                    let own = lines[0].clone();
                    let mut nb: [String; 4] = Default::default();
                    for (i, n) in lines.iter().skip(1).take(4).enumerate() {
                        nb[i] = n.clone();
                    }
                    match genetics::cross(&own, [&nb[0], &nb[1], &nb[2], &nb[3]]) {
                        Ok(res) => {
                            self.gene_result = format!("Итог: {res} — {}", genetics::gene_summary(&res))
                        }
                        Err(e) => self.gene_result = format!("Итог: ошибка — {e}"),
                    }
                } else {
                    self.gene_result = "Итог: нужно минимум 2 строки — свой саженец и хотя бы один сосед.".into();
                }
            }
            ui.add_space(8.0);
            let out = if self.gene_result.is_empty() { "Итог: ожидаю ввод…".to_string() } else { self.gene_result.clone() };
            Self::result_box(&self.theme, ui, out);
        });
    }

    // ---------- power calculator ----------

    fn show_power(&mut self, ui: &mut egui::Ui) {
        ui.heading("Power calculator (rW / rWm)");
        ui.label("Порт калькулятора электрики из RustAssist: потребители, источники, батареи.");
        ui.separator();
        egui::Grid::new("power_loads").striped(true).show(ui, |ui| {
            ui.strong("Потребитель");
            ui.strong("rW");
            ui.strong("Кол-во");
            ui.end_row();
            for (name, watts, count) in self.power_loads.iter_mut() {
                ui.label(name.as_str());
                ui.label(format!("{watts}"));
                ui.add(egui::DragValue::new(count).range(0..=100));
                ui.end_row();
            }
        });
        if ui.small_button("+ потребитель").clicked() {
            if let Some((n, w)) = crate::power::consumers()
                .into_iter()
                .find(|(n, _)| !self.power_loads.iter().any(|(name, _, _)| name == n))
            {
                self.power_loads.push((n.to_string(), w, 1));
            }
        }

        ui.add_space(8.0);
        egui::Grid::new("power_sources").show(ui, |ui| {
            ui.strong("Источник");
            ui.strong("Кол-во");
            ui.end_row();
            let sources = crate::power::SOURCES;
            let mut del: Option<usize> = None;
            for (i, (name, count)) in self.power_sources.iter_mut().enumerate() {
                egui::ComboBox::from_id_salt(format!("psrc_{i}"))
                    .selected_text(name.as_str())
                    .show_ui(ui, |ui| {
                        for (s, _, _) in sources {
                            ui.selectable_value(name, s.to_string(), *s);
                        }
                    });
                ui.add(egui::DragValue::new(count).range(0..=20));
                if ui.small_button("✖").clicked() {
                    del = Some(i);
                }
                ui.end_row();
            }
            if let Some(i) = del {
                self.power_sources.remove(i);
            }
        });
        if ui.small_button("+ источник").clicked() {
            self.power_sources.push((crate::power::SOURCES[0].0.to_string(), 1));
        }

        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label("Батарея:");
            let batteries = crate::power::BATTERIES;
            egui::ComboBox::from_id_salt("pbatt")
                .selected_text(batteries[self.power_battery.min(batteries.len() - 1)].0)
                .show_ui(ui, |ui| {
                    for (i, (name, _, _)) in batteries.iter().enumerate() {
                        ui.selectable_value(&mut self.power_battery, i, *name);
                    }
                });
            ui.add(egui::DragValue::new(&mut self.power_count).range(0..=10).suffix(" шт"));
        });

        ui.separator();
        let battery = batteries_name(self.power_battery);
        let loads: Vec<(String, f64, i32)> = self.power_loads.clone();
        let sources = self.power_sources.clone();
        let res = crate::power::calculate(&loads, &sources, battery, self.power_count);
        egui::Grid::new("power_res").show(ui, |ui| {
            ui.label("Потребление:"); ui.label(format!("{:.1} rW", res.consumption)); ui.end_row();
            ui.label("Генерация:"); ui.label(format!("{:.1} rW", res.generation)); ui.end_row();
            ui.label("Излишек:"); ui.label(RichText::new(format!("{:.1} rW", res.surplus)).color(if res.surplus >= 0.0 { Color32::from_rgb(120, 255, 120) } else { Color32::from_rgb(255, 120, 120) })); ui.end_row();
            ui.label("Ёмкость батарей:"); ui.label(format!("{:.0} rWm", res.capacity)); ui.end_row();
            ui.label("Автономность:"); ui.label(if res.runtime_hours > 0.0 { format!("{:.1} ч", res.runtime_hours) } else { "—".into() }); ui.end_row();
        });
        for w in &res.warnings {
            ui.label(RichText::new(format!("⚠ {w}")).color(Color32::from_rgb(255, 200, 90)));
        }
    }

    // ---------- decay calculator ----------

    fn show_decay(&mut self, ui: &mut egui::Ui) {
        let buildings = crate::knowledge::buildings();
        ui.heading("⏳ Калькулятор гниения построек");
        ui.add_space(8.0);
        let sel = self.decay_sel.min(buildings.len() - 1);
        let label_of = |b: &crate::knowledge::BuildingEntry| -> String {
            if b.decay_hours == 0 {
                format!("{} — макс. {} HP (нет данных)", b.name, b.hp)
            } else {
                format!("{} — макс. {} HP ({} ч)", b.name, b.hp, b.decay_hours)
            }
        };
        let mut result: Option<String> = None;
        Self::card(&self.theme, ui, |ui| {
            ui.label(RichText::new("Материал постройки").weak());
            ui.add_space(2.0);
            egui::ComboBox::from_id_salt("decay_building")
                .selected_text(label_of(&buildings[sel]))
                .width(ui.available_width() - 8.0)
                .show_index(ui, &mut self.decay_sel, buildings.len(), |i| {
                    label_of(&buildings[i])
                });
            ui.add_space(6.0);
            ui.label(RichText::new("Текущее здоровье (HP)").weak());
            ui.add(
                egui::TextEdit::singleline(&mut self.decay_hp_text)
                    .desired_width(f32::INFINITY)
                    .hint_text("250"),
            );
            ui.add_space(8.0);
            if Self::accent_button(ui, "Рассчитать время разрушения", self.theme.accent()).clicked() {
                let b = &buildings[sel];
                if b.decay_hours == 0 {
                    result = Some("Для этой постройки нет данных о распаде.".into());
                } else {
                    match self.decay_hp_text.trim().parse::<f64>() {
                        Ok(hp) if hp > 0.0 => {
                            let hp = hp.min(b.hp as f64);
                            match crate::knowledge::decay_remaining(hp, b.hp as f64, b.decay_hours) {
                                Some(hours) => {
                                    result = Some(format!("До разрушения: ≈ {hours:.1} ч"));
                                }
                                None => result = Some("Не удалось рассчитать — проверьте HP.".into()),
                            }
                        }
                        _ => result = None,
                    }
                }
            }
            ui.add_space(8.0);
            Self::result_box(
                &self.theme,
                ui,
                result.clone().unwrap_or_else(|| "Введите текущее HP постройки…".into()),
            );
        });
    }

    // ---------- recycler ----------

    fn show_recycler(&mut self, ui: &mut egui::Ui) {
        ui.heading("♻ Калькулятор переработчика");
        ui.add_space(8.0);
        let w = ((ui.available_width() - 16.0) / 2.0).max(300.0);
        let mut add_clicked = false;
        let mut clear_clicked = false;
        let mut del: Option<usize> = None;
        ui.horizontal(|ui| {
            // ---------- левая карточка: добавление ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.label(RichText::new("Добавить компоненты").strong().size(15.0));
                ui.add_space(8.0);
                ui.label(RichText::new("Тип переработчика").weak());
                egui::ComboBox::from_id_salt("recycler_type")
                    .selected_text(if self.recycler_safe { "Сейф-зона (80%)" } else { "Обычный монумент (100%)" })
                    .width(ui.available_width() - 8.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.recycler_safe, false, "Обычный монумент (100%)");
                        ui.selectable_value(&mut self.recycler_safe, true, "Сейф-зона (80%)");
                    });
                ui.add_space(4.0);
                ui.label(RichText::new("Компонент").weak());
                egui::ComboBox::from_id_salt("recycler_item2")
                    .selected_text(crate::recycler::RECYCLER_DB[self.recycler_idx].0)
                    .width(ui.available_width() - 8.0)
                    .show_index(
                        ui,
                        &mut self.recycler_idx,
                        crate::recycler::RECYCLER_DB.len(),
                        |i| crate::recycler::RECYCLER_DB[i].0.to_string(),
                    );
                ui.add_space(4.0);
                ui.label(RichText::new("Количество").weak());
                ui.add(egui::DragValue::new(&mut self.recycler_count).range(1..=100_000));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if Self::accent_button(ui, "+ Добавить", self.theme.accent()).clicked() {
                        add_clicked = true;
                    }
                    if ui.button("Очистить").clicked() {
                        clear_clicked = true;
                    }
                });
            });
            ui.add_space(16.0);
            // ---------- правая карточка: список и итог ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.label(RichText::new("Список на переработку").strong().size(15.0));
                ui.add_space(8.0);
                if self.recycler_list.is_empty() {
                    ui.label("Список пуст. Добавьте компоненты слева.");
                } else {
                    for (i, (name, count)) in self.recycler_list.iter().enumerate() {
                        Self::dark_item(&self.theme, ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(*name).strong());
                                ui.label(RichText::new(format!("×{count}")).weak());
                                if ui.small_button("✖").clicked() {
                                    del = Some(i);
                                }
                            });
                        });
                    }
                }
                ui.add_space(4.0);
                // Итоговый выход по всему списку.
                let mut scrap_total: u32 = 0;
                let mut items_total: Vec<(String, u32)> = Vec::new();
                for (name, count) in &self.recycler_list {
                    if let Some(res) = crate::recycler::recycle(name, *count, self.recycler_safe) {
                        scrap_total += res.scrap;
                        for (iname, icount) in res.items {
                            if let Some(e) = items_total.iter_mut().find(|(n, _)| *n == iname) {
                                e.1 += icount;
                            } else {
                                items_total.push((iname, icount));
                            }
                        }
                    }
                }
                let mut out = format!("Итоговый выход ресурсов: {scrap_total} скрапа");
                for (iname, icount) in &items_total {
                    out.push_str(&format!("\n{iname}: {icount}"));
                }
                ui.add_space(4.0);
                Self::result_box(&self.theme, ui, out);
            });
        });
        if add_clicked {
            let (item, _) = crate::recycler::RECYCLER_DB[self.recycler_idx];
            self.recycler_list.push((item, self.recycler_count));
        }
        if clear_clicked {
            self.recycler_list.clear();
        }
        if let Some(i) = del {
            self.recycler_list.remove(i);
        }
    }

    // ---------- game tweaks ----------

    /// Путь до client.cfg: ручной путь из настроек твиков или автопоиск.
    fn tweaks_resolve(&mut self) -> Option<std::path::PathBuf> {
        if self.tweaks_cfg_file.is_some() {
            return self.tweaks_cfg_file.clone();
        }
        let manual = self
            .tweaks_cfg
            .rust_dir
            .as_ref()
            .map(|d| std::path::PathBuf::from(d).join("cfg").join("client.cfg"))
            .filter(|p| p.exists());
        let found = manual.or_else(crate::tweaks::find_rust_cfg);
        self.tweaks_cfg_file = found.clone();
        found
    }

    fn show_tweaks(&mut self, ui: &mut egui::Ui) {
        ui.heading("🎮 Игровые твики");
        ui.label("Официальные клиентские настройки Rust (client.cfg): слышнее шаги, лучше видно ночью.");
        ui.label(RichText::new("Важно: закройте Rust, нажмите «💾 Применить», затем запустите игру — настройки читаются при старте. Запущенная игра перезапишет client.cfg при выходе.").color(Color32::from_rgb(255, 200, 90)).size(12.5));
        ui.separator();

        let Some(cfg_path) = self.tweaks_resolve() else {
            ui.label(RichText::new("client.cfg не найден. Укажи папку Rust вручную:").color(Color32::YELLOW));
            ui.horizontal(|ui| {
                let mut dir = self.tweaks_cfg.rust_dir.clone().unwrap_or_default();
                if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(420.0).hint_text(r"D:\SteamLibrary\steamapps\common\Rust")).changed() {
                    self.tweaks_cfg.rust_dir = if dir.trim().is_empty() { None } else { Some(dir.trim().to_string()) };
                    self.tweaks_cfg_file = None;
                    self.tweaks_text = None;
                    let _ = self.tweaks_cfg.save(&self.tweaks_path);
                }
            });
            return;
        };

        if self.tweaks_text.is_none() {
            match std::fs::read_to_string(&cfg_path) {
                Ok(t) => self.tweaks_text = Some(t),
                Err(e) => self.tweaks_status = format!("не удалось прочитать {}: {e}", cfg_path.display()),
            }
        }
        if self.tweaks_text.is_none() {
            ui.label(RichText::new(&self.tweaks_status).color(Color32::from_rgb(255, 120, 120)));
            return;
        }
        // Работаем с локальной копией, чтобы низ панели мог занимать self целиком.
        let mut text_owned = self.tweaks_text.clone().unwrap_or_default();
        let text = &mut text_owned;

        Self::card(&self.theme, ui, |ui| {
            ui.label(RichText::new("🔊 Звук — слышнее шаги").strong().size(15.0));
            ui.add_space(6.0);
            ui.label(RichText::new("Шаги — это игровые звуки: поднимаем их громкость и убираем приглушение за стенами.").weak());
            ui.add_space(4.0);
            for (key, label, hint) in [
                ("audio.game", "Громкость игры (шаги, выстрелы)", "по умолчанию 0.76"),
                ("audio.master", "Общая громкость", "по умолчанию 0.5"),
                ("audio.voices", "Громкость голосов команды", "по умолчанию 1"),
            ] {
                let mut v = crate::tweaks::get_f32(text, key).unwrap_or(1.0);
                ui.horizontal(|ui| {
                    ui.label(label);
                    ui.add(egui::Slider::new(&mut v, 0.0..=2.0).show_value(true));
                });
                ui.label(RichText::new(hint).weak().small());
                *text = crate::tweaks::set_value(text, key, &format!("{v:.2}"));
            }
            ui.add_space(4.0);
            for (key, label) in [
                ("audio.advancedocclusion", "Без приглушения звука за препятствиями (шаги слышнее)"),
                ("audio.roofrain", "Звук дождя по крыше"),
                ("audio.musicvolume_zero", "Выключить музыку в игре"),
            ] {
                let mut on = if key == "audio.musicvolume_zero" {
                    crate::tweaks::get_f32(text, "audio.musicvolume").unwrap_or(1.0) > 0.0
                } else {
                    crate::tweaks::get_bool(text, key)
                };
                if ui.checkbox(&mut on, label).changed() {
                    match key {
                        "audio.musicvolume_zero" => *text = crate::tweaks::set_value(text, "audio.musicvolume", if on { "0" } else { "0.5" }),
                        "audio.advancedocclusion" => *text = crate::tweaks::set_value(text, key, if on { "True" } else { "False" }),
                        _ => *text = crate::tweaks::set_value(text, key, if on { "True" } else { "False" }),
                    }
                }
            }
        });
        ui.add_space(8.0);

        Self::card(&self.theme, ui, |ui| {
            ui.label(RichText::new("🌙 Видимость — лучше видно ночью").strong().size(15.0));
            ui.add_space(6.0);
            ui.label(RichText::new("Отключаем эффекты, которые затемняют картинку: Ambient Occlusion, bloom, виньетку, световые столбы.").weak());
            ui.add_space(4.0);
            for (key, label) in [
                ("effects.ao", "Ambient Occlusion (затемнение углов)"),
                ("effects.bloom", "Bloom (пересветы от источников света)"),
                ("effects.shafts", "Световые столбы (god rays)"),
                ("effects.vignet", "Виньетка (затемнение краёв экрана)"),
                ("effects.lensdirt", "Грязь на объективе"),
                ("effects.motionblur", "Motion blur (смазывание при движении)"),
                ("effects.hurtoverlay", "Красная пелена при ранении"),
                ("graphics.volumetric_clouds", "Объёмные облака"),
            ] {
                let display = if key == "graphics.volumetric_clouds" {
                    crate::tweaks::get_value(text, key).map(|v| v == "1").unwrap_or(false)
                } else {
                    crate::tweaks::get_bool(text, key)
                };
                let mut cur = display;
                if ui.checkbox(&mut cur, format!("{label} — выкл.")).changed() {
                    let newv = !cur;
                    let sval: String = if key == "graphics.volumetric_clouds" {
                        if newv { "1" } else { "0" }.to_string()
                    } else if newv {
                        "True".to_string()
                    } else {
                        "False".to_string()
                    };
                    *text = crate::tweaks::set_value(text, key, &sval);
                }
            }
            ui.add_space(4.0);
            let mut sharpen = crate::tweaks::get_bool(text, "effects.sharpen");
            if ui.checkbox(&mut sharpen, "Резкость (контуры виднее, но картинка жёстче)").changed() {
                *text = crate::tweaks::set_value(text, "effects.sharpen", if sharpen { "True" } else { "False" });
            }
        });
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if self.primary_button(ui, "💾 Применить").clicked() {
                match crate::tweaks::backup_once(&cfg_path).and_then(|_| {
                    std::fs::write(&cfg_path, text.as_str())
                        .map_err(|e| anyhow::anyhow!("write {}: {e}", cfg_path.display()))
                }) {
                    Ok(_) => {
                        self.tweaks_status = format!("сохранено: {}", cfg_path.display());
                        self.log(format!("tweaks: сохранён {}", cfg_path.display()));
                    }
                    Err(e) => self.tweaks_status = format!("ошибка: {e}"),
                }
            }
            if ui.button("↩ Вернуть бэкап").clicked() {
                match crate::tweaks::restore_backup(&cfg_path) {
                    Ok(true) => {
                        self.tweaks_text = std::fs::read_to_string(&cfg_path).ok();
                        self.tweaks_status = "настройки восстановлены из бэкапа".into();
                    }
                    Ok(false) => self.tweaks_status = "бэкап ещё не создавался".into(),
                    Err(e) => self.tweaks_status = format!("ошибка: {e}"),
                }
            }
            if ui.button("🔄 Перечитать").clicked() {
                self.tweaks_text = std::fs::read_to_string(&cfg_path).ok();
            }
            if !self.tweaks_status.is_empty() {
                ui.label(RichText::new(&self.tweaks_status).weak());
            }
        });
        // Копия с правками возвращается в состояние приложения.
        self.tweaks_text = Some(text_owned);
        ui.label(RichText::new(format!("Файл: {}", cfg_path.display())).weak().small());
    }

    // ---------- knowledge ----------

    fn show_knowledge(&mut self, ui: &mut egui::Ui) {
        use crate::knowledge::Confidence;
        ui.heading("📖 Справочник предметов, крафта и рейдов");
        ui.add_space(8.0);

        // Единая таблица: предметы из крафтов, построек и компонентов.
        struct Row {
            name: &'static str,
            category: &'static str,
            info: String,
            where_: String,
        }
        let mut rows: Vec<Row> = Vec::new();
        for c in crate::knowledge::crafts() {
            rows.push(Row {
                name: c.name,
                category: c.category,
                info: if c.extra.is_empty() {
                    format!("Крафт: {}.", c.craft)
                } else {
                    format!("Крафт: {}. {}", c.craft, c.extra)
                },
                where_: c.where_find.to_string(),
            });
        }
        for b in crate::knowledge::buildings() {
            rows.push(Row {
                name: b.name,
                category: "Постройки",
                info: format!("{} HP. Рейд: {}.", b.hp, b.raid),
                where_: if b.decay_hours == 0 {
                    "Гниение: нет данных".into()
                } else {
                    format!("Гниение без шкалы: {} ч", b.decay_hours)
                },
            });
        }
        for c in crate::knowledge::components() {
            let mark = match c.confidence {
                Confidence::Verified => "✓ ",
                Confidence::Approximate => "≈ ",
            };
            rows.push(Row {
                name: c.name,
                category: "Компоненты",
                info: format!("{mark}{}", c.used_for),
                where_: format!("{}. Перераб: {}", c.where_find, c.recycle),
            });
        }

        let mut categories: Vec<&'static str> = Vec::new();
        for r in &rows {
            if !categories.contains(&r.category) {
                categories.push(r.category);
            }
        }

        Self::card(&self.theme, ui, |ui| {
            // Поиск + категория (как в старом PRO).
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new("Поиск по названию или ресурсам").weak());
                    let w = (ui.available_width() - 240.0).max(160.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.kb_search)
                            .desired_width(w)
                            .hint_text("Например: C4, AK-47, стена, скрап…"),
                    );
                });
                ui.vertical(|ui| {
                    ui.label(RichText::new("Категория").weak());
                    egui::ComboBox::from_id_salt("kb_cat")
                        .selected_text(if self.kb_cat == 0 { "Все категории".into() } else { categories.get(self.kb_cat - 1).map(|c| c.to_string()).unwrap_or_default() })
                        .width(200.0)
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.kb_cat, 0, "Все категории");
                            for (i, c) in categories.iter().enumerate() {
                                ui.selectable_value(&mut self.kb_cat, i + 1, *c);
                            }
                        });
                });
            });
            ui.add_space(8.0);

            let q = self.kb_search.trim().to_lowercase();
            let cat = categories.get(self.kb_cat.saturating_sub(1)).copied();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("kb_table")
                    .striped(true)
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        ui.strong("Предмет");
                        ui.strong("Категория");
                        ui.strong("Крафт / Рейд / Характеристики");
                        ui.strong("Где падает / Переработка");
                        ui.end_row();
                        for r in &rows {
                            if let Some(c) = cat {
                                if r.category != c {
                                    continue;
                                }
                            }
                            if !q.is_empty()
                                && !r.name.to_lowercase().contains(&q)
                                && !r.info.to_lowercase().contains(&q)
                                && !r.where_.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            ui.strong(r.name);
                            ui.label(r.category);
                            ui.label(&r.info);
                            ui.label(RichText::new(&r.where_).weak());
                            ui.end_row();
                        }
                    });
            });
        });
    }

    // ---------- enemies ----------

    fn show_enemies(&mut self, ui: &mut egui::Ui) {
        ui.heading("🎯 Трекер игроков (SteamID64 и BattleMetrics)");
        ui.add_space(8.0);
        let w = ((ui.available_width() - 16.0) / 2.0).max(300.0);
        let mut track_clicked = false;
        let mut refresh_clicked = false;
        let mut del: Option<u64> = None;
        ui.horizontal(|ui| {
            // ---------- левая карточка: поиск ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.set_min_height(120.0);
                ui.label(RichText::new("Поиск по SteamID64 или ссылке BattleMetrics").strong().size(15.0));
                ui.add_space(8.0);
                ui.label(RichText::new("Вставьте 17-значный SteamID64 или ссылку / ID с BattleMetrics").weak());
                ui.horizontal(|ui| {
                    let width = (ui.available_width() - 100.0).max(120.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.enemy_input)
                            .desired_width(width)
                            .hint_text("76561199… или //battlemetrics.com"),
                    );
                    track_clicked = Self::accent_button(ui, "Пробить", self.theme.accent()).clicked();
                });
                ui.add_space(4.0);
                ui.label(RichText::new("Игрок добавится в отслеживание справа; статус обновляется раз в минуту.").weak().small());
            });
            ui.add_space(16.0);
            // ---------- правая карточка: список ----------
            Self::card(&self.theme, ui, |ui| {
                ui.set_min_width(w);
                ui.set_min_height(120.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Отслеживаемые игроки (Враги / Соседи)").strong().size(15.0));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        refresh_clicked = ui.button("Обновить статус").clicked();
                    });
                });
                ui.add_space(8.0);
                if self.enemy_tracked.is_empty() {
                    ui.label("Список пуст. Введите SteamID слева и нажмите «Пробить».");
                } else {
                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                        for id in &self.enemy_tracked {
                            Self::dark_item(&self.theme, ui, |ui| {
                                ui.horizontal(|ui| {
                                    match self.enemy_statuses.iter().find(|s| s.steam_id == *id) {
                                        Some(st) => {
                                            let dot = if st.online_state.eq_ignore_ascii_case("online") { "🟢" } else { "🔴" };
                                            ui.label(format!("{dot} {}", st.nickname));
                                            if let Some(sv) = &st.server_name {
                                                ui.label(RichText::new(sv).weak());
                                            }
                                        }
                                        None => {
                                            ui.label(format!("… {id} (проверяю)"));
                                        }
                                    }
                                    if ui.small_button("✖").clicked() {
                                        del = Some(*id);
                                    }
                                });
                            });
                        }
                    });
                }
            });
        });
        if track_clicked {
            match crate::enemies::parse_player_input(&self.enemy_input) {
                Some(id) => {
                    if self.enemy_tracked.contains(&id) {
                        self.log(format!("enemies: {id} уже отслеживается"));
                    } else if let Some(tx) = &self.enemy_tx {
                        self.enemy_tracked.push(id);
                        tx.send(EnemyCmd::Track(id)).ok();
                        self.enemy_input.clear();
                    }
                }
                None => self.log("enemies: не удалось разобрать ввод — нужен 17-значный SteamID64 или ссылка BattleMetrics"),
            }
        }
        if refresh_clicked {
            if let Some(tx) = &self.enemy_tx {
                for id in self.enemy_tracked.clone() {
                    tx.send(EnemyCmd::Track(id)).ok();
                }
            }
        }
        if let Some(id) = del {
            self.enemy_tracked.retain(|&t| t != id);
            self.enemy_statuses.retain(|s| s.steam_id != id);
            if let Some(tx) = &self.enemy_tx {
                tx.send(EnemyCmd::Untrack(id)).ok();
            }
        }
    }

    /// Разбирает сообщения фонового вотчера врагов.
    fn pump_enemies(&mut self) {
        let mut msgs = Vec::new();
        if let Some(rx) = &mut self.enemy_rx {
            while let Ok(m) = rx.try_recv() {
                msgs.push(m);
            }
        }
        for m in msgs {
            match m {
                EnemyMsg::Resolved(st) => {
                    if let Some(old) = self.enemy_statuses.iter_mut().find(|s| s.steam_id == st.steam_id) {
                        *old = st;
                    } else {
                        self.enemy_statuses.push(st);
                    }
                }
                EnemyMsg::Event(ev) => {
                    let (title, text) = match &ev {
                        crate::enemies::EnemyEvent::CameOnline { steam_id, nickname } => {
                            ("враг в сети", format!("Враг {nickname} ({steam_id}) зашёл в сеть"))
                        }
                        crate::enemies::EnemyEvent::ServerChanged { steam_id, nickname, server } => {
                            ("враг сменил сервер", format!("Враг {nickname} ({steam_id}) сменил сервер: {server}"))
                        }
                        crate::enemies::EnemyEvent::WentOffline { steam_id, nickname } => {
                            ("враг оффлайн", format!("Враг {nickname} ({steam_id}) ушёл в оффлайн"))
                        }
                    };
                    self.log(format!("enemies: {title}"));
                    self.alerts
                        .alert(&format!("RustCopilotPro: {title}"), &text);
                }
                EnemyMsg::Failed(id) => {
                    self.log(format!("enemies: не удалось получить данные для {id}"));
                }
            }
        }
    }

    // ---------- camera codes ----------

    fn show_cameras(&mut self, ui: &mut egui::Ui) {
        ui.heading("📷 Коды камер на монументах");
        ui.add_space(8.0);
        // Сетка карточек: монумент + коды с кнопкой «Копировать».
        let w = ((ui.available_width() - 16.0) / 2.0).max(300.0);
        let monuments = crate::knowledge::cctv_codes();
        egui::Grid::new("cctv_grid").spacing([16.0, 16.0]).show(ui, |ui| {
            for (monument, codes) in &monuments {
                Self::card(&self.theme, ui, |ui| {
                    ui.set_min_width(w);
                    ui.label(RichText::new(*monument).strong().size(15.0));
                    ui.add_space(6.0);
                    for code in codes {
                        Self::dark_item(&self.theme, ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new(*code).font(egui::FontId::monospace(13.0)));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("Копировать").clicked() {
                                        ui.ctx().copy_text(code.to_string());
                                    }
                                });
                            });
                        });
                    }
                });
                ui.end_row();
            }
        });

        // Свои камеры (личные заметки, сохраняются в cameras.json).
        ui.add_space(12.0);
        let mut add_clicked = false;
        let mut del: Option<String> = None;
        Self::card(&self.theme, ui, |ui| {
            ui.label(RichText::new("📹 Мои камеры").strong().size(15.0));
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut self.camera_name).desired_width(150.0).hint_text("название"));
                ui.add(egui::TextEdit::singleline(&mut self.camera_code).desired_width(120.0).hint_text("код"));
                add_clicked = ui.button("Добавить").clicked();
            });
            if !self.cameras.entries.is_empty() {
                ui.add_space(6.0);
                for e in &self.cameras.entries {
                    Self::dark_item(&self.theme, ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("📹 {} — {}", e.name, e.code));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button("Копировать").clicked() {
                                    ui.ctx().copy_text(e.code.clone());
                                }
                                if ui.small_button("✖").clicked() {
                                    del = Some(e.id.clone());
                                }
                            });
                        });
                    });
                }
            }
        });
        if add_clicked && !self.camera_name.trim().is_empty() {
            self.cameras.add(self.camera_name.trim(), self.camera_code.trim());
            self.camera_name.clear();
            self.camera_code.clear();
            let _ = self.cameras.save(&self.cameras_path);
        }
        if let Some(id) = del {
            self.cameras.remove(&id);
            let _ = self.cameras.save(&self.cameras_path);
        }
    }

    // ---------- assistant ----------

    fn show_assistant(&mut self, ui: &mut egui::Ui) {
        ui.heading("Assistant");
        ui.label("Free cloud AI (configurable in Settings).");
        ui.separator();
        egui::ScrollArea::vertical().stick_to_bottom(true).max_height(ui.available_height() - 90.0).show(ui, |ui| {
            for m in self.assistant.history() {
                let (who, color) = match m.role.as_str() {
                    "user" => ("You", Color32::from_rgb(255, 190, 120)),
                    "system" => ("System", Color32::GRAY),
                    _ => ("Assistant", Color32::from_rgb(120, 200, 255)),
                };
                ui.label(RichText::new(who).strong().color(color));
                ui.label(&m.content);
                ui.add_space(4.0);
            }
            if self.ai_busy {
                ui.label("...");
            }
        });
        ui.separator();
        if ui.button("Clear").clicked() {
            self.assistant.clear();
        }
        let mut send = false;
        egui::Grid::new("ai_input").show(ui, |ui| {
            let w = ui.available_width() - 80.0;
            ui.add_sized([w, 22.0], egui::TextEdit::singleline(&mut self.ai_input));
            send = ui.button("Ask").clicked();
            ui.end_row();
        });
        if send && !self.ai_busy && !self.ai_input.trim().is_empty() {
            let prompt = self.ai_input.trim().to_string();
            self.ai_input.clear();
            self.ai_busy = true;
            let (tx, rx) = mpsc::channel();
            let mut asst = std::mem::replace(&mut self.assistant, Assistant::new(self.cfg.ai.clone()));
            self.runtime.spawn(async move {
                let res = asst.ask(&prompt).await;
                tx.send(res).ok();
            });
            self.ai_rx = Some(rx);
        }
    }

    // ---------- settings ----------

    fn show_settings(&mut self, ui: &mut egui::Ui) {
        // Предвычисленные статусы и флаги кнопок (замыкания карточек не могут звать методы self).
        let bot_status: (String, Color32) = match (&self.bot_handle, self.bot_handle.as_ref().map(|b| b.is_running())) {
            (Some(h), Some(true)) => (format!("🤖 Бот работает, команд принято: {}", h.commands_received()), Color32::from_rgb(120, 255, 120)),
            (Some(_), _) => ("🤖 Бот остановлен".to_string(), Color32::from_rgb(255, 120, 120)),
            (None, _) => ("🤖 Бот выключен (укажите токен ниже)".to_string(), Color32::GRAY),
        };
        let mut save_clicked = false;
        let mut test_alert = false;
        let mut test_discord = false;

        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                // ---------- левая колонка ----------
                ui.vertical(|ui| {
                    Self::card(&self.theme, ui, |ui| {
                        ui.set_min_width(430.0);
                        ui.label(RichText::new("🖥 Параметры сервера").strong().size(15.0));
                        ui.add_space(8.0);

                        // Как в старом PRO: прямые поля подключения для первого сервера.
                        if self.cfg.servers.is_empty() {
                            self.cfg.servers.push(ServerProfile {
                                id: uuid::Uuid::new_v4().to_string(),
                                name: "Сервер 1".into(),
                                ..Default::default()
                            });
                        }
                        // Порт, SteamID и токен — прямые поля как в старом PRO.
                        {
                            let s = &mut self.cfg.servers[0];
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Порт приложения (app.port)").weak());
                                let mut port = s.port.unwrap_or(28082).to_string();
                                ui.add(egui::TextEdit::singleline(&mut port).desired_width(340.0));
                                if let Ok(v) = port.trim().parse() {
                                    s.port = Some(v);
                                }
                            });
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Ваш SteamID64").weak());
                                let mut sid = s.steam_id.to_string();
                                ui.add(egui::TextEdit::singleline(&mut sid).desired_width(340.0));
                                if let Ok(v) = sid.trim().parse() {
                                    s.steam_id = v;
                                }
                            });
                            ui.vertical(|ui| {
                                ui.label(RichText::new("Player Token (из Rust+)").weak());
                                let mut tok = s.player_token.to_string();
                                ui.add(egui::TextEdit::singleline(&mut tok).desired_width(340.0));
                                if let Ok(v) = tok.trim().parse() {
                                    s.player_token = v;
                                }
                            });
                        }
                        // IP из локального буфера ввода (чтобы поле не очищалось при печати).
                        {
                            let s = &mut self.cfg.servers[0];
                            let mut ip = s.ip.clone().unwrap_or_default();
                            ui.vertical(|ui| {
                                ui.label(RichText::new("IP сервера").weak());
                                ui.add(egui::TextEdit::singleline(&mut ip).desired_width(340.0).hint_text("185.189.255.10"));
                            });
                            s.ip = if ip.trim().is_empty() { None } else { Some(ip.trim().to_string()) };
                        }
                        ui.label(RichText::new("Порт 28082 и токен — из игры: Rust+ → Settings → Server. SteamID64 — ваш профиль Steam.").weak().small());
                        ui.add_space(4.0);

                        // Дополнительные серверы (если добавлены вручную).
                        for (i, s) in self.cfg.servers.iter_mut().enumerate().skip(1) {
                            egui::CollapsingHeader::new(
                                RichText::new(format!("{} {}", if s.enabled { "🟢" } else { "⚪" }, s.name)).strong(),
                            )
                            .id_salt(format!("srv_{i}"))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Название").weak());
                                    ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(340.0));
                                });
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Server ID (relay)").weak());
                                    ui.add(egui::TextEdit::singleline(&mut s.server_id).desired_width(340.0));
                                });
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Player Token (из Rust+)").weak());
                                    let mut tok = s.player_token.to_string();
                                    ui.add(egui::TextEdit::singleline(&mut tok).desired_width(340.0));
                                    if let Ok(v) = tok.trim().parse() {
                                        s.player_token = v;
                                    }
                                });
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("Ваш SteamID64").weak());
                                    let mut sid = s.steam_id.to_string();
                                    ui.add(egui::TextEdit::singleline(&mut sid).desired_width(340.0));
                                    if let Ok(v) = sid.trim().parse() {
                                        s.steam_id = v;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Прямой IP (необязательно)").weak());
                                        let mut ip = s.ip.clone().unwrap_or_default();
                                        ui.add(egui::TextEdit::singleline(&mut ip).desired_width(180.0).hint_text("пусто = relay"));
                                        s.ip = if ip.trim().is_empty() { None } else { Some(ip.trim().to_string()) };
                                    });
                                    ui.vertical(|ui| {
                                        ui.label(RichText::new("Порт приложения (app.port)").weak());
                                        let mut port = s.port.unwrap_or(28082).to_string();
                                        ui.add(egui::TextEdit::singleline(&mut port).desired_width(120.0));
                                        if let Ok(v) = port.trim().parse() {
                                            s.port = Some(v);
                                        }
                                    });
                                });
                                ui.checkbox(&mut s.enabled, "включён");
                                ui.checkbox(&mut s.demo, "🎮 demo (без сети, синтетические данные)");
                            });
                        }
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            if ui.button("+ Ещё сервер").clicked() {
                                self.cfg.servers.push(ServerProfile {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    name: format!("Сервер {}", self.cfg.servers.len() + 1),
                                    ..Default::default()
                                });
                            }
                            if ui.button("🎮 Демо-сервер").clicked() {
                                self.cfg.servers.push(ServerProfile {
                                    id: uuid::Uuid::new_v4().to_string(),
                                    name: format!("Демо {}", self.cfg.servers.len() + 1),
                                    demo: true,
                                    ..Default::default()
                                });
                            }
                        });
                        ui.add_space(10.0);
                        ui.separator();
                        let n = &mut self.cfg.notifications;
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Telegram bot token").weak());
                            ui.add(egui::TextEdit::singleline(&mut n.telegram.bot_token).desired_width(340.0).password(true));
                        });
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Telegram chat id").weak());
                            ui.add(egui::TextEdit::singleline(&mut n.telegram.chat_id).desired_width(340.0));
                        });
                        ui.add_space(6.0);
                        ui.label(RichText::new(&bot_status.0).color(bot_status.1));
                        ui.add_space(8.0);
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Подключиться и сохранить").color(Color32::WHITE).strong())
                                    .fill(self.theme.accent())
                                    .corner_radius(6.0),
                            )
                            .clicked()
                        {
                            save_clicked = true;
                        }
                    });
                });

                // ---------- правая колонка ----------
                ui.vertical(|ui| {
                    Self::card(&self.theme, ui, |ui| {
                        ui.set_min_width(430.0);
                        ui.label(RichText::new("🔔 Уведомления в Discord и Сигнализации").strong().size(15.0));
                        ui.add_space(8.0);
                        let n = &mut self.cfg.notifications;
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Discord Webhook URL").weak());
                            ui.add(egui::TextEdit::singleline(&mut n.discord_webhook).desired_width(340.0).hint_text("https://discord.com..."));
                        });
                        ui.add_space(6.0);
                        ui.checkbox(&mut n.popup_enabled, "Всплывающие окна в приложении");
                        ui.checkbox(&mut n.sound_enabled, "Звук");
                        ui.checkbox(&mut n.on_raid, "Алерт при взрывах (рейды)");
                        ui.checkbox(&mut n.on_alarm, "Алерт от умных сигнализаций");
                        ui.checkbox(&mut n.on_tracker, "Алерт об изменениях трекера");
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            if ui.button("Проверить Discord").clicked() {
                                test_discord = true;
                            }
                            if ui.button("Тест алерта").clicked() {
                                test_alert = true;
                            }
                        });
                        ui.add_space(8.0);
                        // Информационный бокс с оранжевой полосой слева (как в старой версии)
                        let accent = self.theme.accent();
                        let resp = egui::Frame::new()
                            .fill(self.theme.side())
                            .corner_radius(4.0)
                            .inner_margin(8.0)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width() - 8.0);
                                ui.label(RichText::new("Уведомления о рейде и заходе врагов придут в ваш канал Discord.").size(12.5));
                            });
                        ui.painter().rect_filled(
                            Rect::from_min_size(resp.response.rect.left_top(), egui::vec2(3.0, resp.response.rect.height())),
                            2.0,
                            accent,
                        );
                    });

                    ui.add_space(8.0);
                    Self::card(&self.theme, ui, |ui| {
                        ui.set_min_width(430.0);
                        ui.label(RichText::new("🤖 Ассистент (OpenAI-совместимый API)").strong().size(15.0));
                        ui.add_space(8.0);
                        let a = &mut self.cfg.ai;
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Base URL").weak());
                            ui.add(egui::TextEdit::singleline(&mut a.base_url).desired_width(340.0));
                        });
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Модель").weak());
                            ui.add(egui::TextEdit::singleline(&mut a.model).desired_width(340.0));
                        });
                        ui.vertical(|ui| {
                            ui.label(RichText::new("API key (необязательно)").weak());
                            ui.add(egui::TextEdit::singleline(&mut a.api_key).desired_width(340.0).password(true));
                        });
                    });

                    ui.add_space(8.0);
                    Self::card(&self.theme, ui, |ui| {
                        ui.set_min_width(430.0);
                        ui.label(RichText::new("🎨 Интерфейс").strong().size(15.0));
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label("Тема:");
                            egui::ComboBox::from_id_salt("theme_sel")
                                .selected_text(&self.cfg.ui.theme)
                                .show_ui(ui, |ui| {
                                    for t in crate::theme::THEMES {
                                        ui.selectable_value(&mut self.cfg.ui.theme, t.to_string(), *t);
                                    }
                                });
                        });
                        ui.add(egui::Slider::new(&mut self.cfg.ui.font_scale, 0.8..=1.6).text("Масштаб шрифта"));
                    });
                });
            });
        });

        if test_alert {
            self.alerts.alert("RustCopilotPro", "Тестовое уведомление");
        }
        if test_discord {
            self.send_discord_summary();
        }
        if save_clicked {
            self.cfg.save().ok();
            self.theme = Theme::from_cfg(&self.cfg.ui.theme, self.cfg.ui.font_scale);
            self.assistant.set_cfg(self.cfg.ai.clone());
            self.alerts.set_cfg(self.cfg.notifications.clone());
            if let Some(b) = &self.bot_handle {
                b.stop();
            }
            self.bot_handle = None;
            self.bot_cmd_rx = None;
            self.bot_reply_tx = None;
            self.server_idx = 0;
            self.map_textures.clear();
            let profiles = self.cfg.servers.clone();
            self.manager.restart(&profiles);
            self.start_bot();
            self.log("настройки сохранены, подключения перезапущены");
        }
    }
    /// Server summary embed to the configured Discord webhook (old PRO feature).
    fn send_discord_summary(&mut self) {
        let webhook = self.cfg.notifications.discord_webhook.trim().to_string();
        if webhook.is_empty() {
            self.log("discord: webhook не задан");
            return;
        }
        let mut descr = String::new();
        for h in &self.manager.servers {
            let st = h.state.read().unwrap();
            let (online, queue) = st
                .info
                .as_ref()
                .map(|i| (i.players, i.queued_players))
                .unwrap_or((0, 0));
            let time = st
                .time
                .as_ref()
                .map(|t| format!("{:.1}ч", t.time))
                .unwrap_or_else(|| "?".into());
            let mates: Vec<String> = st
                .team
                .as_ref()
                .map(|t| {
                    t.members
                        .iter()
                        .filter(|m| m.is_online)
                        .map(|m| m.name.clone())
                        .collect()
                })
                .unwrap_or_default();
            descr.push_str(&format!(
                "**Сервер:** {}\n**Онлайн:** {} (очередь: {})\n**Игровое время:** {}\n**Тиммейты в сети:** {}\n\n",
                h.name(),
                online,
                queue,
                time,
                if mates.is_empty() { "никого".to_string() } else { mates.join(", ") }
            ));
        }
        let embed = crate::alerts::discord::DiscordEmbed {
            title: "🪄 Сводка по серверу Rust".into(),
            description: descr,
            color: crate::alerts::discord::COLOR_INFO,
        };
        self.log("discord: сводка отправляется");
        self.runtime.spawn(async move {
            if let Err(e) = crate::alerts::discord::send_embed(&webhook, &embed).await {
                tracing::warn!("discord summary failed: {e}");
            }
        });
    }

    // ---------- toasts ----------

    fn draw_toasts(&mut self, ctx: &egui::Context) {
        for t in self.alerts.try_popups() {
            self.toasts.push(t);
        }
        let now = chrono::Local::now();
        let mut i = 0;
        self.toasts.retain(|t| (now - t.time).num_seconds() < 8);
        for t in self.toasts.clone() {
            egui::Window::new(format!("toast_{i}"))
                .anchor(Align2::RIGHT_TOP, [-12.0, 40.0 + i as f32 * 78.0])
                .title_bar(false)
                .resizable(false)
                .collapsible(false)
                .show(ctx, |ui| {
                    ui.set_max_width(300.0);
                    ui.label(RichText::new(&t.title).strong().color(Color32::from_rgb(255, 190, 120)));
                    if !t.body.is_empty() {
                        ui.label(&t.body);
                    }
                });
            i += 1;
        }
    }
}
