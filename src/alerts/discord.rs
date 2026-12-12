//! Discord notifications via webhooks.

use anyhow::{anyhow, Context};
use serde_json::json;

/// Embed accent color for informational notifications.
pub const COLOR_INFO: i32 = 0x58b9ff;

/// Embed accent color for alert notifications.
pub const COLOR_ALERT: i32 = 0xce422b;

/// A Discord rich embed: title, description and a colored sidebar.
#[derive(Debug, Clone)]
pub struct DiscordEmbed {
    pub title: String,
    pub description: String,
    pub color: i32,
}

/// Sends `content` to a Discord webhook URL.
///
/// A fresh [`reqwest::Client`] is created per call, which is fine for the
/// low notification volume of this app.
pub async fn send(webhook_url: &str, content: &str) -> anyhow::Result<()> {
    let body = json!({
        "content": content,
    });
    post(webhook_url, &body).await
}

/// Sends a single rich embed (title / description / color) to a Discord
/// webhook URL.
pub async fn send_embed(webhook_url: &str, embed: &DiscordEmbed) -> anyhow::Result<()> {
    let body = json!({
        "embeds": [{
            "title": embed.title,
            "description": embed.description,
            "color": embed.color,
        }],
    });
    post(webhook_url, &body).await
}

/// Shared POST helper for webhook payloads: posts `body` and maps any
/// non-success status to an error carrying the response body.
async fn post(webhook_url: &str, body: &serde_json::Value) -> anyhow::Result<()> {
    let client = reqwest::Client::new();
    let response = client
        .post(webhook_url)
        .json(body)
        .send()
        .await
        .context("discord webhook request failed")?;

    let status = response.status();
    let response_body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(anyhow!(
            "discord webhook failed (HTTP {status}): {response_body}"
        ));
    }
    Ok(())
}
