//! Player tracker database: persists per-SteamID player records observed via
//! the Rust+ companion protocol.

use std::collections::HashMap;

use anyhow::Context;
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

/// Status-change event produced by [`Tracker::update_player`] on the frame a
/// transition happens.
#[derive(Debug, Clone, PartialEq)]
pub enum TrackerEvent {
    /// The player was observed online for the first time or just came back online.
    CameOnline { steam_id: u64, name: String },
    /// The player just went offline.
    WentOffline { steam_id: u64, name: String },
    /// The player just died (alive -> not alive).
    Died { steam_id: u64, name: String },
}

/// Everything the tracker knows about one player.
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PlayerRecord {
    /// SteamID64 of the player.
    pub steam_id: u64,
    /// Name history, most recent last (max 5 unique names).
    pub names: Vec<String>,
    /// When this player was first observed.
    pub first_seen: Option<DateTime<Local>>,
    /// When this player was last observed.
    pub last_seen: Option<DateTime<Local>>,
    /// Name of the server the player was last seen on.
    pub last_server: Option<String>,
    /// Whether the player is currently online.
    pub online: bool,
    /// How many times the player was seen dying.
    pub death_count: u32,
}

/// Persistent player tracker database.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Tracker {
    /// Players by SteamID64.
    pub players: HashMap<u64, PlayerRecord>,
    /// Last known alive flag per player (in-memory only, used to detect deaths).
    #[serde(skip)]
    alive: HashMap<u64, bool>,
}

impl Tracker {
    /// Inserts or updates a player record.
    ///
    /// Keeps a name history of at most 5 unique names (most recent last;
    /// re-observing a known name moves it to the end), sets `first_seen` only
    /// once, and increments `death_count` when a previously alive player
    /// becomes not alive.
    ///
    /// Returns a [`TrackerEvent`] on the frame where a status transition
    /// happens: `CameOnline` / `WentOffline` when the online flag flips (a
    /// first sighting while online counts as `CameOnline`), or `Died` when
    /// the alive flag flips. `Died` takes precedence if several transitions
    /// happen in the same frame. Returns `None` otherwise.
    pub fn update_player(
        &mut self,
        steam_id: u64,
        name: &str,
        server: &str,
        online: bool,
        alive: bool,
        now: DateTime<Local>,
    ) -> Option<TrackerEvent> {
        // Snapshot the previous state before mutating anything.
        let prev_online = self.players.get(&steam_id).map_or(false, |r| r.online);
        let was_alive = self.alive.get(&steam_id).copied();
        let died = was_alive == Some(true) && !alive;

        // Detect alive -> not alive transitions.
        if died {
            let record = self.players.entry(steam_id).or_default();
            record.death_count = record.death_count.saturating_add(1);
        }
        self.alive.insert(steam_id, alive);

        let record = self.players.entry(steam_id).or_default();
        record.steam_id = steam_id;
        // Name history: unique names only, most recent last, capped at 5.
        if let Some(pos) = record.names.iter().position(|n| n == name) {
            record.names.remove(pos);
        }
        record.names.push(name.to_string());
        if record.names.len() > 5 {
            let drop = record.names.len() - 5;
            record.names.drain(..drop);
        }
        if record.first_seen.is_none() {
            record.first_seen = Some(now);
        }
        record.last_seen = Some(now);
        record.last_server = Some(server.to_string());
        record.online = online;

        if died {
            Some(TrackerEvent::Died {
                steam_id,
                name: name.to_string(),
            })
        } else if online && !prev_online {
            Some(TrackerEvent::CameOnline {
                steam_id,
                name: name.to_string(),
            })
        } else if !online && prev_online {
            Some(TrackerEvent::WentOffline {
                steam_id,
                name: name.to_string(),
            })
        } else {
            None
        }
    }

    /// SteamIDs matching `query` (case-insensitive substring against any known
    /// name of the player), sorted by `steam_id` ascending. An empty or
    /// whitespace-only query matches every player.
    pub fn search(&self, query: &str) -> Vec<u64> {
        let query = query.trim().to_lowercase();
        let mut ids: Vec<u64> = self
            .players
            .iter()
            .filter(|(_, record)| {
                query.is_empty()
                    || record
                        .names
                        .iter()
                        .any(|name| name.to_lowercase().contains(&query))
            })
            .map(|(&steam_id, _)| steam_id)
            .collect();
        ids.sort_unstable();
        ids
    }

