//! Free-AI chat assistant backed by any OpenAI-compatible chat completions API.

use anyhow::{anyhow, Context};

/// A single chat message.
#[derive(Debug, Clone)]
pub struct ChatMsg {
    pub role: String,
    pub content: String,
}

/// Chat assistant keeping a rolling conversation history.
pub struct Assistant {
    cfg: crate::config::AiCfg,
    client: reqwest::Client,
    history: Vec<ChatMsg>,
}

/// System prompt prepended to every request.
const SYSTEM_PROMPT: &str = "You are the built-in assistant of RustCopilotPro, a companion app for the game Rust (Facepunch). Answer briefly and practically about Rust gameplay: electricity, raiding, farming/genetics, server events.";

/// Maximum number of conversation messages kept in history.
const MAX_HISTORY: usize = 10;

impl Assistant {
    /// Creates a new assistant for the given AI configuration.
    pub fn new(cfg: crate::config::AiCfg) -> Self {
        Self {
            cfg,
            client: reqwest::Client::new(),
            history: Vec::new(),
        }
    }

    /// Replaces the AI configuration and clears the conversation history.
    pub fn set_cfg(&mut self, cfg: crate::config::AiCfg) {
        self.cfg = cfg;
        self.history.clear();
    }

    /// The current conversation history (oldest first).
    pub fn history(&self) -> &[ChatMsg] {
        &self.history
    }

    /// Clears the conversation history.
    pub fn clear(&mut self) {
        self.history.clear();
    }

    /// Sends a prompt with the accumulated history and returns the reply.
    ///
    /// The user message is appended to the history before the request; after
    /// a successful reply only the last [`MAX_HISTORY`] messages are kept.
    pub async fn ask(&mut self, prompt: &str) -> anyhow::Result<String> {
        self.history.push(ChatMsg {
            role: "user".into(),
            content: prompt.to_string(),
        });

        let mut messages = vec![serde_json::json!({
            "role": "system",
            "content": SYSTEM_PROMPT,
        })];
        for msg in &self.history {
            messages.push(serde_json::json!({
                "role": msg.role,
                "content": msg.content,
            }));
        }

        let url = format!("{}/chat/completions", self.cfg.base_url.trim_end_matches('/'));
        let body = serde_json::json!({
            "model": self.cfg.model,
            "messages": messages,
        });

        let mut request = self.client.post(&url).json(&body);
        if !self.cfg.api_key.is_empty() {
            request = request.bearer_auth(&self.cfg.api_key);
        }

        let response = request
            .send()
            .await
            .context("assistant request failed")?;

        let status = response.status();
        let response_body = response.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(anyhow!(
                "chat completions failed (HTTP {status}): {response_body}"
            ));
        }

        let value: serde_json::Value = serde_json::from_str(&response_body)
            .with_context(|| format!("unexpected assistant response: {response_body}"))?;
        let reply = value["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| {
                anyhow!(
                    "assistant response missing choices[0].message.content: {response_body}"
                )
            })?
            .to_string();

        self.history.push(ChatMsg {
            role: "assistant".into(),
            content: reply.clone(),
        });
        if self.history.len() > MAX_HISTORY {
            let excess = self.history.len() - MAX_HISTORY;
            self.history.drain(0..excess);
        }

        Ok(reply)
    }
}
