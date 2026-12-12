//! Телеграм-бот управления RustCopilotPro (транспорт).
//!
//! Контракт: `spawn_bot` запускает в фоне долгий опрос (long poll, таймаут 25 с)
//! метода `getUpdates`. Текст каждого сообщения из разрешённого чата
//! (`allowed_chat_id`; пустая строка = разрешить все чаты) пересылается как
//! строка-команда (`/status`, `/time`, `/players`, `/help`) через `cmd_tx`.
//! Нажатия inline-кнопок (callback-запросы, например `sw_on_{id}` /
//! `sw_off_{id}`) идут в тот же канал строкой `data`; `query_id` сразу
//! подтверждается через `answerCallbackQuery` («ВКЛЮЧЕНО»/«ВЫКЛЮЧЕНО» по
//! префиксу data, иначе «Принято»). Обработку команд выполняет координатор
//! приложения — этот модуль только транспорт. Ответы координатор отправляет в
//! канал `reply`, и бот доставляет их в разрешённый чат:
//! - обычный текст — через `telegram::send`;
//! - текст с префиксом `kbd:` — со статичной reply-клавиатурой
//!   `telegram::main_keyboard()` (префикс срезается);
//! - текст с префиксом `kbdsw:` — с inline-клавиатурой умных переключателей
//!   `telegram::switch_keyboard()`; список устройств закодирован в самом
//!   тексте см. [`encode_switch_kb`] / [`decode_switch_kb`].
//! Бот останавливается вызовом `BotHandle::stop()` или закрытием канала
//! `reply`; при ошибках сети — лог и пауза 5 с.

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

/// Toast text shown after a callback button press: «ВКЛЮЧЕНО» / «ВЫКЛЮЧЕНО»
/// for the smart-switch data prefixes, «Принято» for everything else.
pub fn callback_ack_text(data: &str) -> &'static str {
    if data.starts_with("sw_on_") {
        "ВКЛЮЧЕНО"
    } else if data.starts_with("sw_off_") {
        "ВЫКЛЮЧЕНО"
    } else {
        "Принято"
    }
}

/// Encodes smart-switch entries into a `reply`-channel string:
/// `kbdsw:{id};{on};{id};{on};...`, where `on` is `"1"` or `"0"`.
///
/// Device ids must not contain `;` or `:` (they are the payload delimiters);
/// the id doubles as the button label. [`decode_switch_kb`] also accepts the
/// string without the `kbdsw:` prefix.
pub fn encode_switch_kb(entries: &[(String, bool)]) -> String {
    let mut out = String::from("kbdsw:");
    for (i, (id, on)) in entries.iter().enumerate() {
        if i > 0 {
            out.push(';');
        }
        out.push_str(id);
        out.push(';');
        out.push_str(if *on { "1" } else { "0" });
    }
    out
}

/// Decodes a string produced by [`encode_switch_kb`] (with or without the
/// `kbdsw:` prefix) back into `(id, is_on)` pairs; malformed trailing parts
/// and empty ids are skipped.
pub fn decode_switch_kb(s: &str) -> Vec<(String, bool)> {
    let payload = s.strip_prefix("kbdsw:").unwrap_or(s);
    let mut parts = payload.split(';');
    let mut entries = Vec::new();
    while let (Some(id), Some(on)) = (parts.next(), parts.next()) {
        if id.is_empty() {
            continue;
        }
        entries.push((id.to_string(), on == "1"));
    }
    entries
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
                                if let Some(cb) = &update.callback {
                                    // Callback presses go through the same
                                    // command channel as their `data` string
                                    // (e.g. "sw_on_12345"); handling is the
                                    // coordinator's job.
                                    if cmd_tx.send(cb.data.clone()).is_err() {
                                        tracing::warn!("command channel closed, telegram bot stopping");
                                        break;
                                    }
                                    let ack = callback_ack_text(&cb.data);
                                    if let Err(e) = telegram::answer_callback(
                                        &client,
                                        &bot_token,
                                        &cb.query_id,
                                        ack,
                                    )
                                    .await
                                    {
                                        tracing::warn!("answerCallbackQuery failed: {e:#}");
                                    }
                                    continue;
                                }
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
                    let result = if let Some(payload) = reply_text.strip_prefix("kbdsw:") {
                        // Smart-switch inline keyboard, entries decoded from
                        // the payload (see `encode_switch_kb`).
                        let entries = decode_switch_kb(payload);
                        telegram::send_with_markup(
                            &client,
                            &bot_token,
                            &allowed_chat_id,
                            "Умная электрика",
                            &telegram::switch_keyboard(&entries),
                        )
                        .await
                    } else if let Some(rest) = reply_text.strip_prefix("kbd:") {
                        // Static reply keyboard, text after the prefix.
                        telegram::send_with_markup(
                            &client,
                            &bot_token,
                            &allowed_chat_id,
                            rest,
                            &telegram::main_keyboard(),
                        )
                        .await
                    } else {
                        telegram::send(&bot_token, &allowed_chat_id, &reply_text).await
                    };
                    if let Err(e) = result {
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
    use super::{callback_ack_text, decode_switch_kb, encode_switch_kb, next_offset};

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

    #[test]
    fn switch_kb_roundtrip() {
        let entries = vec![
            ("17".to_string(), true),
            ("23".to_string(), false),
            ("authenticator".to_string(), true),
        ];
        let encoded = encode_switch_kb(&entries);
        assert!(encoded.starts_with("kbdsw:"));
        assert_eq!(decode_switch_kb(&encoded), entries);
        // The decoder also accepts the payload without the prefix.
        assert_eq!(decode_switch_kb(&encoded["kbdsw:".len()..]), entries);
    }

    #[test]
    fn switch_kb_empty_and_malformed_payloads() {
        assert!(decode_switch_kb("kbdsw:").is_empty());
        assert!(decode_switch_kb("").is_empty());
        // Odd trailing part and empty ids are skipped.
        assert_eq!(
            decode_switch_kb("kbdsw:7;1;;0;9;0;broken"),
            vec![("7".to_string(), true), ("9".to_string(), false)]
        );
        assert_eq!(
            decode_switch_kb("kbdsw:5;0"),
            vec![("5".to_string(), false)]
        );
    }

    #[test]
    fn callback_ack_texts() {
        assert_eq!(callback_ack_text("sw_on_17"), "ВКЛЮЧЕНО");
        assert_eq!(callback_ack_text("sw_off_17"), "ВЫКЛЮЧЕНО");
        assert_eq!(callback_ack_text("anything_else"), "Принято");
    }
}