    /// SteamIDs sorted by `last_seen` descending (most recent first); players
    /// never seen (`last_seen == None`) go last, then by `steam_id`.
    pub fn sorted_by_last_seen(&self) -> Vec<u64> {
        let mut ids: Vec<u64> = self.players.keys().copied().collect();
        ids.sort_by(|&a, &b| {
            let ka = self.players[&a].last_seen;
            let kb = self.players[&b].last_seen;
            // Reverse order on Some (descending), None always last.
            match (ka, kb) {
                (None, None) => a.cmp(&b),
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(x), Some(y)) => y.cmp(&x).then_with(|| a.cmp(&b)),
            }
        });
        ids
    }

    /// Forgets a player entirely (GUI "stop tracking" button).
    ///
    /// Also clears the in-memory alive flag so a re-added player does not
    /// produce a spurious `Died` event.
    pub fn remove_player(&mut self, steam_id: u64) {
        self.players.remove(&steam_id);
        self.alive.remove(&steam_id);
    }

    /// Steam community profile URL for a SteamID64.
    pub fn steam_profile_url(steam_id: u64) -> String {
        format!("https://steamcommunity.com/profiles/{steam_id}")
    }

    /// Saves the tracker database as pretty JSON.
    ///
    /// # Errors
    /// Returns an error when serialization or writing fails.
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(self).context("serialize tracker database")?;
        std::fs::write(path, json)
            .with_context(|| format!("write tracker database to {}", path.display()))?;
        Ok(())
    }

    /// Loads a tracker database from pretty JSON.
    ///
    /// # Errors
    /// Returns an error when reading or deserialization fails.
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)
            .with_context(|| format!("read tracker database from {}", path.display()))?;
        let tracker: Tracker =
            serde_json::from_str(&raw).context("parse tracker database JSON")?;
        Ok(tracker)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Local> {
        Local::now()
    }

    #[test]
    fn name_history_keeps_last_five_unique() {
        let mut tracker = Tracker::default();
        let t = now();
        for i in 0..7 {
            tracker.update_player(1, &format!("name{i}"), "server", true, true, t);
        }
        let record = &tracker.players[&1];
        assert_eq!(record.names.len(), 5);
        assert_eq!(record.names.first().map(String::as_str), Some("name2"));
        assert_eq!(record.names.last().map(String::as_str), Some("name6"));
    }

    #[test]
    fn name_history_deduplicates_and_moves_recent_last() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(1, "alice", "server", true, true, t);
        tracker.update_player(1, "bob", "server", true, true, t);
        tracker.update_player(1, "alice", "server", true, true, t);
        let record = &tracker.players[&1];
        assert_eq!(
            record.names,
            vec!["bob".to_string(), "alice".to_string()]
        );
    }

    #[test]
    fn death_count_increments_on_alive_to_dead_transition() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(1, "alice", "server", true, true, t);
        tracker.update_player(1, "alice", "server", true, true, t);
        assert_eq!(tracker.players[&1].death_count, 0);
        tracker.update_player(1, "alice", "server", true, false, t);
        assert_eq!(tracker.players[&1].death_count, 1);
        // Still dead: no double counting.
        tracker.update_player(1, "alice", "server", true, false, t);
        assert_eq!(tracker.players[&1].death_count, 1);
        // Revive then die again.
        tracker.update_player(1, "alice", "server", true, true, t);
        tracker.update_player(1, "alice", "server", true, false, t);
        assert_eq!(tracker.players[&1].death_count, 2);
    }

    #[test]
    fn first_seen_set_once_and_last_seen_updated() {
        let mut tracker = Tracker::default();
        let first = now();
        let later = first + chrono::Duration::minutes(10);
        tracker.update_player(1, "alice", "server A", true, true, first);
        tracker.update_player(1, "alice", "server B", false, true, later);
        let record = &tracker.players[&1];
        assert_eq!(record.first_seen, Some(first));
        assert_eq!(record.last_seen, Some(later));
        assert_eq!(record.last_server.as_deref(), Some("server B"));
        assert!(!record.online);
    }

    #[test]
    fn came_online_event_on_first_sighting_and_reconnect() {
        let mut tracker = Tracker::default();
        let t = now();
        // First sighting while online counts as CameOnline.
        let ev = tracker.update_player(1, "alice", "server", true, true, t);
        assert_eq!(
            ev,
            Some(TrackerEvent::CameOnline {
                steam_id: 1,
                name: "alice".into()
            })
        );
        // No change -> no event.
        assert_eq!(
            tracker.update_player(1, "alice", "server", true, true, t),
            None
        );
        // Offline then online again -> CameOnline.
        tracker.update_player(1, "alice", "server", false, true, t);
        assert!(matches!(
            tracker.update_player(1, "alice", "server", true, true, t),
            Some(TrackerEvent::CameOnline { .. })
        ));
    }

    #[test]
    fn went_offline_event_on_online_to_offline() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(1, "alice", "server", true, true, t);
        let ev = tracker.update_player(1, "alice", "server", false, true, t);
        assert_eq!(
            ev,
            Some(TrackerEvent::WentOffline {
                steam_id: 1,
                name: "alice".into()
            })
        );
        // Still offline -> no event.
        assert_eq!(
            tracker.update_player(1, "alice", "server", false, true, t),
            None
        );
    }

    #[test]
    fn died_event_on_alive_to_dead_transition() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(1, "alice", "server", true, true, t);
        let ev = tracker.update_player(1, "alice", "server", true, false, t);
        assert_eq!(
            ev,
            Some(TrackerEvent::Died {
                steam_id: 1,
                name: "alice".into()
            })
        );
        assert_eq!(tracker.players[&1].death_count, 1);
        // Still dead -> no repeated event.
        assert_eq!(
            tracker.update_player(1, "alice", "server", true, false, t),
            None
        );
        // Death reported even if the player also went offline in the same
        // frame: Died takes precedence over WentOffline.
        tracker.update_player(1, "alice", "server", true, true, t);
        assert!(matches!(
            tracker.update_player(1, "alice", "server", false, false, t),
            Some(TrackerEvent::Died { .. })
        ));
    }

    #[test]
    fn search_matches_any_known_name_case_insensitive() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(3, "Alice", "server", true, true, t);
        tracker.update_player(1, "Bob", "server", true, true, t);
        tracker.update_player(2, "bobby", "server", true, true, t);
        tracker.update_player(4, "carol", "server", true, true, t);
        // bob finds Bob and bobby (history of #3 renamed below).
        assert_eq!(tracker.search("BOB"), vec![1, 2]);
        // Search hits a name from history, not just the most recent one.
        tracker.update_player(3, "alice2", "server", true, true, t);
        assert_eq!(tracker.search("alice"), vec![3]);
        // Empty / whitespace query returns everyone, sorted by steam_id.
        assert_eq!(tracker.search(""), vec![1, 2, 3, 4]);
        assert_eq!(tracker.search("   "), vec![1, 2, 3, 4]);
        // No match.
        assert_eq!(tracker.search("zzz"), Vec::<u64>::new());
    }

    #[test]
    fn sorted_by_last_seen_descends_with_none_last() {
        let mut tracker = Tracker::default();
        let base = now();
        tracker.update_player(1, "a", "server", true, true, base);
        tracker.update_player(2, "b", "server", true, true, base + chrono::Duration::minutes(30));
        tracker.update_player(3, "c", "server", true, true, base + chrono::Duration::minutes(10));
        // Player 4 is in the map but has never been seen (last_seen = None).
        tracker.players.entry(4).or_default();
        assert_eq!(tracker.sorted_by_last_seen(), vec![2, 3, 1, 4]);
        // Ties (equal last_seen) break by steam_id ascending.
        tracker.update_player(0, "d", "server", true, true, base);
        assert_eq!(tracker.sorted_by_last_seen(), vec![2, 3, 0, 1, 4]);
    }

    #[test]
    fn remove_player_forgets_everything() {
        let mut tracker = Tracker::default();
        let t = now();
        tracker.update_player(1, "alice", "server", true, false, t);
        tracker.remove_player(1);
        assert!(!tracker.players.contains_key(&1));
        // Re-adding the player starts fresh: no death event from the old
        // alive=false state, death_count back to zero.
        let ev = tracker.update_player(1, "alice", "server", true, false, t);
        assert!(matches!(ev, Some(TrackerEvent::CameOnline { .. })));
        assert_eq!(tracker.players[&1].death_count, 0);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join("rustcopilotpro_tracker_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tracker.json");

        let mut tracker = Tracker::default();
        tracker.update_player(76561197960287930, "wheatley", "outpost", true, true, now());
        tracker.save(&path).unwrap();
        let loaded = Tracker::load(&path).unwrap();
        assert_eq!(loaded.players[&76561197960287930].names, vec!["wheatley"]);
        assert_eq!(
            Tracker::steam_profile_url(76561197960287930),
            "https://steamcommunity.com/profiles/76561197960287930"
        );
        std::fs::remove_file(&path).ok();
    }
}
