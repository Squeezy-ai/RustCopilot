use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// DPAPI-backed serde adapter for the Steam Rust+ Auth Token.
///
/// The in-memory value stays plaintext because the websocket client needs it.
/// Every serialized representation (TOML on disk and Tauri JSON IPC) contains
/// only a CurrentUser DPAPI blob. Plaintext values from older releases remain
/// readable and are encrypted the next time the config is saved.
mod companion_auth_token {
    use base64::Engine as _;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub const PREFIX: &str = "dpapi:v1:";
    const ENTROPY: &[u8] = b"RustCopilotPro-CompanionAuth-v1";

    pub fn serialize<S>(value: &Option<String>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let stored = value
            .as_deref()
            .map(protect)
            .transpose()
            .map_err(serde::ser::Error::custom)?;
        stored.serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let Some(stored) = Option::<String>::deserialize(deserializer)? else {
            return Ok(None);
        };

        match unprotect(&stored) {
            Ok(token) if !token.trim().is_empty() => Ok(Some(token)),
            Ok(_) => Ok(None),
            Err(_) => {
                // A DPAPI blob may have been copied to another Windows user or
                // machine. Keep the rest of the profile instead of rejecting the
                // entire config; the user can re-authenticate through Steam.
                tracing::warn!("Could not decrypt a saved Steam Rust+ token; Steam re-authentication is required");
                Ok(None)
            }
        }
    }

