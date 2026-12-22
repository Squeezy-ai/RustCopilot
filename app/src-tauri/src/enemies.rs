//! Трекер врагов: определение игрока по SteamID64 или ссылке BattleMetrics,
//! опрос статуса (Steam XML, резерв — BattleMetrics JSON) и события
//! смены состояния (порт `resolve_player_universal`).

use std::collections::HashMap;

use anyhow::anyhow;

/// Текущий статус игрока.
#[derive(Clone, Debug)]
pub struct EnemyStatus {
    pub steam_id: u64,
    pub nickname: String,
    /// `online` / `offline` / другой сырой статус источника.
    pub online_state: String,
    /// Название игры, если игрок сейчас в игре.
    pub game_name: Option<String>,
    /// Сырое статусное сообщение Steam.
    pub state_message: Option<String>,
    /// Сервер, если известно (BattleMetrics).
    pub server_name: Option<String>,
    /// Ссылка на профиль BattleMetrics, если источник — BM.
    pub bm_url: Option<String>,
    // ---- данные для досье (Steam; пустые, если недоступны) ----
    pub vac_banned: bool,
    pub member_since: String,
    pub realname: String,
    pub location: String,
    pub avatar: String,
}

impl EnemyStatus {
    /// «В сети» = online или in-game.
    pub fn is_online(&self) -> bool {
        self.online_state.eq_ignore_ascii_case("online")
            || self.online_state.eq_ignore_ascii_case("in-game")
    }
}

/// Событие смены состояния отслеживаемого врага.
#[derive(Clone, Debug, PartialEq)]
pub enum EnemyEvent {
    CameOnline {
        steam_id: u64,
        nickname: String,
    },
    /// Игрок сменил сервер, оставаясь онлайн.
    ServerChanged {
        steam_id: u64,
        nickname: String,
        server: String,
    },
    WentOffline {
        steam_id: u64,
        nickname: String,
    },
}

const USER_AGENT: &str = "RustCopilot/1.0";
/// Минимальный возможный SteamID64; всё, что меньше, — id BattleMetrics.
const MIN_STEAM_ID64: u64 = 76_561_197_960_265_728;

/// Разбирает ввод пользователя: 17-значный SteamID64 или ссылка
/// `https://battlemetrics.com/players/{id}` (возвращает BM id как число).
pub fn parse_player_input(input: &str) -> Option<u64> {
    let s = input.trim();
    const BM_PREFIXES: &[&str] = &[
        "https://battlemetrics.com/players/",
        "https://www.battlemetrics.com/players/",
        "http://battlemetrics.com/players/",
        "http://www.battlemetrics.com/players/",
    ];
    if let Some(rest) = BM_PREFIXES.iter().find_map(|p| s.strip_prefix(p)) {
        // Обрезаем хвост до следующего `/`, `?` или `#`.
        let id_str: String = rest
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        return id_str.parse::<u64>().ok();
    }
    if s.len() == 17 && s.chars().all(|c| c.is_ascii_digit()) {
        return s.parse::<u64>().ok();
    }
    None
}

/// Похоже ли число на id BattleMetrics, а не на SteamID64.
fn looks_like_bm_id(id: u64) -> bool {
    id < MIN_STEAM_ID64
}

/// Достаёт текст между `<tag>` и `</tag>` (без regex), снимая CDATA-обёртку —
/// Steam оборачивает значения в `<![CDATA[...]]>`.
fn extract_tag(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = start + xml[start..].find(&close)?;
    let mut inner = xml[start..end].trim().to_string();
    if let Some(rest) = inner.strip_prefix("<![CDATA[") {
        inner = rest.strip_suffix("]]>").unwrap_or(rest).to_string();
    }
    Some(inner.trim().to_string())
}

