//! Discord notifications via webhooks.

use anyhow::{anyhow, Context};

/// Sends `content` to a Discord webhook URL.
///
/// A fresh [`reqwest::Client`] is created per call, which is fine for the
/// low notification volume of this app.
pub async fn send(webhook_url: &str, content: &str) -> anyhow::Result<()> {
    let body = serde_json::json!({
        "content": content,
    });

    let client = reqwest::Client::new();
    let response = client
        .post(webhook_url)
        .json(&body)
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
