//! Telegram notifications and command-bot transport via the Bot API.

use anyhow::{anyhow, Context};
use serde_json::json;

/// Sends `text` as a message to `chat_id` using the Telegram Bot API.
///
/// A fresh [`reqwest::Client`] is created per call, which is fine for the
/// low notification volume of this app.
pub async fn send(bot_token: &str, chat_id: &str, text: &str) -> anyhow::Result<()> {
    let body = json!({
        "chat_id": chat_id,
        "text": text,
    });
    let client = reqwest::Client::new();
    post(&client, bot_token, "sendMessage", body).await
}

/// Sends `text` to `chat_id` with `parse_mode: MarkdownV2`.
///
/// The text is passed through as-is: MarkdownV2 escaping is the caller's
/// responsibility. A fresh [`reqwest::Client`] is created per call, which is
/// fine for the low notification volume of this app.
pub async fn send_markdown(bot_token: &str, chat_id: &str, text: &str) -> anyhow::Result<()> {
    let body = json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "MarkdownV2",
    });
    let client = reqwest::Client::new();
    post(&client, bot_token, "sendMessage", body).await
}

/// Sends `text` to `chat_id` with `parse_mode: HTML`.
///
/// The text is passed through as-is: HTML escaping (`&`, `<`, `>` — see
/// `crate::bot::escape_html`) is the caller's responsibility. Reuses the
/// caller's `reqwest::Client` (the bot loop already holds one).
pub async fn send_html(
    client: &reqwest::Client,
    bot_token: &str,
    chat_id: &str,
    text: &str,
) -> anyhow::Result<()> {
    let body = json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "HTML",
    });
    post(client, bot_token, "sendMessage", body).await
}

/// Sends `text` to `chat_id` with a custom `reply_markup` (a Telegram
/// keyboard object built by [`main_keyboard`] or [`switch_keyboard`]).
pub async fn send_with_markup(
    client: &reqwest::Client,
    bot_token: &str,
    chat_id: &str,
    text: &str,
    reply_markup: &serde_json::Value,
) -> anyhow::Result<()> {
    let body = json!({
        "chat_id": chat_id,
        "text": text,
        "reply_markup": reply_markup,
    });
    post(client, bot_token, "sendMessage", body).await
}

/// Acknowledges a callback query, showing `text` as a toast on the pressed
/// button (`show_alert: false`).
pub async fn answer_callback(
    client: &reqwest::Client,
    bot_token: &str,
    query_id: &str,
    text: &str,
) -> anyhow::Result<()> {
    let body = json!({
        "callback_query_id": query_id,
        "text": text,
        "show_alert": false,
    });
    post(client, bot_token, "answerCallbackQuery", body).await
}

/// Shared POST helper for the Bot API: builds the URL, posts `body` and maps
/// any non-success status to an error carrying the response body.
async fn post(
    client: &reqwest::Client,
    bot_token: &str,
    method: &str,
    body: serde_json::Value,
) -> anyhow::Result<()> {
    let url = format!("https://api.telegram.org/bot{bot_token}/{method}");

    let response = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .with_context(|| format!("telegram {method} request failed"))?;

    let status = response.status();
    let response_body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "telegram {method} failed (HTTP {status}): {response_body}"
        ));
    }
    Ok(())
}

/// A parsed callback-query update: a press on an inline-keyboard button
/// (e.g. the smart-switch `sw_on_{id}` / `sw_off_{id}` buttons).
#[derive(Debug, Clone)]
pub struct TgCallback {
    pub query_id: String,
    pub chat_id: String,
    pub data: String,
}

/// A parsed Telegram message or callback-query update from `getUpdates`.
///
/// Message updates fill `text` (and leave `callback` empty); callback-query
/// updates leave `text` empty and fill `callback` with the pressed button's
/// data. Updates with neither a message nor a callback_query are skipped.
#[derive(Debug, Clone)]
pub struct TgUpdate {
    pub update_id: i64,
    pub chat_id: String,
    pub text: String,
    pub from_name: String,
    pub callback: Option<TgCallback>,
}