    pub(super) fn protect(token: &str) -> Result<String, String> {
        #[cfg(windows)]
        {
            use base64::engine::general_purpose::STANDARD;
            use std::ffi::c_void;
            use std::ptr;
            use windows::core::PCWSTR;
            use windows::Win32::Foundation::{HLOCAL, LocalFree};
            use windows::Win32::Security::Cryptography::{
                CryptProtectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
            };

            struct Output(CRYPT_INTEGER_BLOB);
            impl Drop for Output {
                fn drop(&mut self) {
                    if !self.0.pbData.is_null() {
                        unsafe {
                            let _ = LocalFree(Some(HLOCAL(self.0.pbData.cast::<c_void>())));
                        }
                    }
                }
            }

            let bytes = token.as_bytes();
            let input = CRYPT_INTEGER_BLOB {
                cbData: u32::try_from(bytes.len()).map_err(|_| "Steam token is too large")?,
                pbData: bytes.as_ptr() as *mut u8,
            };
            let entropy = CRYPT_INTEGER_BLOB {
                cbData: ENTROPY.len() as u32,
                pbData: ENTROPY.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: ptr::null_mut(),
            };

            unsafe {
                CryptProtectData(
                    &input,
                    PCWSTR::null(),
                    Some(&entropy),
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
            .map_err(|_| "Windows DPAPI could not protect the Steam Rust+ token")?;

            let output = Output(output);
            if output.0.pbData.is_null() || output.0.cbData == 0 {
                return Err("Windows DPAPI returned an empty protected token".into());
            }
            let encrypted = unsafe {
                std::slice::from_raw_parts(output.0.pbData, output.0.cbData as usize)
            };
            Ok(format!("{PREFIX}{}", STANDARD.encode(encrypted)))
        }
        #[cfg(not(windows))]
        {
            let _ = token;
            Err("Steam Rust+ token protection requires Windows DPAPI".into())
        }
    }

    fn unprotect(stored: &str) -> Result<String, String> {
        let Some(encoded) = stored.strip_prefix(PREFIX) else {
            // Migration path for config.toml files created before DPAPI storage.
            return Ok(stored.to_string());
        };

        #[cfg(windows)]
        {
            use base64::engine::general_purpose::STANDARD;
            use std::ffi::c_void;
            use std::ptr;
            use windows::Win32::Foundation::{HLOCAL, LocalFree};
            use windows::Win32::Security::Cryptography::{
                CryptUnprotectData, CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN,
            };

            struct Output(CRYPT_INTEGER_BLOB);
            impl Drop for Output {
                fn drop(&mut self) {
                    if !self.0.pbData.is_null() {
                        unsafe {
                            let _ = LocalFree(Some(HLOCAL(self.0.pbData.cast::<c_void>())));
                        }
                    }
                }
            }

            let encrypted = STANDARD
                .decode(encoded)
                .map_err(|_| "Saved Steam Rust+ token has invalid DPAPI data")?;
            if encrypted.is_empty() {
                return Err("Saved Steam Rust+ token is empty".into());
            }
            let input = CRYPT_INTEGER_BLOB {
                cbData: u32::try_from(encrypted.len()).map_err(|_| "Saved token is too large")?,
                pbData: encrypted.as_ptr() as *mut u8,
            };
            let entropy = CRYPT_INTEGER_BLOB {
                cbData: ENTROPY.len() as u32,
                pbData: ENTROPY.as_ptr() as *mut u8,
            };
            let mut output = CRYPT_INTEGER_BLOB {
                cbData: 0,
                pbData: ptr::null_mut(),
            };

            unsafe {
                CryptUnprotectData(
                    &input,
                    None,
                    Some(&entropy),
                    None,
                    None,
                    CRYPTPROTECT_UI_FORBIDDEN,
                    &mut output,
                )
            }
            .map_err(|_| "Windows DPAPI could not decrypt the saved Steam Rust+ token")?;

            let output = Output(output);
            if output.0.pbData.is_null() || output.0.cbData == 0 {
                return Err("Windows DPAPI returned an empty decrypted token".into());
            }
            let plaintext = unsafe {
                std::slice::from_raw_parts(output.0.pbData, output.0.cbData as usize)
            };
            String::from_utf8(plaintext.to_vec())
                .map_err(|_| "Decrypted Steam Rust+ token is not valid UTF-8".into())
        }
        #[cfg(not(windows))]
        {
            let _ = encoded;
            Err("Steam Rust+ token can only be decrypted by the original Windows user".into())
        }
    }
}
mod u64_string {
    use serde::{Deserializer, Serializer};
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
    // Old files have no steam_id. Only this field falls back to 0, so a
    // damaged profile without id/name/server_id still fails loudly.
    #[serde(default, with = "u64_string")]
    pub steam_id: u64,
    /// Optional direct connection (legacy mode): server IP with Rust+ port (usually 28082).
    /// When set, the client connects straight to the game server instead of the Facepunch relay.
    #[serde(default)]
    pub ip: Option<String>,
    #[serde(default)]
    pub port: Option<u16>,
    /// Server address and companion port received from the authoritative in-game pairing push.
    /// Stored separately from `ip`/`port`, which select the legacy direct WebSocket path.
    #[serde(default)]
    pub pairing_ip: Option<String>,
    #[serde(default)]
    pub pairing_port: Option<u16>,
    /// Steam Rust+ companion auth token from Steam login (not player_token).
    /// Required for the current Facepunch companion socket; expires after 14 days.
    #[serde(default, with = "companion_auth_token")]
    pub companion_auth_token: Option<String>,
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
#[serde(default)]
pub struct TelegramCfg {
    pub bot_token: String,
    pub chat_id: String,
}

/// Missing fields in older/edited config files fall back to defaults instead
/// of failing the whole config parse.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct NotificationsCfg {
    pub telegram: TelegramCfg,
    /// Full Discord webhook URL
    pub discord_webhook: String,
    pub sound_enabled: bool,
    pub popup_enabled: bool,
    /// Alert on explosion (raid) markers
    pub on_raid: bool,
    /// Alert on alarm/smart-device triggers
    pub on_alarm: bool,
    /// Alert when a tracked player changes status
    pub on_tracker: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiCfg {
    pub theme: String,
    pub font_scale: f32,
}

impl Default for UiCfg {
    fn default() -> Self {
        Self {
            theme: "PRO Dark".into(),
            font_scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Automatically connect to saved servers when RustCopilot starts.
    /// Missing from older config.toml files means the previous behavior (enabled).
    #[serde(default = "default_auto_connect")]
    pub auto_connect: bool,
    /// Safe Mode: no automatic Rust+ polling, no automatic reconnect and no
    /// network requests on start. Manual connect and manual refresh still work.
    /// Missing from older config.toml files means off (normal behavior).
    /// Kept in sync with `network_mode` for older config files and builds.
    #[serde(default)]
    pub safe_mode: bool,
    /// Network mode: "normal", "safe" or "offline". Stored as text so an
    /// unknown value does not break the whole config file. When the field is
    /// missing, `safe_mode` decides (old configs keep their behavior).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network_mode: Option<String>,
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

fn default_auto_connect() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            auto_connect: default_auto_connect(),
            safe_mode: false,
            network_mode: None,
            servers: Vec::new(),
            notifications: NotificationsCfg::default(),
            ui: UiCfg::default(),
            fcm: None,
        }
    }
}

/// Учетные данные FCM-спаривания: по ним Rust+ присылает server_id и
/// player_token при добавлении сервера в мобильном Rust Companion.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct FcmCredentials {
    pub gcm_android_id: String,
    pub gcm_security_token: String,
    pub steam_id: String,
    pub auth_token: String,
}

impl Config {
    /// Effective network mode. Old configs without `network_mode` keep the
    /// Safe Mode behavior they had: `safe_mode = true` means Safe.
    pub fn network_mode(&self) -> crate::net_policy::NetworkMode {
        self.network_mode
            .as_deref()
            .and_then(crate::net_policy::NetworkMode::parse)
            .unwrap_or(if self.safe_mode {
                crate::net_policy::NetworkMode::Safe
            } else {
                crate::net_policy::NetworkMode::Normal
            })
    }

    /// Stores the mode and keeps the legacy `safe_mode` flag in sync.
    pub fn set_network_mode(&mut self, mode: crate::net_policy::NetworkMode) {
        self.network_mode = Some(mode.as_str().to_string());
        self.safe_mode = mode != crate::net_policy::NetworkMode::Normal;
    }

    pub fn dir() -> PathBuf {
        let base = directories::ProjectDirs::from("app", "rustcopilotpro", "RustCopilotPro")
            .map(|d| d.config_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        base
    }

    pub fn path() -> PathBuf {
        Self::dir().join("config.toml")
    }

    pub fn data_dir() -> PathBuf {
        directories::ProjectDirs::from("app", "rustcopilotpro", "RustCopilotPro")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn load() -> anyhow::Result<Self> {
        let path = Self::path();
        if !path.exists() {
            let cfg = Config::default();
            cfg.save()?;
            return Ok(cfg);
        }
        let raw = std::fs::read_to_string(&path).with_context(|| format!("read {}", path.display()))?;
        let mut cfg = parse_config(&raw).with_context(|| format!("parse {}", path.display()))?;
        // Миграция старого дефолта: тема по умолчанию теперь PRO Dark (как в старой версии).
        if cfg.ui.theme == "Dark" {
            cfg.ui.theme = "PRO Dark".into();
        }
        // Migrate legacy plaintext tokens once. Future saves and Tauri IPC
        // serialization use the DPAPI-backed serde adapter above. Check the raw
        // file text: after deserialization every token is plaintext, so the
        // in-memory value cannot tell a protected token from a legacy one.
        if has_legacy_plaintext_companion_auth_token(&raw) {
            save_to_path(&cfg, &path)
                .context("protect legacy Steam Rust+ token with Windows DPAPI")?;
        }
        Ok(cfg)
    }

    pub fn save(&self) -> anyhow::Result<()> {
        save_to_path(self, &Self::path())
    }

    /// Saves to `path` (tests). Same atomic write as [`Config::save`].
    #[cfg(test)]
    pub(crate) fn save_to(&self, path: &std::path::Path) -> anyhow::Result<()> {
        save_to_path(self, path)
    }

    /// Loads from `path` with the same migration as [`Config::load`].
    #[cfg(test)]
    pub(crate) fn load_from(path: &std::path::Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read {}", path.display()))?;
        let mut cfg = parse_config(&raw).with_context(|| format!("parse {}", path.display()))?;
        if cfg.ui.theme == "Dark" {
            cfg.ui.theme = "PRO Dark".into();
        }
        Ok(cfg)
    }

    /// Reads the stored network mode without writing anything. The start-up
    /// path uses it before the first network-capable step (WebView2), so
    /// Offline Mode can block a download even before the config is loaded.
    pub fn stored_network_mode() -> crate::net_policy::NetworkMode {
        read_network_mode(&Self::path())
    }
}

/// Mode from a config file path. A missing or broken file means Normal, the
/// same fallback as [`Config::load`] with defaults.
fn read_network_mode(path: &std::path::Path) -> crate::net_policy::NetworkMode {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| parse_config(&raw).ok())
        .map(|cfg| cfg.network_mode())
        .unwrap_or_default()
}

fn parse_config(raw: &str) -> anyhow::Result<Config> {
    Ok(toml::from_str(raw)?)
}

#[derive(Default, serde::Deserialize)]
struct StoredTokenProbe {
    #[serde(default)]
    servers: Vec<StoredTokenProfile>,
}

#[derive(Default, serde::Deserialize)]
struct StoredTokenProfile {
    #[serde(default)]
    companion_auth_token: Option<String>,
}

/// True when the config text still holds a pre-DPAPI plaintext token in at
/// least one profile. Works on the stored text, not on `Config`: the serde
/// adapter decrypts a protected token during deserialization, so the in-memory
/// value never carries the `dpapi:v1:` prefix.
fn has_legacy_plaintext_companion_auth_token(raw: &str) -> bool {
    let Ok(probe) = toml::from_str::<StoredTokenProbe>(raw) else {
        return false;
    };
    probe.servers.iter().any(|profile| {
        profile
            .companion_auth_token
            .as_deref()
            .map(str::trim)
            .is_some_and(|token| {
                !token.is_empty() && !token.starts_with(companion_auth_token::PREFIX)
            })
    })
}

/// Saves atomically. If the existing file cannot be parsed (for example after
/// a manual edit), keep a `.bak` copy first so user data is not lost.
fn save_to_path(cfg: &Config, path: &std::path::Path) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if path.exists() {
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        if parse_config(&existing).is_err() {
            let backup = path.with_extension("toml.bak");
            if !backup.exists() {
                std::fs::copy(path, &backup)
                    .with_context(|| format!("backup {}", path.display()))?;
            }
            tracing::warn!(
                "existing config could not be parsed, saved backup to {}",
                backup.display()
            );
        }
    }
    let raw = toml::to_string_pretty(cfg)?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, raw).with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path)
        .with_context(|| format!("replace {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_server_profile_keeps_defaults() {
        let raw = r#"
[[servers]]
id = "legacy-id"
name = "Legacy server"
server_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
player_token = 12345
"#;
        let cfg = parse_config(raw).expect("legacy profile must still load");
        let profile = &cfg.servers[0];
        assert_eq!(profile.id, "legacy-id");
        assert_eq!(profile.name, "Legacy server");
        assert_eq!(profile.player_token, 12345);
        assert_eq!(profile.steam_id, 0);
        assert!(profile.enabled);
        assert!(!profile.demo);
        assert!(profile.companion_auth_token.is_none());
    }

    #[test]
    fn partial_notifications_and_ui_keep_defaults() {
        let raw = r#"
servers = []

[notifications]
discord_webhook = "https://example.invalid/hook"

[notifications.telegram]
bot_token = "token"

[ui]
theme = "PRO Dark"
"#;
        let cfg = parse_config(raw).expect("old/partial config must still parse");
        assert_eq!(cfg.notifications.discord_webhook, "https://example.invalid/hook");
        assert_eq!(cfg.notifications.telegram.bot_token, "token");
        assert_eq!(cfg.notifications.telegram.chat_id, "");
        assert!(!cfg.notifications.on_tracker);
        assert_eq!(cfg.ui.font_scale, 1.0);
        assert!(cfg.auto_connect);
    }

    #[test]
    fn old_server_profile_without_new_fields_keeps_saved_values() {
        // Настройки старой версии: в профиле нет steam_id, companion_auth_token,
        // demo и enabled. Файл должен читаться, а не сбрасываться в пустой.
        let raw = r#"
[[servers]]
id = "old"
name = "Old server"
server_id = "12345"
player_token = 6789
"#;
        let cfg = parse_config(raw).expect("old server profile must still parse");
        assert_eq!(cfg.servers.len(), 1);
        let server = &cfg.servers[0];
        assert_eq!(server.name, "Old server");
        assert_eq!(server.server_id, "12345");
        assert_eq!(server.player_token, 6789);
        assert_eq!(server.steam_id, 0);
        assert!(server.companion_auth_token.is_none());
        assert!(!server.demo);
        assert!(server.enabled);

        // Ни одно из прочитанных значений не теряется при пересохранении.
        let saved = toml::to_string_pretty(&cfg).expect("config must serialize");
        let reloaded = parse_config(&saved).expect("resaved config must parse");
        let again = &reloaded.servers[0];
        assert_eq!(again.id, "old");
        assert_eq!(again.name, "Old server");
        assert_eq!(again.server_id, "12345");
        assert_eq!(again.player_token, 6789);
        assert_eq!(again.steam_id, 0);
        assert!(again.companion_auth_token.is_none());
        assert!(!again.demo);
        assert!(again.enabled);
    }

    #[test]
    fn old_profile_without_steam_auth_token_keeps_other_values() {
        // Профиль без Steam Rust+ Auth Token читается, но для подключения
        // потребуется повторить авторизацию через Steam.
        let raw = r#"
[[servers]]
id = "no-steam"
name = "Paired server"
server_id = "777"
player_token = 111
steam_id = "76561198000000000"
enabled = true
"#;
        let cfg = parse_config(raw).expect("profile without auth token must parse");
        let server = &cfg.servers[0];
        assert_eq!(server.steam_id, 76561198000000000);
        assert_eq!(server.player_token, 111);
        assert!(server.companion_auth_token.is_none());
    }

    #[test]
    fn old_config_without_auto_connect_defaults_to_enabled() {
        let raw = r#"
servers = []

[notifications]
discord_webhook = ""

[ui]
theme = "PRO Dark"
"#;
        let cfg = parse_config(raw).unwrap();
        assert!(cfg.auto_connect);
        assert!(Config::default().auto_connect);
    }

    #[test]
    fn auto_connect_setting_roundtrips_as_disabled() {
        let dir = std::env::temp_dir()
            .join(format!("rustcopilotpro_autoconnect_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.auto_connect = false;
        save_to_path(&cfg, &path).unwrap();
        let loaded = parse_config(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(!loaded.auto_connect);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn safe_mode_defaults_to_off_and_roundtrips_when_on() {
        // Старые config.toml без поля safe_mode: обычное поведение.
        let cfg = parse_config("servers = []\n").unwrap();
        assert!(!cfg.safe_mode);
        assert!(!Config::default().safe_mode);

        let dir = std::env::temp_dir().join("rustcopilotpro_config_safe_mode");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.safe_mode = true;
        save_to_path(&cfg, &path).unwrap();
        let loaded = parse_config(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(loaded.safe_mode);
        // Автоподключение — отдельная настройка, она не сбрасывается.
        assert_eq!(loaded.auto_connect, cfg.auto_connect);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn network_mode_reads_new_field_and_migrates_old_safe_mode() {
        use crate::net_policy::NetworkMode;

        // Old config with only safe_mode = true → Safe.
        let old_safe = parse_config("servers = []\nsafe_mode = true\n").unwrap();
        assert_eq!(old_safe.network_mode(), NetworkMode::Safe);

        // Old config without both fields → Normal (previous behavior).
        let old_normal = parse_config("servers = []\n").unwrap();
        assert_eq!(old_normal.network_mode(), NetworkMode::Normal);

        // New field wins over the legacy flag.
        let new_field = parse_config("servers = []\nsafe_mode = true\nnetwork_mode = \"offline\"\n").unwrap();
        assert_eq!(new_field.network_mode(), NetworkMode::Offline);

        // Unknown text falls back to safe_mode instead of failing the parse.
        let unknown = parse_config("servers = []\nsafe_mode = true\nnetwork_mode = \"bogus\"\n").unwrap();
        assert_eq!(unknown.network_mode(), NetworkMode::Safe);
    }

    #[test]
    fn network_mode_roundtrips_and_syncs_legacy_flag() {
        use crate::net_policy::NetworkMode;

        let dir = std::env::temp_dir().join("rustcopilotpro_config_network_mode");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.set_network_mode(NetworkMode::Offline);
        assert!(cfg.safe_mode, "legacy flag must follow the mode");
        save_to_path(&cfg, &path).unwrap();
        let loaded = parse_config(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.network_mode(), NetworkMode::Offline);
        assert!(loaded.safe_mode);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stored_mode_is_read_from_new_and_old_config_files() {
        use crate::net_policy::NetworkMode;

        let dir = std::env::temp_dir()
            .join(format!("rustcopilotpro_stored_mode_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        let new_field = dir.join("new.toml");
        std::fs::write(&new_field, "servers = []\nnetwork_mode = \"offline\"\n").unwrap();
        assert_eq!(read_network_mode(&new_field), NetworkMode::Offline);

        // Old config with the legacy flag only.
        let old_field = dir.join("old.toml");
        std::fs::write(&old_field, "servers = []\nsafe_mode = true\n").unwrap();
        assert_eq!(read_network_mode(&old_field), NetworkMode::Safe);

        // No config file yet: previous behavior.
        assert_eq!(read_network_mode(&dir.join("missing.toml")), NetworkMode::Normal);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_keeps_backup_of_unparseable_config() {
        let dir = std::env::temp_dir().join("rustcopilotpro_config_tests");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(&path, "this is not valid toml = [").unwrap();
        let cfg = Config::default();
        save_to_path(&cfg, &path).unwrap();
        let backup = path.with_extension("toml.bak");
        assert!(backup.exists());
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            "this is not valid toml = ["
        );
        assert!(parse_config(&std::fs::read_to_string(&path).unwrap()).is_ok());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn save_and_load_roundtrip_preserves_fcm_and_servers() {
        let dir = std::env::temp_dir().join("rustcopilotpro_config_roundtrip");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = Config::default();
        cfg.auto_connect = false;
        cfg.servers.push(ServerProfile {
            id: "s1".into(),
            name: "Server".into(),
            server_id: "1".into(),
            player_token: 42,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: None,
            pairing_port: None,
            companion_auth_token: None,
            demo: false,
            enabled: true,
        });
        cfg.fcm = Some(FcmCredentials {
            auth_token: "secret".into(),
            ..Default::default()
        });
        save_to_path(&cfg, &path).unwrap();
        let loaded = parse_config(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(loaded.servers.len(), 1);
        assert_eq!(loaded.servers[0].steam_id, 76561198000000000);
        assert!(!loaded.auto_connect);
        assert_eq!(loaded.fcm.unwrap().auth_token, "secret");
        let _ = std::fs::remove_dir_all(&dir);
    }


    #[cfg(windows)]
    #[test]
    fn companion_auth_token_is_dpapi_protected_in_toml_and_json() {
        let token = "steam-rustplus-auth-token-test";
        let mut cfg = Config::default();
        cfg.servers.push(ServerProfile {
            id: "secure".into(),
            name: "Secure server".into(),
            server_id: "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa".into(),
            player_token: 123,
            steam_id: 76561198000000000,
            ip: None,
            port: None,
            pairing_ip: None,
            pairing_port: None,
            companion_auth_token: Some(token.into()),
            demo: false,
            enabled: true,
        });

        let toml = toml::to_string_pretty(&cfg).expect("config serializes");
        assert!(!toml.contains(token), "plaintext token must never reach config.toml");
        assert!(toml.contains(companion_auth_token::PREFIX));
        let from_toml = parse_config(&toml).expect("DPAPI token decrypts for current user");
        assert_eq!(
            from_toml.servers[0].companion_auth_token.as_deref(),
            Some(token)
        );

        let json = serde_json::to_string(&cfg).expect("Tauri IPC config serializes");
        assert!(!json.contains(token), "plaintext token must never reach the WebView");
        let from_json: Config = serde_json::from_str(&json).expect("IPC DPAPI token roundtrips");
        assert_eq!(
            from_json.servers[0].companion_auth_token.as_deref(),
            Some(token)
        );
    }

    #[cfg(windows)]
    #[test]
    fn mixed_legacy_and_dpapi_tokens_trigger_full_migration() {
        let protected = companion_auth_token::protect("already-protected-token").unwrap();
        let raw = format!(
            r#"
[[servers]]
id = "protected"
name = "Protected server"
server_id = "aaaaaaaa-aaaa-aaaa-aaaa-aaaaaaaaaaaa"
player_token = 1
companion_auth_token = "{protected}"

[[servers]]
id = "legacy"
name = "Legacy server"
server_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
player_token = 2
companion_auth_token = "legacy-plaintext-token"
"#
        );
        let cfg = parse_config(&raw).expect("mixed token config parses");
        assert!(has_legacy_plaintext_companion_auth_token(&raw));

        // A file where every token is already protected needs no rewrite.
        let protected_only = raw.replace("legacy-plaintext-token", &companion_auth_token::protect("legacy-plaintext-token").unwrap());
        assert!(!has_legacy_plaintext_companion_auth_token(&protected_only));

        let rewritten = toml::to_string_pretty(&cfg).expect("all tokens are protected");
        assert!(!rewritten.contains("legacy-plaintext-token"));
        assert!(!rewritten.contains("already-protected-token"));
        assert_eq!(
            parse_config(&rewritten).unwrap().servers[0].companion_auth_token.as_deref(),
            Some("already-protected-token")
        );
        assert_eq!(
            parse_config(&rewritten).unwrap().servers[1].companion_auth_token.as_deref(),
            Some("legacy-plaintext-token")
        );
    }

    #[cfg(windows)]
    #[test]
    fn legacy_plaintext_companion_token_is_readable_and_rewritten_encrypted() {
        let raw = r#"
[[servers]]
id = "legacy"
name = "Legacy server"
server_id = "bbbbbbbb-bbbb-bbbb-bbbb-bbbbbbbbbbbb"
player_token = 456
steam_id = "76561198000000000"
companion_auth_token = "legacy-plaintext-token"
"#;
        assert!(has_legacy_plaintext_companion_auth_token(raw));
        let cfg = parse_config(raw).expect("legacy plaintext config remains readable");
        assert_eq!(
            cfg.servers[0].companion_auth_token.as_deref(),
            Some("legacy-plaintext-token")
        );

        let rewritten = toml::to_string_pretty(&cfg).expect("legacy token is re-encrypted");
        assert!(!rewritten.contains("legacy-plaintext-token"));
        assert!(rewritten.contains(companion_auth_token::PREFIX));
        assert!(!has_legacy_plaintext_companion_auth_token(&rewritten));
        let loaded = parse_config(&rewritten).expect("encrypted migration output parses");
        assert_eq!(
            loaded.servers[0].companion_auth_token.as_deref(),
            Some("legacy-plaintext-token")
        );
    }

}
