//! Detect the currently selected Rust game server from the newest local game log.
//!
//! The game endpoint is deliberately kept separate from the Rust+ Companion
//! endpoint: app.publicip/app.port can be customized by the server owner and
//! cannot be inferred reliably from a client-side "Connecting" line.

use regex::Regex;
use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedGameServer {
    pub ip: String,
    pub port: u16,
    pub source: String,
    pub confidence: String,
    pub marker_only: bool,
}

#[derive(Debug, Clone)]
struct LogCandidate {
    path: PathBuf,
    modified: SystemTime,
}

pub fn detect_current_game_server() -> Option<DetectedGameServer> {
    let candidates = discover_log_candidates();
    let latest = candidates.first()?;
    let age = SystemTime::now()
        .duration_since(latest.modified)
        .unwrap_or_default();

    // A known running Rust process permits a longer log age (a client can stay
    // connected for hours without writing another connection line). Without a
    // known process, require a very recent log to avoid reusing yesterday's IP.
    let max_age = if known_rust_process_running() {
        Duration::from_secs(36 * 60 * 60)
    } else {
        Duration::from_secs(10 * 60)
    };
    if age > max_age {
        return None;
    }

    let data = std::fs::read(&latest.path).ok()?;
    let tail_offset = data.len().saturating_sub(2 * 1024 * 1024);
    let tail = String::from_utf8_lossy(&data[tail_offset..]);

    let source = if latest
        .path
        .file_name()
        .and_then(|name| name.to_str())
        .map(|name| name.starts_with("client-"))
        .unwrap_or(false)
    {
        "новый Rust/Ferrite client log"
    } else {
        "legacy Rust Player.log"
    };

    parse_log_endpoint(&tail, source)
}

fn parse_log_endpoint(text: &str, source: &str) -> Option<DetectedGameServer> {
    let connection_re = Regex::new(
        r#"(?i)(?:Connected\s+to|Connecting(?:\s+to)?|client\.connect)\s*:?\s*(\d{1,3}(?:\.\d{1,3}){3}):(\d+)"#,
    )
    .ok()?;
    let marker_re = Regex::new(
        r#""serverAddress"\s*:\s*"(\d{1,3}(?:\.\d{1,3}){3}):(\d+)""#,
    )
    .ok()?;
    let disconnect_re = Regex::new(
        r#"(?i)\b(?:disconnect(?:ed|ing)?|on[\s_-]?disconnected|server[\s_-]?disconnected|connection[\s_-]?(?:closed|lost|failed|timed[\s_-]?out)|connection\s+attempt\s+failed|failed\s+to\s+connect|kicked\s+from\s+server)\b"#,
    )
    .ok()?;

    let last_disconnect = disconnect_re
        .find_iter(text)
        .last()
        .map(|found| found.start());

    if let Some(found) = connection_re.captures_iter(text).last() {
        let start = found.get(0)?.start();
        // If a disconnect appears after the last connect event, the game is
        // probably sitting in the menu. Do not return an old server address.
        if last_disconnect.map(|index| index > start).unwrap_or(false) {
            return None;
        }
        let ip = found.get(1)?.as_str().parse::<Ipv4Addr>().ok()?;
        let port = found.get(2)?.as_str().parse::<u16>().ok()?;
        if port == 0 || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
            return None;
        }
        return Some(DetectedGameServer {
            ip: ip.to_string(),
            port,
            source: source.to_string(),
            confidence: "высокая — найдено событие Connecting/Connected".into(),
            marker_only: false,
        });
    }

    // CrashSessionMarker is only a low-confidence fallback. It can describe a
    // crashed/previous session, so it is never silently copied to the Rust+
    // endpoint fields in the UI.
    if let Some(found) = marker_re.captures_iter(text).last() {
        let start = found.get(0)?.start();
        if last_disconnect.map(|index| index > start).unwrap_or(false) {
            return None;
        }
        let ip = found.get(1)?.as_str().parse::<Ipv4Addr>().ok()?;
        let port = found.get(2)?.as_str().parse::<u16>().ok()?;
        if port == 0 || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() {
            return None;
        }
        return Some(DetectedGameServer {
            ip: ip.to_string(),
            port,
            source: format!("{source}, CrashSessionMarker"),
            confidence: "низкая — JSON-маркер; проверьте актуальность адреса".into(),
            marker_only: true,
        });
    }

    None
}

