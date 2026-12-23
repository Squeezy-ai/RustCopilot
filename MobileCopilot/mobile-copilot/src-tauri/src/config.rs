use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
mod u64_string {
    use serde::{Deserialize, Deserializer, Serializer};
    use serde::de::{self, Visitor};
    use std::fmt;

    pub fn serialize<S>(value: &u64, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&value.to_string())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<u64, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct U64Visitor;

        impl<'de> Visitor<'de> for U64Visitor {
            type Value = u64;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a u64 integer or decimal string")
            }

            fn visit_u64<E>(self, value: u64) -> Result<u64, E>
            where
                E: de::Error,
            {
                Ok(value)
            }

            fn visit_i64<E>(self, value: i64) -> Result<u64, E>
            where
                E: de::Error,
            {
                // TOML parses plain integers as i64, so a numeric steam_id arrives here.
                u64::try_from(value).map_err(E::custom)
            }

            fn visit_str<E>(self, value: &str) -> Result<u64, E>
            where
                E: de::Error,
            {
                value.parse().map_err(E::custom)
            }
        }

        deserializer.deserialize_any(U64Visitor)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ServerProfile {
    pub id: String,
    pub name: String,
    /// Rust+ pairing: server id from Facepunch companion
    pub server_id: String,
    /// Rust+ pairing: player token (int32)
    pub player_token: i32,
    /// SteamID64 of the paired account
    #[serde(with = "u64_string")]
    pub steam_id: u64,
    /// Optional direct connection (legacy mode): server IP with Rust+ port (usually 28082).
    /// When set, the client connects straight to the game server instead of the Facepunch relay.
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    /// Demo profile: no network at all, synthetic data for trying the app.
    #[serde(default)]
    pub demo: bool,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct TelegramCfg {
    #[serde(default)]
    pub bot_token: String,
    #[serde(default)]
    pub chat_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct NotificationsCfg {
    #[serde(default)]
    pub telegram: TelegramCfg,
    /// Full Discord webhook URL
    #[serde(default)]
    pub discord_webhook: String,
    #[serde(default)]
    pub sound_enabled: bool,
    #[serde(default)]
    pub popup_enabled: bool,
    /// Alert on explosion (raid) markers
    #[serde(default)]
    pub on_raid: bool,
    /// Alert on alarm/smart-device triggers
    #[serde(default)]
    pub on_alarm: bool,
    /// Alert when a tracked player changes status
    #[serde(default)]
    pub on_tracker: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiCfg {
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_font_scale")]
    pub font_scale: f32,
}

fn default_theme() -> String {
    "PRO Dark".into()
}

fn default_font_scale() -> f32 {
    1.0
}

impl Default for UiCfg {
    fn default() -> Self {
        Self {
            theme: default_theme(),
            font_scale: default_font_scale(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub servers: Vec<ServerProfile>,
    #[serde(default)]
    pub notifications: NotificationsCfg,
    #[serde(default)]
    pub ui: UiCfg,
    /// Rust+ спаривание через FCM (из /credentials add в Rust Companion).
    #[serde(default)]
    pub fcm: Option<FcmCredentials>,
}

/// Учетные данные FCM-спаривания: по ним Rust+ присылает server_id и
/// player_token при добавлении сервера в мобильном Rust Companion.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct FcmCredentials {
    #[serde(default)]
    pub gcm_android_id: String,
    #[serde(default)]
    pub gcm_security_token: String,
    #[serde(default)]
    pub steam_id: String,
    #[serde(default)]
    pub auth_token: String,
}

impl Config {
    /// Load config from an app-owned path supplied by Tauri's platform path resolver.
    /// On Android this keeps the file inside the app's private writable sandbox.
    pub fn load_from(path: &Path) -> anyhow::Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if !path.exists() {
            let cfg = Config::default();
            cfg.save_to(path)?;
            return Ok(cfg);
        }
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read {}", path.display()))?;
        let mut cfg: Config = match toml::from_str(&raw) {
            Ok(cfg) => cfg,
            Err(e) => {
                // Keep the broken file for manual recovery; the next save must not
                // silently destroy Rust+ pairing data stored in it.
                let backup = path.with_extension("toml.bak");
                if let Err(copy_err) = std::fs::copy(path, &backup) {
                    tracing::warn!(error = %copy_err, "cannot back up broken config");
                }
                tracing::error!(path = %path.display(), error = %e, "cannot parse config");
                return Err(e).with_context(|| format!("parse {}", path.display()));
            }
        };
        if cfg.ui.theme == "Dark" {
            cfg.ui.theme = "PRO Dark".into();
        }
        Ok(cfg)
    }

    pub fn save_to(&self, path: &Path) -> anyhow::Result<()> {
        let raw = toml::to_string_pretty(self)?;
        write_atomic(path, &raw)?;
        Ok(())
    }
}

fn write_atomic(path: &Path, raw: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, raw)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // config.toml holds the Rust+ player token; keep it readable by the app only.
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_toml_uses_defaults() {
        let cfg: Config = toml::from_str(
            r#"
[ui]
theme = "PRO Dark"

[notifications]
on_raid = true
"#,
        )
        .unwrap();
        assert!(cfg.servers.is_empty());
        assert!(cfg.notifications.on_raid);
        assert!(!cfg.notifications.on_alarm);
        assert_eq!(cfg.ui.font_scale, 1.0);
        assert!(cfg.notifications.telegram.bot_token.is_empty());
        assert!(cfg.fcm.is_none());
    }

    #[test]
    fn config_roundtrip_keeps_profile() {
        let cfg = Config {
            servers: vec![ServerProfile {
                id: "id-1".into(),
                name: "Main".into(),
                server_id: "123".into(),
                player_token: -42,
                steam_id: 76561198000000000,
                ip: Some("1.2.3.4".into()),
                port: Some(28082),
                demo: false,
                enabled: true,
            }],
            ..Default::default()
        };
        let raw = toml::to_string_pretty(&cfg).unwrap();
        let back: Config = toml::from_str(&raw).unwrap();
        assert_eq!(back.servers.len(), 1);
        assert_eq!(back.servers[0].steam_id, 76561198000000000);
        assert_eq!(back.servers[0].player_token, -42);
        assert_eq!(back.servers[0].port, Some(28082));
        assert!(raw.contains("steam_id = \"76561198000000000\""));
    }

    #[test]
    fn steam_id_accepts_string_and_integer() {
        let as_string: ServerProfile = toml::from_str(
            "id='a'\nname='n'\nserver_id='s'\nplayer_token=1\nsteam_id='76561198000000000'\n",
        )
        .unwrap();
        let as_int: ServerProfile = toml::from_str(
            "id='a'\nname='n'\nserver_id='s'\nplayer_token=1\nsteam_id=76561198000000000\n",
        )
        .unwrap();
        assert_eq!(as_string.steam_id, as_int.steam_id);
        assert!(as_string.enabled);
    }

    #[test]
    fn config_load_save_uses_explicit_app_data_path() {
        let dir = std::env::temp_dir()
            .join(format!("mobilecopilot-app-data-{}", uuid::Uuid::new_v4()));
        let path = dir.join("config.toml");

        let cfg = Config::load_from(&path).unwrap();
        assert!(path.exists());
        cfg.save_to(&path).unwrap();
        let loaded = Config::load_from(&path).unwrap();
        assert_eq!(loaded.ui.theme, "PRO Dark");

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn write_atomic_replaces_file_without_leftover_tmp() {
        let path = std::env::temp_dir()
            .join(format!("mobilecopilot-cfg-{}", uuid::Uuid::new_v4()))
            .join("config.toml");
        write_atomic(&path, "a = 1").unwrap();
        write_atomic(&path, "a = 2").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a = 2");
        assert!(!path.with_extension("toml.tmp").exists());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