/// Long-polls `getUpdates` and returns the parsed message updates.
///
/// Non-message updates (edited messages, callbacks, etc.) are skipped.
/// `offset` should be the last processed `update_id + 1` (0 for the first
/// call); `timeout_secs` is the server-side long-poll timeout.
pub async fn get_updates(
    client: &reqwest::Client,
    bot_token: &str,
    offset: i64,
    timeout_secs: u32,
) -> anyhow::Result<Vec<TgUpdate>> {
    let url = format!("https://api.telegram.org/bot{bot_token}/getUpdates");
    let body = json!({
        "offset": offset,
        "timeout": timeout_secs,
    });

    let response = client
        .post(&url)
        .json(&body)
        .send()
        .await
        .context("telegram getUpdates request failed")?;

    let status = response.status();
    let response_body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "telegram getUpdates failed (HTTP {status}): {response_body}"
        ));
    }

    let value: serde_json::Value = serde_json::from_str(&response_body)
        .with_context(|| format!("unexpected getUpdates response: {response_body}"))?;
    if !value["ok"].as_bool().unwrap_or(false) {
        return Err(anyhow!("telegram getUpdates returned ok=false: {response_body}"));
    }

    let mut updates = Vec::new();
    let Some(items) = value["result"].as_array() else {
        return Ok(updates);
    };
    for item in items {
        if let Some(update) = parse_update(item) {
            updates.push(update);
        }
    }
    Ok(updates)
}

/// Parses one raw update into a [`TgUpdate`]; returns `None` for updates with
/// neither a message nor a callback_query (or missing required fields).
fn parse_update(item: &serde_json::Value) -> Option<TgUpdate> {
    let update_id = item["update_id"].as_i64().unwrap_or_default();

    if let Some(cb) = item["callback_query"].as_object() {
        let query_id = cb.get("id").and_then(serde_json::Value::as_str)?.to_string();
        let data = cb.get("data").and_then(serde_json::Value::as_str)?.to_string();
        // Value-индексация безопасна (отсутствующий ключ = Null), в отличие от Map.
        let chat_id = chat_id_string(&item["callback_query"]["message"]["chat"]["id"])?;
        return Some(TgUpdate {
            update_id,
            chat_id: chat_id.clone(),
            text: String::new(),
            from_name: from_name(&cb["from"]),
            callback: Some(TgCallback {
                query_id,
                chat_id,
                data,
            }),
        });
    }

    let text = item["message"]["text"].as_str()?.to_string();
    let chat_id = chat_id_string(&item["message"]["chat"]["id"])?;
    Some(TgUpdate {
        update_id,
        chat_id,
        text,
        from_name: from_name(&item["message"]["from"]),
        callback: None,
    })
}

/// Extracts a chat id as a string; Telegram sends it as a number (or a string
/// for channel chats).
fn chat_id_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::String(s) => Some(s.clone()),
        _ => None,
    }
}

/// Builds a display name from the sender's first/last name.
fn from_name(from: &serde_json::Value) -> String {
    let first = from["first_name"].as_str().unwrap_or("");
    let last = from["last_name"].as_str().unwrap_or("");
    if last.is_empty() {
        first.to_string()
    } else if first.is_empty() {
        last.to_string()
    } else {
        format!("{first} {last}")
    }
}

/// The static main reply keyboard: the three command rows of the old
/// RustCopilot PRO bot, with `resize_keyboard` enabled.
pub fn main_keyboard() -> serde_json::Value {
    json!({
        "keyboard": [
            ["Онлайн и Время", "Команда"],
            ["Умная электрика", "Враги онлайн"],
            ["Коды камер"],
        ],
        "resize_keyboard": true,
    })
}

