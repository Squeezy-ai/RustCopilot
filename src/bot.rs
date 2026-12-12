//! Телеграм-бот управления RustCopilotPro (транспорт).
//!
//! Контракт: `spawn_bot` запускает в фоне долгий опрос (long poll, таймаут 25 с)
//! метода `getUpdates`. Текст каждого сообщения из разрешённого чата
//! (`allowed_chat_id`; пустая строка = разрешить все чаты) пересылается как
//! строка-команда (`/status`, `/time`, `/players`, `/help`) через `cmd_tx`.
//! Обработку команд выполняет координатор приложения — этот модуль только
//! транспорт. Ответы координатор отправляет в канал `reply`, и бот доставляет
//! их через `telegram::send` в разрешённый чат. Бот останавливается вызовом
//! `BotHandle::stop()` или закрытием канала `reply`; при ошибках сети — лог
//! и пауза 5 с.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};
use tokio::runtime::Handle;

use crate::alerts::telegram;

/// Server-side long-poll timeout for `getUpdates`, in seconds.
const POLL_TIMEOUT_SECS: u32 = 25;

/// Pause after a failed poll before retrying.
const ERROR_BACKOFF: Duration = Duration::from_secs(5);

/// Handle to stop the background Telegram bot loop and observe its status.
pub struct BotHandle {
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    commands_received: Arc<AtomicU64>,
}

impl BotHandle {
    /// Asks the bot loop to stop; takes effect on the next iteration.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    /// `true` while the bot loop is still running.
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    /// Number of commands accepted from the allowed chat so far.
    pub fn commands_received(&self) -> u64 {
        self.commands_received.load(Ordering::Relaxed)
    }
}

/// Computes the next `getUpdates` offset: `0` when no update was seen yet,
/// otherwise the last seen `update_id + 1`.
pub fn next_offset(updates_last_id: Option<i64>) -> i64 {
    updates_last_id.map_or(0, |id| id + 1)
}

/// Spawns the Telegram command bot on the given tokio runtime.
///
/// - Long-polls `getUpdates` with a 25 s timeout every iteration.
/// - Drops updates from chats other than `allowed_chat_id` (an empty
///   `allowed_chat_id` allows all chats) while still advancing the offset.
/// - Forwards each accepted message text through `cmd_tx`.
/// - Sends every text received from `reply` back to the allowed chat via
///   [`telegram::send`].
///
/// The loop ends when `BotHandle::stop()` is called or the `reply` channel
/// is closed by the sender.
pub fn spawn_bot(
    bot_token: String,
    allowed_chat_id: String,
    cmd_tx: UnboundedSender<String>,
    reply: UnboundedReceiver<String>,
    runtime: Handle,
) -> BotHandle {
    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = stop.clone();
    let running = Arc::new(AtomicBool::new(true));
    let running_flag = running.clone();
    let commands_received = Arc::new(AtomicU64::new(0));
    let commands_flag = commands_received.clone();

    runtime.spawn(async move {
        let client = reqwest::Client::new();
        let mut offset: i64 = 0;
        let mut reply = reply;

        loop {
            if stop_flag.load(Ordering::Relaxed) {
                tracing::info!("telegram bot stopped by flag");
                break;
            }

            tokio::select! {
                polled = telegram::get_updates(&client, &bot_token, offset, POLL_TIMEOUT_SECS) => {
                    match polled {
                        Ok(updates) => {
                            for update in updates {
                                // Always advance the offset, even for skipped chats.
                                offset = next_offset(Some(update.update_id));
                                if !allowed_chat_id.is_empty() && update.chat_id != allowed_chat_id {
                                    tracing::debug!(
                                        "telegram: ignoring message from chat {}",
                                        update.chat_id
                                    );
                                    continue;
                                }
                                commands_flag.fetch_add(1, Ordering::Relaxed);
                                if cmd_tx.send(update.text).is_err() {
                                    tracing::warn!("command channel closed, telegram bot stopping");
                                    break;
                                }
                            }
                        }
                        Err(e) => {
                            tracing::warn!("telegram poll failed, backing off 5s: {e:#}");
                            tokio::time::sleep(ERROR_BACKOFF).await;
                        }
                    }
                }
                reply_text = reply.recv() => {
                    let Some(reply_text) = reply_text else {
                        tracing::info!("telegram bot stopped: reply channel closed");
                        break;
                    };
                    if allowed_chat_id.is_empty() {
                        tracing::warn!("telegram bot has no allowed chat configured, dropping reply");
                        continue;
                    }
                    if let Err(e) = telegram::send(&bot_token, &allowed_chat_id, &reply_text).await {
                        tracing::warn!("failed to send telegram reply: {e:#}");
                    }
                }
            }
        }

        running_flag.store(false, Ordering::Relaxed);
    });

    BotHandle {
        stop,
        running,
        commands_received,
    }
}

#[cfg(test)]
mod tests {
    use super::next_offset;

    #[test]
    fn next_offset_is_zero_without_updates() {
        assert_eq!(next_offset(None), 0);
    }

    #[test]
    fn next_offset_is_last_id_plus_one() {
        assert_eq!(next_offset(Some(41)), 42);
        assert_eq!(next_offset(Some(0)), 1);
        assert_eq!(next_offset(Some(-1)), 0);
    }
}
