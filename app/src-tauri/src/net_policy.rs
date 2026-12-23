//! Network policy: one gate for every outgoing connection of the app.
//!
//! The app has three network modes (`Normal`, `Safe`, `Offline`). Each part of
//! the code that opens a socket or makes an HTTP request asks this module for
//! permission first, so a mode switch affects Rust+, Telegram, Discord, Steam
//! and BattleMetrics in the same, predictable way.
//!
//! The policy does not change the Rust+ protocol and does not protect against
//! Facepunch limits or bans. It only reduces what the app sends on its own.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;

/// How much network activity the app may start by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NetworkMode {
    /// No outgoing connection at all. Local features keep working.
    Offline,
    /// No automatic activity. Manual actions (connect, refresh, bot start) work.
    Safe,
    /// Normal behaviour.
    Normal,
}

impl Default for NetworkMode {
    fn default() -> Self {
        NetworkMode::Normal
    }
}

impl NetworkMode {
    pub fn as_str(self) -> &'static str {
        match self {
            NetworkMode::Offline => "offline",
            NetworkMode::Safe => "safe",
            NetworkMode::Normal => "normal",
        }
    }

    /// Parses a stored value. Unknown text returns `None` so the caller can
    /// fall back to the old `safe_mode` flag instead of failing the config.
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "offline" => Some(NetworkMode::Offline),
            "safe" => Some(NetworkMode::Safe),
            "normal" => Some(NetworkMode::Normal),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            NetworkMode::Offline => "Offline",
            NetworkMode::Safe => "Safe",
            NetworkMode::Normal => "Normal",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            NetworkMode::Offline => {
                "Сеть запрещена полностью: нет соединений с Rust+, Telegram, Discord, Steam и BattleMetrics. Доступны только локальные функции."
            }
            NetworkMode::Safe => {
                "Без автоматических запросов: Rust+ опрашивается только по кнопке, переподключения нет. Telegram-бот запускается вручную, алерты Telegram и Discord остановлены."
            }
            NetworkMode::Normal => {
                "Обычная работа: автоподключение, фоновый опрос Rust+, трекер и уведомления работают по настройкам."
            }
        }
    }
}

/// One kind of outgoing network activity.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Connect on launch and reconnect after a lost connection.
    AutoConnect,
    /// The 15-second Rust+ poll (markers, team, time, entities).
    BackgroundPoll,
    /// `setSubscription` broadcast stream from the Rust+ server.
    Broadcasts,
    /// Manual connect, refresh, chat, entity switch.
    ManualRequest,
    /// The 60-second Steam/BattleMetrics tracker poll.
    TrackerBackground,
    /// Manual tracker refresh or adding a player.
    TrackerManual,
    /// Telegram `getUpdates` long poll of the command bot.
    TelegramBot,
    /// Outgoing Telegram/Discord alert messages.
    Notifications,
    /// BattleMetrics server search.
    ServerLookup,
    /// WebView2 runtime download.
    WebViewInstall,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::AutoConnect => "Автоподключение и переподключение Rust+",
            Action::BackgroundPoll => "Фоновый опрос Rust+ (каждые 15 с)",
            Action::Broadcasts => "Подписка на события Rust+ (чат, устройства)",
            Action::ManualRequest => "Ручные действия Rust+ (кнопки и чат)",
            Action::TrackerBackground => "Фоновый опрос трекера (Steam/BattleMetrics)",
            Action::TrackerManual => "Ручное обновление трекера",
            Action::TelegramBot => "Telegram-бот (опрос команд)",
            Action::Notifications => "Алерты в Telegram и Discord",
            Action::ServerLookup => "Поиск сервера в BattleMetrics",
            Action::WebViewInstall => "Загрузка WebView2",
        }
    }

    fn allowed_in(self, mode: NetworkMode) -> bool {
        match mode {
            NetworkMode::Normal => true,
            NetworkMode::Offline => false,
            NetworkMode::Safe => matches!(
                self,
                Action::ManualRequest
                    | Action::TrackerManual
                    | Action::TelegramBot
                    | Action::ServerLookup
                    | Action::WebViewInstall
            ),
        }
    }
}

/// Shared, thread-safe network policy. Cloned (`Arc`) into every task.
pub struct NetPolicy {
    mode: AtomicU8,
}

impl NetPolicy {
    pub fn new(mode: NetworkMode) -> Arc<Self> {
        Arc::new(Self {
            mode: AtomicU8::new(Self::encode(mode)),
        })
    }

    fn encode(mode: NetworkMode) -> u8 {
        match mode {
            NetworkMode::Offline => 0,
            NetworkMode::Safe => 1,
            NetworkMode::Normal => 2,
        }
    }

    fn decode(code: u8) -> NetworkMode {
        match code {
            0 => NetworkMode::Offline,
            1 => NetworkMode::Safe,
            _ => NetworkMode::Normal,
        }
    }

