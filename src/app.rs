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

const TABS: &[&str] = &["Map", "Team", "Chat", "Devices", "Events", "Genetics", "Assistant", "Settings"];

fn tracker_event_text(ev: &TrackerEvent) -> String {
    match ev {
        TrackerEvent::CameOnline { name, .. } => format!("{name} came online"),
        TrackerEvent::WentOffline { name, .. } => format!("{name} went offline"),
        TrackerEvent::Died { name, .. } => format!("{name} died"),
    }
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
    gene_own: String,
    gene_neighbors: [String; 4],
    gene_result: String,
    gene_target: char,

    // assistant tab
    ai_input: String,
    ai_busy: bool,
    ai_rx: Option<mpsc::Receiver<anyhow::Result<String>>>,

    // devices tab
    entity_input: String,

    // timers tab
    timer_name: String,
    timer_minutes: String,

    // events log
    event_log: Vec<(chrono::DateTime<chrono::Local>, String)>,

    chat_draft: String,
    tracker_query: String,
    tracker_sort_by_last_seen: bool,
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
            gene_own: "YYYYYY".into(),
            gene_neighbors: ["GHHYYX".into(), "GGHHXX".into(), "YYHHWX".into(), "GGYYWX".into()],
            gene_result: String::new(),
            gene_target: 'Y',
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
            toasts: Vec::new(),
            bot_handle: None,
            bot_cmd_rx: None,
            bot_reply_tx: None,
            deduper: Deduper::new(),
            rate: crate::alerts::rules::RateLimiter::new(),
        };
        app.start_bot();
        app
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

    fn handle_bot_command(&mut self, text: &str) {
        let reply = |s: &mut Self, msg: String| {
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
}

impl eframe::App for RustCopilotApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.theme.apply(&ctx);
        self.pump_events();
        self.pump_bot();
        self.pump_ai();

        self.top_bar(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                for (i, name) in TABS.iter().enumerate() {
                    ui.selectable_value(&mut self.tab, i, *name);
                }
            });
            ui.separator();

            match self.tab {
                0 => self.show_map(ui),
                1 => self.show_team(ui),
                2 => self.show_chat(ui),
                3 => self.show_devices(ui),
                4 => self.show_events(ui),
                5 => self.show_genetics(ui),
                6 => self.show_assistant(ui),
                _ => self.show_settings(ui),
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
                Event::TeamMessage(msg) => {
                    if self.cfg.notifications.popup_enabled {
                        self.toasts.push(Toast {
                            title: format!("team: {}", msg.name),
                            body: msg.message.clone(),
                            time: now,
                        });
                    }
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

    fn top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("top_bar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("RustCopilotPro");
                ui.separator();
                if self.manager.servers.is_empty() {
                    ui.colored_label(Color32::YELLOW, "No servers configured — open Settings");
                } else {
                    let names: Vec<String> = self.manager.servers.iter().map(|h| h.name().to_string()).collect();
                    egui::ComboBox::from_id_salt("server_sel")
                        .selected_text(format!("{}  [{}]", names.get(self.server_idx).map(|s| s.as_str()).unwrap_or("?"), self.server_idx + 1))
                        .show_ui(ui, |ui| {
                            for (i, n) in names.iter().enumerate() {
                                ui.selectable_value(&mut self.server_idx, i, format!("{n}  [{}]", i + 1));
                            }
                        });
                    let connected = self.with_state(|s| s.connected).unwrap_or(false);
                    let dot = if connected { Color32::from_rgb(80, 220, 100) } else { Color32::from_rgb(220, 80, 80) };
                    ui.label(RichText::new("●").color(dot));
                    if let Some(err) = self.with_state(|s| s.last_error.clone()).flatten() {
                        ui.label(RichText::new(err).small().color(Color32::from_rgb(220, 120, 120)));
                    }
                    // game time + wipe
                    if let Some((t, wipe)) = self.with_state(|s| s.time.as_ref().map(|t| (t.time, s.info.as_ref().and_then(|i| Some(i.wipe_time))))).flatten() {
                        ui.separator();
                        let h = t as u32;
                        let mnt = ((t - h as f32) * 60.0) as u32;
                        ui.label(format!("⏰ {h:02}:{mnt:02}"));
                        if let Some(w) = wipe {
                            let days = (chrono::Local::now().timestamp() - w as i64) / 86_400;
                            ui.label(format!("wipe: {days}d ago"));
                        }
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("↻").clicked() {
                        if let Some(h) = self.manager.servers.get(self.server_idx) {
                            h.send(Command::RefreshMarkers);
                            h.send(Command::RefreshTeam);
                        }
                    }
                });
            });
        });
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
        ui.heading("Team chat");
        ui.separator();
        let Some(state) = self.state() else { return };
        let guard = state.read().unwrap();
        egui::ScrollArea::vertical()
            .stick_to_bottom(true)
            .max_height(ui.available_height() - 60.0)
            .show(ui, |ui| {
                for m in &guard.chat {
                    let time = chrono::DateTime::from_timestamp(m.time as i64, 0)
                        .map(|d| d.with_timezone(&chrono::Local).format("%H:%M").to_string())
                        .unwrap_or_default();
                    ui.label(RichText::new(format!("[{time}] {}", m.name)).strong().color(Color32::from_rgb(255, 190, 120)));
                    ui.label(&m.message);
                    ui.add_space(2.0);
                }
            });
        ui.separator();
        let mut send_clicked = false;
        egui::Grid::new("chat_input").show(ui, |ui| {
            let width = ui.available_width() - 80.0;
            ui.add_sized([width, 22.0], egui::TextEdit::singleline(&mut self.chat_draft));
            send_clicked = ui.button("Send").clicked();
            ui.end_row();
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
    }

    // ---------- devices ----------

    fn show_devices(&mut self, ui: &mut egui::Ui) {
        ui.heading("Smart devices (electricity)");
        ui.separator();
        let Some(state) = self.state() else { return };
        let mut guard = state.write().unwrap();
        ui.horizontal(|ui| {
            ui.label("Entity ID:");
            ui.add(egui::TextEdit::singleline(&mut self.entity_input).desired_width(140.0));
            if ui.button("Watch").clicked() {
                if let Ok(id) = self.entity_input.trim().parse::<u32>() {
                    if let Some(h) = self.manager.servers.get(self.server_idx) {
                        h.send(Command::WatchEntity(id));
                        if !guard.entities.iter().any(|e| e.entity_id == id) {
                            let mut e = crate::companion::EntityState::default();
                            e.entity_id = id;
                            guard.entities.push(e);
                        }
                    }
                }
            }
        });
        ui.separator();

        let mut to_remove: Option<u32> = None;
        let mut cmds: Vec<(u32, bool)> = Vec::new();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for e in &mut guard.entities {
                ui.horizontal(|ui| {
                    ui.label(format!("#{}", e.entity_id));
                    if let Some(mut v) = e.value {
                        if ui.checkbox(&mut v, "on").changed() {
                            cmds.push((e.entity_id, v));
                        }
                    }
                    if let Some(exp) = e.has_protection {
                        ui.label(if exp { "🛡 protected" } else { "⚠ no protection" });
                    }
                    if let Some(t) = e.protection_expiry {
                        let until = chrono::DateTime::from_timestamp(t as i64, 0)
                            .map(|d| d.with_timezone(&chrono::Local).format("%m-%d %H:%M").to_string())
                            .unwrap_or_default();
                        ui.label(format!("cabinet until {until}"));
                    }
                    if ui.small_button("✖").clicked() {
                        to_remove = Some(e.entity_id);
                    }
                });
                if !e.items.is_empty() {
                    ui.indent(e.entity_id, |ui| {
                        for (item_id, qty) in &e.items {
                            let name = items::item_name(*item_id).unwrap_or("item");
                            ui.label(format!("{name} (#{item_id}): ×{qty}"));
                        }
                    });
                }
                ui.separator();
            }
        });
        if let Some(id) = to_remove {
            guard.entities.retain(|e| e.entity_id != id);
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::UnwatchEntity(id));
            }
        }
        for (id, v) in cmds {
            if let Some(h) = self.manager.servers.get(self.server_idx) {
                h.send(Command::SetEntityValue { entity_id: id, value: v });
            }
        }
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
        ui.heading("Genetics calculator");
        ui.label("Genes: Y (yield), G (growth), H (hardiness), X (empty), W (water). Six per plant.");
        ui.separator();

        let parse = |s: &mut String| -> Option<String> { Some(s.to_uppercase()) };
        ui.horizontal(|ui| {
            ui.label("Plant:");
            ui.add(egui::TextEdit::singleline(&mut self.gene_own).desired_width(90.0).font(egui::TextStyle::Monospace));
        });
        for (i, n) in self.gene_neighbors.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                ui.label(format!("Neighbor {}:", i + 1));
                ui.add(egui::TextEdit::singleline(n).desired_width(90.0).font(egui::TextStyle::Monospace));
            });
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui.button("Crossbreed").clicked() {
                let own = parse(&mut self.gene_own).unwrap_or_default();
                let mut nb: [String; 4] = Default::default();
                for (i, n) in self.gene_neighbors.iter_mut().enumerate() {
                    nb[i] = parse(n).unwrap_or_default();
                }
                match genetics::cross(&own, [&nb[0], &nb[1], &nb[2], &nb[3]]) {
                    Ok(res) => self.gene_result = format!("{}  —  {}", res, genetics::gene_summary(&res)),
                    Err(e) => self.gene_result = format!("error: {e}"),
                }
            }
            ui.label("target:");
            for c in ['Y', 'G', 'H', 'W'] {
                ui.selectable_value(&mut self.gene_target, c, c.to_string());
            }
            if ui.button("Best parent").clicked() {
                let own = parse(&mut self.gene_own).unwrap_or_default();
                let mut nb: [String; 4] = Default::default();
                for (i, n) in self.gene_neighbors.iter_mut().enumerate() {
                    nb[i] = parse(n).unwrap_or_default();
                }
                match genetics::best_parent(&own, [&nb[0], &nb[1], &nb[2], &nb[3]], self.gene_target) {
                    Some(p) => self.gene_result = format!("place {p}  →  {} {}s", genetics::cross(&own, [&p, &nb[1], &nb[2], &nb[3]]).map(|r| r.chars().filter(|c| *c == self.gene_target).count()).unwrap_or(0), self.gene_target),
                    None => self.gene_result = "no valid parent found (check inputs)".into(),
                }
            }
        });
        ui.add_space(8.0);
        if !self.gene_result.is_empty() {
            ui.label(RichText::new(&self.gene_result).monospace().size(16.0));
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
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.heading("Servers (Rust+ pairing)");
            ui.separator();
            let mut removed: Option<usize> = None;
            for (i, s) in self.cfg.servers.iter_mut().enumerate() {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut s.enabled, "");
                        ui.add(egui::TextEdit::singleline(&mut s.name).desired_width(140.0));
                        if ui.small_button("✖").clicked() {
                            removed = Some(i);
                        }
                    });
                    egui::Grid::new(format!("srv_{i}")).show(ui, |ui| {
                        ui.label("Server ID");
                        ui.add(egui::TextEdit::singleline(&mut s.server_id).desired_width(260.0));
                        ui.end_row();
                        ui.label("Player token");
                        let mut tok = s.player_token.to_string();
                        ui.add(egui::TextEdit::singleline(&mut tok).desired_width(260.0));
                        if let Ok(v) = tok.trim().parse() {
                            s.player_token = v;
                        }
                        ui.end_row();
                        ui.label("SteamID64");
                        let mut sid = s.steam_id.to_string();
                        ui.add(egui::TextEdit::singleline(&mut sid).desired_width(260.0));
                        if let Ok(v) = sid.trim().parse() {
                            s.steam_id = v;
                        }
                        ui.end_row();
                    });
                });
            }
            if let Some(i) = removed {
                self.cfg.servers.remove(i);
            }
            if ui.button("+ Add server").clicked() {
                self.cfg.servers.push(ServerProfile {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: format!("Server {}", self.cfg.servers.len() + 1),
                    ..Default::default()
                });
            }

            ui.add_space(16.0);
            ui.heading("Notifications");
            ui.separator();
            ui.horizontal(|ui| {
                match (&self.bot_handle, self.bot_handle.as_ref().map(|b| b.is_running())) {
                    (Some(h), Some(true)) => {
                        ui.label(RichText::new(format!("🤖 Telegram bot: running, {} commands", h.commands_received())).color(Color32::from_rgb(120, 255, 120)));
                    }
                    (Some(_), _) => {
                        ui.label(RichText::new("🤖 Telegram bot: stopped").color(Color32::from_rgb(255, 120, 120)));
                    }
                    (None, _) => {
                        ui.label(RichText::new("🤖 Telegram bot: off (set bot token below)").color(Color32::GRAY));
                    }
                }
            });
            let n = &mut self.cfg.notifications;
            ui.checkbox(&mut n.popup_enabled, "Popups in app");
            ui.checkbox(&mut n.sound_enabled, "Sound");
            ui.checkbox(&mut n.on_raid, "Alert on explosions (raids)");
            ui.checkbox(&mut n.on_alarm, "Alert on smart alarms");
            ui.checkbox(&mut n.on_tracker, "Alert on tracker changes");
            ui.horizontal(|ui| {
                ui.label("Telegram bot token:");
                ui.add(egui::TextEdit::singleline(&mut n.telegram.bot_token).desired_width(280.0));
            });
            ui.horizontal(|ui| {
                ui.label("Telegram chat id:");
                ui.add(egui::TextEdit::singleline(&mut n.telegram.chat_id).desired_width(280.0));
            });
            ui.horizontal(|ui| {
                ui.label("Discord webhook:");
                ui.add(egui::TextEdit::singleline(&mut n.discord_webhook).desired_width(280.0));
            });

            ui.add_space(16.0);
            ui.heading("Assistant (OpenAI-compatible API)");
            ui.separator();
            let a = &mut self.cfg.ai;
            ui.horizontal(|ui| {
                ui.label("Base URL:");
                ui.add(egui::TextEdit::singleline(&mut a.base_url).desired_width(280.0));
            });
            ui.horizontal(|ui| {
                ui.label("Model:");
                ui.add(egui::TextEdit::singleline(&mut a.model).desired_width(280.0));
            });
            ui.horizontal(|ui| {
                ui.label("API key (optional):");
                ui.add(egui::TextEdit::singleline(&mut a.api_key).desired_width(280.0));
            });

            ui.add_space(16.0);
            ui.heading("Interface");
            ui.separator();
            egui::ComboBox::from_id_salt("theme_sel")
                .selected_text(&self.cfg.ui.theme)
                .show_ui(ui, |ui| {
                    for t in crate::theme::THEMES {
                        ui.selectable_value(&mut self.cfg.ui.theme, t.to_string(), *t);
                    }
                });
            ui.add(egui::Slider::new(&mut self.cfg.ui.font_scale, 0.8..=1.6).text("Font scale"));

            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if ui.button("Save & reconnect").clicked() {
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
                    self.log("settings saved, connections restarted");
                }
                if ui.button("Test alert").clicked() {
                    self.alerts.alert("RustCopilotPro", "Test notification");
                }
            });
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
