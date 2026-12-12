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
    post(bot_token, "sendMessage", body).await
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
    post(bot_token, "sendMessage", body).await
}

/// Shared POST helper for the Bot API: builds the URL, posts `body` and maps
/// any non-success status to an error carrying the response body.
async fn post(bot_token: &str, method: &str, body: serde_json::Value) -> anyhow::Result<()> {
    let url = format!("https://api.telegram.org/bot{bot_token}/{method}");

    let client = reqwest::Client::new();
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

/// A parsed Telegram message update from `getUpdates`.
#[derive(Debug, Clone)]
pub struct TgUpdate {
    pub update_id: i64,
    pub chat_id: String,
    pub text: String,
    pub from_name: String,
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
        // Skip non-message updates (no `message` or no `text` field).
        let Some(text) = item["message"]["text"].as_str() else {
            continue;
        };

        let chat_id = match &item["message"]["chat"]["id"] {
            serde_json::Value::Number(n) => n.to_string(),
            serde_json::Value::String(s) => s.clone(),
            _ => continue,
        };

        let from_name = {
            let first = item["message"]["from"]["first_name"].as_str().unwrap_or("");
            let last = item["message"]["from"]["last_name"].as_str().unwrap_or("");
            if last.is_empty() {
                first.to_string()
            } else if first.is_empty() {
                last.to_string()
            } else {
                format!("{first} {last}")
            }
        };

        updates.push(TgUpdate {
            update_id: item["update_id"].as_i64().unwrap_or_default(),
            chat_id,
            text: text.to_string(),
            from_name,
        });
    }
    Ok(updates)
}
