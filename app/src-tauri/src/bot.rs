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
//!
//! Проактивные уведомления (рейды, враги, алармы) координатор отправляет в
//! тот же канал `reply` через [`push_message`] или [`BotNotifier`] (обёртка
//! над `push_message`): префикс `tgnotify:` — текст уходит с
//! `parse_mode: HTML` ([`telegram::send_html`]); заголовок и тело перед этим
//! экранируются функцией [`escape_html`] (см. [`format_notification`]).
//! `/start` и `/help` перехватываются самим ботом (транспорт не требует
//! состояния приложения) и отвечают приветствием/справкой; остальные тексты
//! (включая кнопки reply-клавиатуры «Онлайн и Время», «Команда», «Умная
//! электрика», «Враги онлайн», «Коды камер») пересылаются координатору как
//! есть.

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

/// Proactive notification: sends `text` into the bot's `reply` channel as a
/// plain message (delivered to the allowed chat via [`telegram::send`]).
///
/// Returns `false` if the bot loop is gone (channel closed) — the caller can
/// treat that as "not delivered". For titled notifications (рейды, враги,
/// алармы) prefer [`BotNotifier::send`], which adds bold formatting.
pub fn push_message(reply_tx: &UnboundedSender<String>, text: &str) -> bool {
    reply_tx.send(text.to_string()).is_ok()
}

/// Escapes `s` for Telegram's `parse_mode: HTML`: `&`, `<` and `>` become
/// entities; newlines and all other characters pass through untouched.
pub fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Formats a proactive notification as HTML for `parse_mode: HTML`:
/// the title in bold, an empty line, then the body. Both parts are escaped
/// with [`escape_html`], so arbitrary text (player names, ids) is safe.
pub fn format_notification(title: &str, body: &str) -> String {
    format!("<b>{}</b>\n\n{}", escape_html(title), escape_html(body))
}

/// Reply-channel prefix marking a preformatted HTML notification
/// (see [`format_notification`]); the bot strips it and sends the rest
/// with `parse_mode: HTML` via [`telegram::send_html`].
pub const NOTIFY_PREFIX: &str = "tgnotify:";

/// Thin handle for proactive notifications from the coordinator (GUI thread,
/// sync context): queues a formatted message into the bot's `reply` channel;
/// the bot loop performs the actual network send.
///
/// Cheap to clone; `send` never blocks (the channel is unbounded) and returns
/// `false` only when the bot loop is gone.
#[derive(Clone)]
pub struct BotNotifier {
    tx: UnboundedSender<String>,
}

impl BotNotifier {
    /// Wraps the bot's `reply` channel (the same sender the coordinator
    /// already keeps as `bot_reply_tx`).
    pub fn new(tx: UnboundedSender<String>) -> Self {
        Self { tx }
    }

    /// Queues a notification with a bold `title` and `body` (HTML-escaped;
    /// newlines in `body` are preserved). Returns `false` if the bot loop is
    /// gone.
    ///
    /// Rate limiting / deduplication is the caller's job (see
    /// `crate::alerts::rules::RateLimiter` in the coordinator).
    pub fn send(&self, title: &str, body: &str) -> bool {
        push_message(
            &self.tx,
            &format!("{NOTIFY_PREFIX}{}", format_notification(title, body)),
        )
    }
}

/// Greeting sent by the bot itself on `/start` (together with the main
/// reply keyboard). `name` is the sender's display name, may be empty.
pub fn greeting_text(name: &str) -> String {
    let who = if name.trim().is_empty() {
        String::new()
    } else {
        format!(", {}!", name.trim())
    };
    format!(
        "Привет{who} 👋\n\n\
         Я — бот RustCopilotPro: слежу за сервером, уведомляю о рейдах и врагах, \
         управляю умной электрикой.\n\n\
         Команды:\n\
         • /status — статус серверов и онлайн\n\
         • /time — игровое время\n\
         • /players — кто из команды онлайн\n\
         • /help — справка\n\n\
         Кнопки клавиатуры: «Онлайн и Время», «Команда», «Умная электрика», \
         «Враги онлайн», «Коды камер»."
    )
}

/// Help text sent by the bot itself on `/help`.
pub fn help_text() -> String {
    "🤖 Команды бота RustCopilotPro:\n\
     • /status — статус серверов и онлайн\n\
     • /time — игровое время\n\
     • /players — кто из команды онлайн\n\
     • «Онлайн и Время» — время и онлайн одним сообщением\n\
     • «Команда» — состав команды и их статус\n\
     • «Умная электрика» — управление переключателями\n\
     • «Враги онлайн» — статус отслеживаемых врагов\n\
     • «Коды камер» — CCTV-коды монументов\n\n\
     Кнопки ✅ ВКЛ / ВЫКЛ у переключателей управляют устройствами."
        .to_string()
}