fn discover_log_candidates() -> Vec<LogCandidate> {
    let mut steam_roots = initial_steam_roots();
    let roots_snapshot = steam_roots.clone();
    let vdf_path_re = Regex::new(r#"(?m)"path"\s*"([^"]+)"|"[0-9]+"\s*"([^"]+)""#)
        .expect("static Steam VDF regex");

    for root in roots_snapshot {
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        let Ok(contents) = std::fs::read_to_string(vdf) else {
            continue;
        };
        for captures in vdf_path_re.captures_iter(&contents) {
            let raw = captures
                .get(1)
                .or_else(|| captures.get(2))
                .map(|value| value.as_str());
            if let Some(raw) = raw {
                let normalized = raw.replace("\\\\", "\\");
                let path = PathBuf::from(normalized);
                if path.exists() && !steam_roots.iter().any(|known| known == &path) {
                    steam_roots.push(path);
                }
            }
        }
    }

    let mut candidates = Vec::new();
    let mut seen = Vec::<PathBuf>::new();

    for root in steam_roots {
        let rust_dir = root.join("steamapps").join("common").join("Rust");
        let log_dir = rust_dir.join("local").join("logs");
        if let Ok(entries) = std::fs::read_dir(log_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let is_client_log = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    // The primary client log contains connection events. Its
                    // sibling .stderr.log can be newer but usually has only
                    // error output, so it must not shadow the useful log.
                    .map(|name| {
                        name.starts_with("client-")
                            && name.ends_with(".log")
                            && !name.ends_with(".stderr.log")
                    })
                    .unwrap_or(false);
                if is_client_log {
                    push_candidate(&mut candidates, &mut seen, path);
                }
            }
        }
        push_candidate(&mut candidates, &mut seen, rust_dir.join("Player.log"));
    }

    if let Ok(profile) = std::env::var("USERPROFILE") {
        let low = PathBuf::from(profile)
            .join("AppData")
            .join("LocalLow")
            .join("Facepunch Studios LTD")
            .join("Rust");
        push_candidate(&mut candidates, &mut seen, low.join("Player.log"));
        push_candidate(&mut candidates, &mut seen, low.join("output_log.txt"));
    }

    candidates.sort_by(|a, b| b.modified.cmp(&a.modified));
    candidates
}

fn push_candidate(
    candidates: &mut Vec<LogCandidate>,
    seen: &mut Vec<PathBuf>,
    path: PathBuf,
) {
    if seen.iter().any(|known| known == &path) {
        return;
    }
    let Ok(metadata) = std::fs::metadata(&path) else {
        return;
    };
    let Ok(modified) = metadata.modified() else {
        return;
    };
    if !metadata.is_file() {
        return;
    }
    seen.push(path.clone());
    candidates.push(LogCandidate { path, modified });
}

fn initial_steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();

    if let Ok(path) = std::env::var("ProgramFiles(x86)") {
        roots.push(PathBuf::from(path).join("Steam"));
    }
    if let Ok(path) = std::env::var("ProgramFiles") {
        roots.push(PathBuf::from(path).join("Steam"));
    }
    if let Ok(path) = std::env::var("LOCALAPPDATA") {
        roots.push(PathBuf::from(path).join("Steam"));
    }
    if let Ok(path) = std::env::var("USERPROFILE") {
        let user = PathBuf::from(path);
        roots.push(user.join(".steam").join("steam"));
        roots.push(user.join("AppData").join("Local").join("Steam"));
    }

    #[cfg(windows)]
    roots.extend(steam_roots_from_registry());

    roots.retain(|path| path.exists());
    roots.sort();
    roots.dedup();
    roots
}

