//! Alert fan-out: local popup toasts, sound, Telegram and Discord notifications.

pub mod discord;
pub mod rules;
pub mod sound;
pub mod telegram;

use crate::config::NotificationsCfg;
use crate::net_policy::{Action, NetPolicy};
use std::sync::Arc;
use tokio::runtime::Handle;

/// A local popup notification.
#[derive(Debug, Clone)]
pub struct Toast {
    pub title: String,
    pub body: String,
    pub time: chrono::DateTime<chrono::Local>,
}

/// Fans out alerts to local popups, sound and the configured remote channels.
///
/// Gating by event kind (`on_raid`, `on_alarm`, `on_tracker`) is the caller's
/// responsibility: [`AlertBus::alert`] always delivers to every enabled channel.
pub struct AlertBus {
    cfg: NotificationsCfg,
    popup_tx: std::sync::mpsc::Sender<Toast>,
    popup_rx: std::sync::mpsc::Receiver<Toast>,
    runtime: Handle,
    /// Remote channels respect the network mode: Safe and Offline Mode stop
    /// Telegram/Discord sends. Local popups and sound keep working.
    policy: Arc<NetPolicy>,
}

impl AlertBus {
    /// Creates a new bus with an internal popup channel.
    pub fn new(cfg: NotificationsCfg, runtime: Handle, policy: Arc<NetPolicy>) -> Self {
        let (popup_tx, popup_rx) = std::sync::mpsc::channel();
        Self {
            cfg,
            popup_tx,
            popup_rx,
            runtime,
            policy,
        }
    }

    /// Replaces the notification configuration (applies to subsequent alerts).
    pub fn set_cfg(&mut self, cfg: NotificationsCfg) {
        self.cfg = cfg;
    }

    /// Non-blocking fan-out of an alert to every enabled channel.
    ///
    /// Popup toasts are queued on an internal channel (drain them with
    /// [`AlertBus::try_popups`]), the sound is played on a background thread
    /// and Telegram/Discord messages are dispatched on the shared tokio
    /// runtime. Failures are logged, never propagated.
    pub fn alert(&self, title: &str, body: &str) {
        if self.cfg.popup_enabled {
            let toast = Toast {
                title: title.to_string(),
                body: body.to_string(),
                time: chrono::Local::now(),
            };
            if let Err(e) = self.popup_tx.send(toast) {
                tracing::warn!("popup channel closed, toast dropped: {e}");
            }
        }

        if self.cfg.sound_enabled {
            // Internally non-blocking: the beep plays on its own thread.
            sound::beep();
        }

        let text = format!("{title}\n{body}");

        if !self.policy.allow(Action::Notifications) {
            tracing::debug!("network policy: remote alert channels are off");
            return;
        }

        let tg = &self.cfg.telegram;
        if !tg.bot_token.is_empty() && !tg.chat_id.is_empty() {
            let (bot_token, chat_id, text) =
                (tg.bot_token.clone(), tg.chat_id.clone(), text.clone());
            self.runtime.spawn(async move {
                if let Err(e) = telegram::send(&bot_token, &chat_id, &text).await {
                    tracing::warn!("telegram notification failed: {e:#}");
                }
            });
        }

        if !self.cfg.discord_webhook.is_empty() {
            let (url, text) = (self.cfg.discord_webhook.clone(), text);
            self.runtime.spawn(async move {
                if let Err(e) = discord::send(&url, &text).await {
                    tracing::warn!("discord notification failed: {e:#}");
                }
            });
        }
    }

    /// Drains all popup toasts queued since the last call.
    pub fn try_popups(&self) -> Vec<Toast> {
        let mut toasts = Vec::new();
        while let Ok(toast) = self.popup_rx.try_recv() {
            toasts.push(toast);
        }
        toasts
    }
}