/// Normalizes a command text: trims it and drops the `@botname` suffix
/// Telegram appends in group chats (`/start@MyBot` → `/start`).
fn normalize_command(text: &str) -> &str {
    let trimmed = text.trim();
    trimmed.split('@').next().unwrap_or(trimmed)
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
/// - Answers `/start` (greeting + main keyboard) and `/help` itself; forwards
///   every other accepted message text through `cmd_tx`.
/// - Sends every text received from `reply` back to the allowed chat:
///   `tgnotify:`-prefixed via [`telegram::send_html`] (HTML, preformatted),
///   plain text via [`telegram::send`].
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
                                // /start and /help are answered by the bot
                                // itself (no app state needed); everything
                                // else goes to the coordinator as-is.
                                let base = normalize_command(&update.text).to_lowercase();
                                let handled = match base.as_str() {
                                    "/start" | "start" => Some(greeting_text(&update.from_name)),
                                    "/help" | "help" => Some(help_text()),
                                    _ => None,
                                };
                                if let Some(text) = handled {
                                    // When all chats are allowed, reply to the chat
                                    // that sent the command (allowed_chat_id is empty).
                                    let target_chat = if allowed_chat_id.is_empty() {
                                        update.chat_id.as_str()
                                    } else {
                                        allowed_chat_id.as_str()
                                    };
                                    if let Err(e) = telegram::send_with_markup(
                                        &client,
                                        &bot_token,
                                        target_chat,
                                        &text,
                                        &telegram::main_keyboard(),
                                    )
                                    .await
                                    {
                                        tracing::warn!("failed to send bot self-reply: {e:#}");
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
                    let result = if let Some(rest) = reply_text.strip_prefix(NOTIFY_PREFIX) {
                        // Preformatted proactive notification (HTML, see
                        // `format_notification` / `BotNotifier`).
                        telegram::send_html(&client, &bot_token, &allowed_chat_id, rest).await
                    } else if let Some(payload) = reply_text.strip_prefix("kbdsw2:") {
                        // Умная электрика с названиями: тройки `id;label;on;...`.
                        let mut entries: Vec<(String, String, bool)> = Vec::new();
                        let mut it = payload.split(';');
                        while let (Some(id), Some(label), Some(on)) = (it.next(), it.next(), it.next()) {
                            if id.is_empty() || label.is_empty() {
                                continue;
                            }
                            entries.push((id.to_string(), label.to_string(), on == "1"));
                        }
                        if entries.is_empty() {
                            continue;
                        }
                        telegram::send_with_markup(
                            &client,
                            &bot_token,
                            &allowed_chat_id,
                            "🔌 Умная электрика",
                            &telegram::switch_keyboard_labeled(&entries),
                        )
                        .await
                    } else if let Some(payload) = reply_text.strip_prefix("kbdsw:") {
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
    use super::{
        callback_ack_text, decode_switch_kb, encode_switch_kb, escape_html,
        format_notification, greeting_text, help_text, next_offset, normalize_command,
        push_message, BotNotifier, NOTIFY_PREFIX,
    };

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

    #[test]
    fn escape_html_escapes_markup_characters() {
        assert_eq!(escape_html("a&b<c>d"), "a&amp;b&lt;c&gt;d");
        // Newlines pass through (body formatting relies on them).
        assert_eq!(escape_html("line1\nline2"), "line1\nline2");
        assert_eq!(escape_html("plain"), "plain");
    }

    #[test]
    fn notification_is_bold_title_plus_escaped_body() {
        let msg = format_notification("Рейд!", "Маркер <17>\na&b");
        assert_eq!(msg, "<b>Рейд!</b>\n\nМаркер &lt;17&gt;\na&amp;b");
    }

    #[test]
    fn notifier_queues_prefixed_html_notification() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let notifier = BotNotifier::new(tx);
        assert!(notifier.send("Враги онлайн", "Vasya зашёл на сервер"));
        let queued = rx.try_recv().expect("message queued");
        assert_eq!(
            queued,
            format!("{NOTIFY_PREFIX}<b>Враги онлайн</b>\n\nVasya зашёл на сервер")
        );
    }

    #[test]
    fn push_message_delivers_text() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        assert!(push_message(&tx, "/status"));
        assert_eq!(rx.try_recv().expect("delivered"), "/status");
        // Closed channel (bot loop gone) is reported, not panicked.
        drop(rx);
        assert!(!push_message(&tx, "lost"));
    }

    #[test]
    fn normalize_command_trims_and_strips_bot_name() {
        assert_eq!(normalize_command("/start"), "/start");
        assert_eq!(normalize_command("  /help "), "/help");
        assert_eq!(normalize_command("/start@RustCopilotProBot"), "/start");
        assert_eq!(normalize_command("Онлайн и Время"), "Онлайн и Время");
    }

    #[test]
    fn greeting_greets_by_name_and_lists_commands() {
        let g = greeting_text("Иван");
        assert!(g.starts_with("Привет, Иван! 👋"));
        assert!(g.contains("/status"));
        assert!(g.contains("/time"));
        assert!(g.contains("/players"));
        assert!(g.contains("/help"));
        assert!(g.contains("Онлайн и Время"));
    }

    #[test]
    fn greeting_works_without_name() {
        assert!(greeting_text("").starts_with("Привет 👋"));
        assert!(greeting_text("   ").starts_with("Привет 👋"));
    }

    #[test]
    fn help_lists_keyboard_sections() {
        let h = help_text();
        for section in [
            "Онлайн и Время",
            "Команда",
            "Умная электрика",
            "Враги онлайн",
            "Коды камер",
        ] {
            assert!(h.contains(section), "help must mention «{section}»");
        }
        assert!(h.contains("/status"));
    }
}