/// Builds the smart-switches inline keyboard: one row per device with a `ВКЛ`
/// and a `ВЫКЛ` button (`callback_data` `sw_on_{id}` / `sw_off_{id}`).
///
/// Each entry's `String` is the device id and doubles as the button label;
/// the `bool` is the device's current state, reflected as a ✅ marker on the
/// `ВКЛ` button.
pub fn switch_keyboard(entries: &[(String, bool)]) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = entries
        .iter()
        .map(|(id, on)| {
            let on_label = if *on { "✅ ВКЛ" } else { "ВКЛ" };
            json!([
                {"text": format!("{on_label}: {id}"), "callback_data": format!("sw_on_{id}")},
                {"text": format!("ВЫКЛ: {id}"), "callback_data": format!("sw_off_{id}")},
            ])
        })
        .collect();
    json!({ "inline_keyboard": rows })
}

/// То же, но с отдельным названием устройства: `(id, label, on)`.
/// На кнопке видно `label`, в callback уходит числовой `id`
/// (`sw_on_{id}` / `sw_off_{id}`).
pub fn switch_keyboard_labeled(entries: &[(String, String, bool)]) -> serde_json::Value {
    let rows: Vec<serde_json::Value> = entries
        .iter()
        .map(|(id, label, on)| {
            let state = if *on { "✅ ВКЛ" } else { "⚫ ВЫКЛ" };
            json!([
                {"text": format!("{state}: {label}"), "callback_data": format!("sw_on_{id}")},
                {"text": "Переключить", "callback_data": if *on { format!("sw_off_{id}") } else { format!("sw_on_{id}") }},
            ])
        })
        .collect();
    json!({ "inline_keyboard": rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_message_update() {
        let item = serde_json::json!({
            "update_id": 7,
            "message": {
                "text": "/status",
                "chat": {"id": 42},
                "from": {"first_name": "Ivan", "last_name": "Petrov"},
            },
        });
        let update = parse_update(&item).expect("message update should parse");
        assert_eq!(update.update_id, 7);
        assert_eq!(update.chat_id, "42");
        assert_eq!(update.text, "/status");
        assert_eq!(update.from_name, "Ivan Petrov");
        assert!(update.callback.is_none());
    }

    #[test]
    fn parse_callback_update() {
        let item = serde_json::json!({
            "update_id": 8,
            "callback_query": {
                "id": "q1",
                "data": "sw_on_17",
                "from": {"first_name": "Ivan"},
                "message": {"chat": {"id": 42}},
            },
        });
        let update = parse_update(&item).expect("callback update should parse");
        assert_eq!(update.update_id, 8);
        assert_eq!(update.chat_id, "42");
        assert_eq!(update.from_name, "Ivan");
        assert!(update.text.is_empty());
        let cb = update.callback.expect("callback should be set");
        assert_eq!(cb.query_id, "q1");
        assert_eq!(cb.chat_id, "42");
        assert_eq!(cb.data, "sw_on_17");
    }

    #[test]
    fn non_message_non_callback_updates_are_skipped() {
        let item = serde_json::json!({ "update_id": 9, "edited_message": {"text": "x"} });
        assert!(parse_update(&item).is_none());
        let item = serde_json::json!({ "update_id": 10, "callback_query": {"id": "q"} });
        assert!(parse_update(&item).is_none());
    }

    #[test]
    fn switch_keyboard_rows_match_entries() {
        let kb = switch_keyboard(&[("17".to_string(), true), ("23".to_string(), false)]);
        let rows = kb["inline_keyboard"].as_array().expect("rows");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0]["text"], "✅ ВКЛ: 17");
        assert_eq!(rows[0][0]["callback_data"], "sw_on_17");
        assert_eq!(rows[0][1]["callback_data"], "sw_off_17");
        assert_eq!(rows[1][0]["text"], "ВКЛ: 23");
    }

    #[test]
    fn main_keyboard_has_expected_rows() {
        let kb = main_keyboard();
        let rows = kb["keyboard"].as_array().expect("rows");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0][0], "Онлайн и Время");
        assert_eq!(kb["resize_keyboard"], true);
    }
}