/// Статус со Steam-профиля (публичные поля; у приватных профиля часть пустая).
async fn resolve_steam(client: &reqwest::Client, steam_id: u64) -> anyhow::Result<EnemyStatus> {
    // Без параметра t: с t=1 Steam отдаёт урезанный профиль без информации об игре.
    let url = format!("https://steamcommunity.com/profiles/{steam_id}?xml=1");
    let xml = client.get(&url).send().await?.error_for_status()?.text().await?;
    // Пустой <steamID> (скрытый/несуществующий профиль) считаем ошибкой.
    let nickname = extract_tag(&xml, "steamID")
        .filter(|n| !n.is_empty())
        .ok_or_else(|| anyhow!("профиль Steam не найден или скрыт"))?;
    let online_state = extract_tag(&xml, "onlineState").unwrap_or_else(|| "unknown".into());
    let vac_banned = extract_tag(&xml, "vacBanned").as_deref() == Some("1");
    let member_since = extract_tag(&xml, "memberSince").unwrap_or_default();
    let realname = extract_tag(&xml, "realname").unwrap_or_default();
    let location = extract_tag(&xml, "location").unwrap_or_default();
    let avatar = extract_tag(&xml, "avatarFull").unwrap_or_default();
    // gameName вложен в <inGameInfo>.
    let mut game_name = xml
        .find("<inGameInfo>")
        .and_then(|pos| extract_tag(&xml[pos..], "gameName"))
        .filter(|g| !g.is_empty());
    let state_message = extract_tag(&xml, "stateMessage");
    // Фолбэк: игра может быть видна только в stateMessage («In-Game<br />Rust»).
    if game_name.is_none() {
        if let Some(msg) = &state_message {
            let cleaned = msg
                .replace("<br />", " ")
                .replace("<br>", " ")
                .replace("<br/>", " ");
            let mut cleaned = strip_tags(&cleaned).trim().to_string();
            // «In-Game Rust» -> «Rust»
            if let Some(rest) = cleaned.strip_prefix("In-Game") {
                cleaned = rest.trim().to_string();
            }
            if !cleaned.is_empty() && !cleaned.eq_ignore_ascii_case("online") {
                game_name = Some(cleaned);
            }
        }
    }
    Ok(EnemyStatus {
        steam_id,
        nickname,
        online_state,
        game_name,
        state_message,
        server_name: None,
        bm_url: None,
        vac_banned,
        member_since,
        realname,
        location,
        avatar,
    })
}

/// Убирает HTML-теги из строки.
fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

/// Статус с BattleMetrics (работает и для приватных Steam-профилей).
async fn resolve_battlemetrics(
    client: &reqwest::Client,
    bm_id: u64,
) -> anyhow::Result<EnemyStatus> {
    let url = format!("https://battlemetrics.com/players/{bm_id}?include=server");
    let json: serde_json::Value = client
        .get(&url)
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let data = json
        .get("data")
        .and_then(|d| d.get("attributes"))
        .ok_or_else(|| anyhow!("BattleMetrics: нет data.attributes"))?;
    let nickname = data
        .get("nickname")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("BattleMetrics: игрок не найден"))?
        .to_string();
    let online_state = data
        .get("status")
        .and_then(|v| v.as_str())
        .unwrap_or("unknown")
        .to_string();
    // Сервер ищем в included[] среди объектов type == "server".
    let server_name = json
        .get("included")
        .and_then(|inc| inc.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|item| item.get("type").and_then(|t| t.as_str()) == Some("server"))
                .and_then(|item| {
                    item.pointer("/attributes/name")
                        .and_then(|n| n.as_str())
                        .map(str::to_string)
                })
        });
    Ok(EnemyStatus {
        steam_id: bm_id,
        nickname,
        online_state,
        game_name: None,
        state_message: None,
        server_name,
        bm_url: Some(format!("https://battlemetrics.com/players/{bm_id}")),
        vac_banned: false,
        member_since: String::new(),
        realname: String::new(),
        location: String::new(),
        avatar: String::new(),
    })
}

/// Определяет статус игрока: сначала Steam XML, при неудаче (профиль скрыт /
/// не найден) и если id похож на BattleMetrics — BM API.
///
/// # Errors
/// Возвращает ошибку с понятным сообщением, если игрок не найден ни в одном
/// источнике.
pub async fn resolve(steam_or_bm_id: u64) -> anyhow::Result<EnemyStatus> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .build()
        .map_err(|e| anyhow!("не удалось создать HTTP-клиент: {e}"))?;
    match resolve_steam(&client, steam_or_bm_id).await {
        Ok(status) => Ok(status),
        Err(_steam_err) if looks_like_bm_id(steam_or_bm_id) => {
            resolve_battlemetrics(&client, steam_or_bm_id).await.map_err(|bm_err| {
                anyhow!(
                    "Игрок не найден. Проверьте SteamID64 или ссылку BattleMetrics ({bm_err})"
                )
            })
        }
        Err(steam_err) => Err(anyhow!(
            "Игрок не найден. Проверьте SteamID64 или ссылку BattleMetrics ({steam_err})"
        )),
    }
}