    pub fn mode(&self) -> NetworkMode {
        Self::decode(self.mode.load(Ordering::Relaxed))
    }

    pub fn set_mode(&self, mode: NetworkMode) {
        self.mode.store(Self::encode(mode), Ordering::Relaxed);
    }

    /// `true` when the app may perform `action` in the current mode.
    pub fn allow(&self, action: Action) -> bool {
        action.allowed_in(self.mode())
    }

    /// Short reason for the UI and logs.
    pub fn reason(&self, action: Action) -> &'static str {
        if self.allow(action) {
            "разрешено"
        } else {
            match self.mode() {
                NetworkMode::Offline => "Offline Mode: сеть запрещена",
                NetworkMode::Safe => "Safe Mode: автоматическое действие остановлено",
                NetworkMode::Normal => "разрешено",
            }
        }
    }

    /// List for the UI: label, allowed and reason for every action.
    pub fn describe(&self) -> Vec<(&'static str, bool, &'static str)> {
        const ACTIONS: [Action; 10] = [
            Action::AutoConnect,
            Action::BackgroundPoll,
            Action::Broadcasts,
            Action::ManualRequest,
            Action::TrackerBackground,
            Action::TrackerManual,
            Action::TelegramBot,
            Action::Notifications,
            Action::ServerLookup,
            Action::WebViewInstall,
        ];
        ACTIONS
            .iter()
            .map(|a| (a.label(), self.allow(*a), self.reason(*a)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, NetPolicy, NetworkMode};

    #[test]
    fn normal_mode_allows_every_action() {
        let policy = NetPolicy::new(NetworkMode::Normal);
        for action in [
            Action::AutoConnect,
            Action::BackgroundPoll,
            Action::Broadcasts,
            Action::ManualRequest,
            Action::TrackerBackground,
            Action::TrackerManual,
            Action::TelegramBot,
            Action::Notifications,
            Action::ServerLookup,
            Action::WebViewInstall,
        ] {
            assert!(policy.allow(action), "{:?} must be allowed in Normal", action);
        }
    }

    #[test]
    fn safe_mode_stops_automatic_activity_but_keeps_manual_actions() {
        let policy = NetPolicy::new(NetworkMode::Safe);
        for blocked in [
            Action::AutoConnect,
            Action::BackgroundPoll,
            Action::Broadcasts,
            Action::TrackerBackground,
            Action::Notifications,
        ] {
            assert!(!policy.allow(blocked), "{:?} must be blocked in Safe", blocked);
        }
        for allowed in [
            Action::ManualRequest,
            Action::TrackerManual,
            Action::TelegramBot,
            Action::ServerLookup,
            Action::WebViewInstall,
        ] {
            assert!(policy.allow(allowed), "{:?} must work in Safe", allowed);
        }
    }

    #[test]
    fn offline_mode_blocks_every_outgoing_action() {
        let policy = NetPolicy::new(NetworkMode::Offline);
        for action in [
            Action::AutoConnect,
            Action::BackgroundPoll,
            Action::Broadcasts,
            Action::ManualRequest,
            Action::TrackerBackground,
            Action::TrackerManual,
            Action::TelegramBot,
            Action::Notifications,
            Action::ServerLookup,
            Action::WebViewInstall,
        ] {
            assert!(!policy.allow(action), "{:?} must be blocked in Offline", action);
        }
    }

    #[test]
    fn switching_mode_changes_the_same_policy_instance() {
        let policy = NetPolicy::new(NetworkMode::Normal);
        assert!(policy.allow(Action::AutoConnect));
        policy.set_mode(NetworkMode::Safe);
        assert!(!policy.allow(Action::AutoConnect));
        policy.set_mode(NetworkMode::Offline);
        assert!(!policy.allow(Action::ManualRequest));
        policy.set_mode(NetworkMode::Normal);
        assert!(policy.allow(Action::ManualRequest));
    }

    #[test]
    fn mode_parsing_is_lenient() {
        assert_eq!(NetworkMode::parse("offline"), Some(NetworkMode::Offline));
        assert_eq!(NetworkMode::parse(" SAFE "), Some(NetworkMode::Safe));
        assert_eq!(NetworkMode::parse("Normal"), Some(NetworkMode::Normal));
        assert_eq!(NetworkMode::parse("unknown"), None);
    }

    #[test]
    fn every_mode_has_a_description_and_full_action_list() {
        for mode in [NetworkMode::Offline, NetworkMode::Safe, NetworkMode::Normal] {
            assert!(!mode.description().is_empty());
            let items = NetPolicy::new(mode).describe();
            assert_eq!(items.len(), 10);
            assert!(items.iter().all(|(label, _, reason)| !label.is_empty() && !reason.is_empty()));
        }
    }
}
