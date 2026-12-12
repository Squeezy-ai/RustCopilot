use anyhow::Context;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Игровые твики: правка `Rust/cfg/client.cfg` (громкость шагов, видимость ночью).
/// Никаких модификаций игры — только официально поддерживаемые клиентские cvar'ы.

/// Вероятные корни Steam (Program Files + библиотеки на других дисках).
fn steam_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(pf) = std::env::var("ProgramFiles(x86)") {
        roots.push(PathBuf::from(pf).join("Steam"));
    }
    for d in ["C", "D", "E", "F", "G"] {
        roots.push(PathBuf::from(format!("{d}:\\SteamLibrary")));
        roots.push(PathBuf::from(format!("{d}:\\Steam")));
    }
    roots
}

/// Ищет `client.cfg` установленного Rust по всем библиотекам Steam.
pub fn find_rust_cfg() -> Option<PathBuf> {
    for root in steam_roots() {
        let mut dirs = vec![root.clone()];
        let vdf = root.join("steamapps").join("libraryfolders.vdf");
        if let Ok(text) = std::fs::read_to_string(&vdf) {
            for line in text.lines() {
                let t = line.trim();
                if let Some(rest) = t.strip_prefix("\"path\"") {
                    let p = rest
                        .trim()
                        .trim_start_matches('"')
                        .trim_end_matches('"')
                        .replace("\\\\", "\\");
                    if !p.is_empty() {
                        dirs.push(PathBuf::from(p));
                    }
                }
            }
        }
        for d in dirs {
            let cfg = d
                .join("steamapps")
                .join("common")
                .join("Rust")
                .join("cfg")
                .join("client.cfg");
            if cfg.exists() {
                return Some(cfg);
            }
        }
    }
    None
}

/// Значение cvar'а из текста конфига (значения хранятся в кавычках).
pub fn get_value(text: &str, key: &str) -> Option<String> {
    let prefix = format!("{key} ");
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(&prefix) {
            let v = rest.trim().trim_matches('"');
            return Some(v.to_string());
        }
    }
    None
}

/// Числовое значение cvar'а (None, если нет или не число).
pub fn get_f32(text: &str, key: &str) -> Option<f32> {
    get_value(text, key).and_then(|v| v.parse().ok())
}

/// Флаг-значение cvar'а ("True"/"False").
pub fn get_bool(text: &str, key: &str) -> bool {
    get_value(text, key).map(|v| v.eq_ignore_ascii_case("true")).unwrap_or(false)
}

/// Устанавливает cvar (замена строки или добавление в конец).
pub fn set_value(text: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key} ");
    let newline = format!("{key} \"{value}\"");
    let mut found = false;
    let mut out: Vec<&str> = Vec::new();
    for line in text.lines() {
        if line.starts_with(&prefix) {
            out.push(&newline);
            found = true;
        } else {
            out.push(line);
        }
    }
    if !found {
        out.push(&newline);
    }
    let mut s = out.join("\n");
    if !s.ends_with('\n') {
        s.push('\n');
    }
    s
}

/// Каталог cfg-папки Rust для указанного client.cfg.
pub fn cfg_dir(path: &PathBuf) -> PathBuf {
    path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

/// Каталог для резервной копии с меткой времени (создаётся один раз за сессию правок).
pub fn backup_path(path: &PathBuf) -> PathBuf {
    cfg_dir(path).join("client.cfg.rustcopilot_backup.cfg")
}

/// Создаёт резервную копию, если её ещё нет; возвращает путь копии.
pub fn backup_once(path: &PathBuf) -> anyhow::Result<PathBuf> {
    let bak = backup_path(path);
    if !bak.exists() {
        std::fs::copy(path, &bak).with_context(|| format!("backup {} -> {}", path.display(), bak.display()))?;
    }
    Ok(bak)
}

/// Восстанавливает резервную копию, если она есть.
pub fn restore_backup(path: &PathBuf) -> anyhow::Result<bool> {
    let bak = backup_path(path);
    if bak.exists() {
        std::fs::copy(&bak, path).with_context(|| format!("restore {} -> {}", bak.display(), path.display()))?;
        Ok(true)
    } else {
        Ok(false)
    }
}

/// Путь к файлу, где храним пользовательский путь до Rust (если автопоиск не сработал).
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct TweakCfg {
    pub rust_dir: Option<String>,
}

impl TweakCfg {
    pub fn load(path: &std::path::Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).ok();
        }
        let s = serde_json::to_string_pretty(self)?;
        std::fs::write(path, s).with_context(|| format!("write {}", path.display()))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: &str = "audio.master \"0.5\"\naudio.game \"0.76\"\neffects.bloom \"False\"\n";

    #[test]
    fn get_value_reads_quoted() {
        assert_eq!(get_value(CFG, "audio.game"), Some("0.76".into()));
        assert_eq!(get_f32(CFG, "audio.game"), Some(0.76));
        assert!(!get_bool(CFG, "effects.bloom"));
        assert_eq!(get_value(CFG, "missing.key"), None);
    }

    #[test]
    fn get_value_does_not_match_prefix_of_other_key() {
        // audio.master не должен совпасть с audio.mastervolume
        let cfg = "audio.mastervolume \"1\"\naudio.master \"0.5\"\n";
        assert_eq!(get_value(cfg, "audio.master"), Some("0.5".into()));
        assert_eq!(get_value(cfg, "audio.mastervolume"), Some("1".into()));
    }

    #[test]
    fn set_value_replaces_and_appends() {
        let s = set_value(CFG, "audio.game", "1.2");
        assert_eq!(get_value(&s, "audio.game"), Some("1.2".into()));
        assert_eq!(get_value(&s, "audio.master"), Some("0.5".into()));
        let s = set_value(&s, "effects.vignet", "False");
        assert_eq!(get_value(&s, "effects.vignet"), Some("False".into()));
        assert!(s.lines().count() == CFG.lines().count() + 1);
    }

    #[test]
    fn set_value_keeps_single_entry() {
        let s = set_value(CFG, "audio.game", "2");
        let s = set_value(&s, "audio.game", "1.5");
        assert_eq!(s.matches("audio.game").count(), 1);
    }
}