#[cfg(windows)]
fn steam_roots_from_registry() -> Vec<PathBuf> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let keys = [
        (r"HKCU\Software\Valve\Steam", "SteamPath"),
        (r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        (r"HKLM\SOFTWARE\Valve\Steam", "InstallPath"),
    ];

    let mut roots = Vec::new();
    for (key, value_name) in keys {
        let Ok(output) = std::process::Command::new("reg")
            .args(["query", key, "/v", value_name])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        else {
            continue;
        };
        if !output.status.success() {
            continue;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        for line in stdout.lines() {
            let Some((_, value)) = line.split_once("REG_SZ") else {
                continue;
            };
            let path = PathBuf::from(value.trim());
            if path.exists() {
                roots.push(path);
            }
        }
    }
    roots
}

#[cfg(windows)]
fn known_rust_process_running() -> bool {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let Ok(output) = std::process::Command::new("tasklist")
        .args(["/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    else {
        return false;
    };

    let stdout = String::from_utf8_lossy(&output.stdout);
    stdout.lines().any(|line| {
        let Some(name) = line.split('"').nth(1) else {
            return false;
        };
        matches!(
            name.to_ascii_lowercase().as_str(),
            "rustclient.exe"
                | "ferrite-client.exe"
                | "rust.exe"
                | "rustgame.exe"
                | "rustclient-win64-shipping.exe"
        )
    })
}

#[cfg(not(windows))]
fn known_rust_process_running() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ferrite_raknet_connection_line() {
        let log = "[EAC] Logging in with Steam ticket...\nConnecting: 195.18.27.204:35000 (Raknet)\n";
        let found = parse_log_endpoint(log, "client log").unwrap();
        assert_eq!(found.ip, "195.18.27.204");
        assert_eq!(found.port, 35000);
        assert!(!found.marker_only);
    }

    #[test]
    fn parses_legacy_connection_formats() {
        for line in [
            "Connecting to 203.0.113.10:28015",
            "Connected to: 203.0.113.11:28016",
            "client.connect 203.0.113.12:28017",
        ] {
            assert!(parse_log_endpoint(line, "legacy").is_some(), "{line}");
        }
    }

    #[test]
    fn most_recent_connection_wins_over_old_marker() {
        let log = concat!(
            r#"{"serverAddress":"195.60.166.148:28018"}"#,
            "\nConnecting: 195.18.27.204:35000 (Raknet)\n"
        );
        let found = parse_log_endpoint(log, "client log").unwrap();
        assert_eq!(found.ip, "195.18.27.204");
        assert_eq!(found.port, 35000);
    }

    #[test]
    fn disconnect_after_connection_prevents_stale_detection() {
        for reason in [
            "Disconnected from server",
            "OnDisconnected",
            "ConnectionTimedOut",
            "Failed to connect to server",
            "ServerDisconnected",
        ] {
            let log = format!("Connecting: 195.18.27.204:35000 (Raknet)\n{reason}\n");
            assert!(parse_log_endpoint(&log, "client log").is_none(), "{reason}");
        }
    }

    #[test]
    fn a_new_connection_after_disconnect_is_detected() {
        let log = concat!(
            "Connecting: 195.18.27.204:35000 (Raknet)\n",
            "Disconnected from server\n",
            "Connecting: 203.0.113.20:28015 (Raknet)\n"
        );
        let found = parse_log_endpoint(log, "client log").unwrap();
        assert_eq!(found.ip, "203.0.113.20");
        assert_eq!(found.port, 28015);
    }

    #[test]
    fn crash_marker_is_low_confidence_only() {
        let log = r#"{"serverAddress":"195.18.27.204:35000"}"#;
        let found = parse_log_endpoint(log, "client log").unwrap();
        assert!(found.marker_only);
        assert!(found.confidence.starts_with("низкая"));
    }

    #[test]
    fn rejects_invalid_addresses_and_ports() {
        assert!(parse_log_endpoint("Connecting: 999.18.27.204:35000", "log").is_none());
        assert!(parse_log_endpoint("Connecting: 195.18.27.204:0", "log").is_none());
    }
}