/// Чистая функция сравнения состояний: по предыдущему состоянию
/// (`None` = игрок добавлен только что) и новому возвращает событие
/// и состояние для сохранения. Вызывается и из [`EnemyWatcher::poll_once`],
/// и из тестов.
pub fn diff_states(
    steam_id: u64,
    nickname: &str,
    prev: Option<&(bool, Option<String>)>,
    online: bool,
    server: Option<&str>,
) -> (Option<EnemyEvent>, (bool, Option<String>)) {
    let new_state = (online, server.map(str::to_string));
    let event = match prev {
        // Первое добавление — просто фиксация, без события.
        None => None,
        Some((prev_online, prev_server)) => {
            if *prev_online && !online {
                Some(EnemyEvent::WentOffline {
                    steam_id,
                    nickname: nickname.to_string(),
                })
            } else if !*prev_online && online {
                Some(EnemyEvent::CameOnline {
                    steam_id,
                    nickname: nickname.to_string(),
                })
            } else if *prev_online && online {
                // ServerChanged только когда оба сервера известны и различаются.
                match (prev_server.as_deref(), server) {
                    (Some(old), Some(new)) if old != new => Some(EnemyEvent::ServerChanged {
                        steam_id,
                        nickname: nickname.to_string(),
                        server: new.to_string(),
                    }),
                    _ => None,
                }
            } else {
                None
            }
        }
    };
    (event, new_state)
}

/// Отслеживает список врагов и при опросе формирует события смены состояния.
#[derive(Debug, Default)]
pub struct EnemyWatcher {
    tracked: Vec<u64>,
    /// Последнее известное состояние: (онлайн, сервер).
    states: HashMap<u64, (bool, Option<String>)>,
}

impl EnemyWatcher {
    /// Добавляет игрока в отслеживание (повторный вызов — no-op).
    pub fn track(&mut self, id: u64) {
        if !self.tracked.contains(&id) {
            self.tracked.push(id);
        }
    }

    /// Убирает игрока из отслеживания вместе с его состоянием.
    pub fn untrack(&mut self, id: u64) {
        self.tracked.retain(|&t| t != id);
        self.states.remove(&id);
    }

    /// Текущий список отслеживаемых id.
    pub fn tracked(&self) -> &[u64] {
        &self.tracked
    }

    /// Опрашивает каждого отслеживаемого игрока раз в вызов, сравнивает
    /// статусы и возвращает события. При ошибке сети состояние игрока
    /// сохраняется прежним (событие не формируется).
    pub async fn poll_once(&mut self) -> Vec<EnemyEvent> {
        let mut events = Vec::new();
        for &id in &self.tracked {
            let Ok(status) = resolve(id).await else {
                continue;
            };
            let online = status.is_online();
            let prev = self.states.get(&id).cloned();
            let (event, new_state) =
                diff_states(id, &status.nickname, prev.as_ref(), online, status.server_name.as_deref());
            if let Some(event) = event {
                events.push(event);
            }
            self.states.insert(id, new_state);
        }
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_tag_unwraps_cdata() {
        let xml = r#"<response><steamID><![CDATA[Squeezy]]></steamID><onlineState>online</onlineState></response>"#;
        assert_eq!(extract_tag(xml, "steamID").as_deref(), Some("Squeezy"));
        assert_eq!(extract_tag(xml, "onlineState").as_deref(), Some("online"));
        assert_eq!(extract_tag(xml, "missing"), None);
    }

    #[test]
    fn strip_tags_removes_html() {
        assert_eq!(strip_tags("In-Game<br />Rust"), "In-GameRust");
        assert_eq!(strip_tags("plain"), "plain");
    }

    #[test]
    fn parses_steam_id64() {
        assert_eq!(parse_player_input("76561197960287930"), Some(76561197960287930));
        assert_eq!(parse_player_input(" 76561198000000001 "), Some(76561198000000001));
    }

    #[test]
    fn parses_battlemetrics_link() {
        assert_eq!(parse_player_input("https://battlemetrics.com/players/1234567"), Some(1234567));
        // С хвостом: слэш, query, якорь.
        assert_eq!(
            parse_player_input("https://battlemetrics.com/players/42/servers"),
            Some(42)
        );
        assert_eq!(
            parse_player_input("https://battlemetrics.com/players/7654321?include=server"),
            Some(7654321)
        );
        // Разные формы ссылки: www и http.
        assert_eq!(
            parse_player_input("https://www.battlemetrics.com/players/987654"),
            Some(987654)
        );
        assert_eq!(
            parse_player_input("http://battlemetrics.com/players/321"),
            Some(321)
        );
        // Ссылка не с той страницы.
        assert_eq!(parse_player_input("https://battlemetrics.com/servers/1"), None);
    }

    #[test]
    fn rejects_garbage_input() {
        assert_eq!(parse_player_input(""), None);
        assert_eq!(parse_player_input("hello"), None);
        // Не 17 цифр.
        assert_eq!(parse_player_input("12345"), None);
        assert_eq!(parse_player_input("76561197960287930123"), None);
        // Цифры с мусором.
        assert_eq!(parse_player_input("76561197x60287930"), None);
        assert_eq!(parse_player_input("https://battlemetrics.com/players/"), None);
    }

    fn state(online: bool, server: Option<&str>) -> (bool, Option<String>) {
        (online, server.map(str::to_string))
    }

    #[test]
    fn diff_first_observation_has_no_event() {
        let (event, new) = diff_states(1, "enemy", None, true, Some("Outpost 10x"));
        assert_eq!(event, None);
        assert_eq!(new, state(true, Some("Outpost 10x")));
    }

    #[test]
    fn diff_came_online_only_after_known_offline() {
        let prev = state(false, None);
        let (event, _) = diff_states(1, "enemy", Some(&prev), true, None);
        assert_eq!(
            event,
            Some(EnemyEvent::CameOnline {
                steam_id: 1,
                nickname: "enemy".into()
            })
        );
    }

    #[test]
    fn diff_went_offline_and_no_repeats() {
        let prev = state(true, Some("Server A"));
        let (event, _) = diff_states(1, "enemy", Some(&prev), false, None);
        assert_eq!(
            event,
            Some(EnemyEvent::WentOffline {
                steam_id: 1,
                nickname: "enemy".into()
            })
        );
        // Остался офлайн — события нет.
        let prev = state(false, None);
        let (event, _) = diff_states(1, "enemy", Some(&prev), false, None);
        assert_eq!(event, None);
    }

    #[test]
    fn diff_server_changed_while_online() {
        let prev = state(true, Some("Server A"));
        let (event, new) = diff_states(1, "enemy", Some(&prev), true, Some("Server B"));
        assert_eq!(
            event,
            Some(EnemyEvent::ServerChanged {
                steam_id: 1,
                nickname: "enemy".into(),
                server: "Server B".into()
            })
        );
        assert_eq!(new, state(true, Some("Server B")));
        // Тот же сервер — события нет.
        let (event, _) = diff_states(1, "enemy", Some(&prev), true, Some("Server A"));
        assert_eq!(event, None);
        // Неизвестный сервер (Steam-источник) — события нет.
        let (event, _) = diff_states(1, "enemy", Some(&prev), true, None);
        assert_eq!(event, None);
    }

    #[test]
    fn watcher_track_untrack() {
        let mut w = EnemyWatcher::default();
        w.track(42);
        w.track(42); // no-op
        w.track(7);
        assert_eq!(w.tracked(), &[42, 7]);
        w.untrack(42);
        assert_eq!(w.tracked(), &[7]);
        w.untrack(999); // no-op
        assert_eq!(w.tracked(), &[7]);
    }

    #[test]
    fn looks_like_bm_id_distinguishes_ranges() {
        assert!(looks_like_bm_id(1_000_000));
        assert!(!looks_like_bm_id(76561197960287930));
    }

    #[test]
    fn extract_tag_finds_nested_and_missing() {
        let xml = "<profile><steamID>Grief</steamID><onlineState>online</onlineState>\
                   <inGameInfo><gameName>Rust</gameName></inGameInfo></profile>";
        assert_eq!(extract_tag(xml, "steamID").as_deref(), Some("Grief"));
        assert_eq!(extract_tag(xml, "onlineState").as_deref(), Some("online"));
        let pos = xml.find("<inGameInfo>").unwrap();
        assert_eq!(extract_tag(&xml[pos..], "gameName").as_deref(), Some("Rust"));
        assert_eq!(extract_tag(xml, "stateMessage"), None);
        assert_eq!(extract_tag(xml, "missing"), None);
    }
}
