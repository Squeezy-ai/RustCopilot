//! In-game event timers (cargo ship, patrol helicopter, CH-47, raid explosions
//! and user-defined countdowns).

use chrono::{DateTime, Duration, Local};

/// Kind of a tracked timer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TimerKind {
    /// User-defined countdown.
    Custom,
    /// Cargo Ship circling the map.
    CargoShip,
    /// Patrol Helicopter.
    PatrolHeli,
    /// CH-47 Chinook (crate drop).
    Ch47,
    /// Explosion marker (possible raid).
    Explosion,
}

impl TimerKind {
    /// Display label for the UI.
    pub fn label(&self) -> &'static str {
        match self {
            TimerKind::Custom => "Timer",
            TimerKind::CargoShip => "Cargo Ship",
            TimerKind::PatrolHeli => "Patrol Helicopter",
            TimerKind::Ch47 => "CH-47",
            TimerKind::Explosion => "Explosion (Raid?)",
        }
    }
}

/// One tracked timer entry.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TimerItem {
    /// Unique id (UUID v4) of the timer.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Kind of the timer.
    pub kind: TimerKind,
    /// When the timer ends, if known.
    pub ends_at: Option<DateTime<Local>>,
    /// When the timer was first observed / created.
    pub first_seen: DateTime<Local>,
    /// External entity id from the Rust+ companion protocol (0 for custom timers).
    pub external_id: u32,
}

/// Collection of tracked timers.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Timers {
    pub items: Vec<TimerItem>,
}

/// Grace period (in minutes) after `ends_at` before an event timer is dropped.
const EVENT_GRACE_MINUTES: i64 = 30;

impl Timers {
    /// Adds a custom countdown timer that ends `minutes` from now.
    pub fn add_custom(&mut self, name: String, minutes: f64) {
        let now = Local::now();
        let ends_at = now + Duration::milliseconds((minutes * 60_000.0).round() as i64);
        self.items.push(TimerItem {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            kind: TimerKind::Custom,
            ends_at: Some(ends_at),
            first_seen: now,
            external_id: 0,
        });
    }

    /// Removes the timer with the given id, if present.
    pub fn remove(&mut self, id: &str) {
        self.items.retain(|item| item.id != id);
    }

    /// Observes an external event (marker / entity) and upserts its timer.
    ///
    /// If a timer with the same `kind` + `external_id` already exists, only its
    /// `first_seen` is refreshed; otherwise a new timer is created with
    /// `ends_at = now + expected_duration(kind)`.
    ///
    /// NOTE: the expected durations below are rough despawn estimates, not
    /// exact game values.
    pub fn observe_event(&mut self, kind: TimerKind, external_id: u32, now: DateTime<Local>) {
        if let Some(item) = self
            .items
            .iter_mut()
            .find(|i| i.kind == kind && i.external_id == external_id)
        {
            item.first_seen = now;
            return;
        }
        self.items.push(TimerItem {
            id: uuid::Uuid::new_v4().to_string(),
            name: kind.label().to_string(),
            kind,
            ends_at: Some(now + expected_duration(kind)),
            first_seen: now,
            external_id,
        });
    }

    /// Drops finished timers.
    ///
    /// Custom timers are removed immediately once `ends_at` has passed; event
    /// timers are kept for an extra 30 minute grace period before removal.
    pub fn expire_finished(&mut self, now: DateTime<Local>) {
        self.items.retain(|item| match item.ends_at {
            None => true,
            Some(ends_at) => match item.kind {
                TimerKind::Custom => now <= ends_at,
                _ => now <= ends_at + Duration::minutes(EVENT_GRACE_MINUTES),
            },
        });
    }

    /// Returns currently running timers (ends in the future), sorted by
    /// `ends_at` ascending (soonest first).
    pub fn active(&self, now: DateTime<Local>) -> Vec<&TimerItem> {
        let mut active: Vec<&TimerItem> = self
            .items
            .iter()
            .filter(|item| item.ends_at.map_or(false, |ends_at| ends_at > now))
            .collect();
        active.sort_by_key(|item| item.ends_at);
        active
    }

    /// Saves the timers as pretty JSON so they survive an app restart.
    ///
    /// # Errors
    /// Returns an error when serialization or writing fails.
    pub fn save(&self, path: &std::path::Path) -> anyhow::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| anyhow::anyhow!("serialize timers: {e}"))?;
        std::fs::write(path, json)
            .map_err(|e| anyhow::anyhow!("write timers to {}: {e}", path.display()))?;
        Ok(())
    }

    /// Loads timers from pretty JSON.
    ///
    /// # Errors
    /// Returns an error when reading or deserialization fails.
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string(path)
            .map_err(|e| anyhow::anyhow!("read timers from {}: {e}", path.display()))?;
        serde_json::from_str(&raw).map_err(|e| anyhow::anyhow!("parse timers JSON: {e}"))
    }
}

/// Rough expected duration of an event, used as the initial `ends_at`
/// estimate. These are approximations, not exact game values.
fn expected_duration(kind: TimerKind) -> Duration {
    let minutes = match kind {
        TimerKind::CargoShip => 180,
        TimerKind::PatrolHeli => 40,
        TimerKind::Ch47 => 15,
        TimerKind::Explosion => 10,
        TimerKind::Custom => 0,
    };
    Duration::minutes(minutes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(minute: i64) -> DateTime<Local> {
        Local::now() + Duration::minutes(minute)
    }

    #[test]
    fn observe_event_creates_new_timer() {
        let now = at(0);
        let mut timers = Timers::default();
        timers.observe_event(TimerKind::CargoShip, 1234, now);
        assert_eq!(timers.items.len(), 1);
        let item = &timers.items[0];
        assert_eq!(item.kind, TimerKind::CargoShip);
        assert_eq!(item.external_id, 1234);
        assert_eq!(item.ends_at, Some(now + Duration::minutes(180)));
        assert_eq!(item.first_seen, now);
    }

    #[test]
    fn observe_event_upserts_existing() {
        let mut timers = Timers::default();
        let t0 = at(0);
        let t5 = at(5);
        timers.observe_event(TimerKind::PatrolHeli, 42, t0);
        timers.observe_event(TimerKind::PatrolHeli, 42, t5);
        // Same kind + external id -> single item, first_seen refreshed.
        assert_eq!(timers.items.len(), 1);
        assert_eq!(timers.items[0].first_seen, t5);
        // Different external id -> separate item.
        timers.observe_event(TimerKind::PatrolHeli, 43, t5);
        assert_eq!(timers.items.len(), 2);
    }

    #[test]
    fn add_and_remove_custom() {
        let mut timers = Timers::default();
        timers.add_custom("cupboard refill".into(), 24.0 * 60.0);
        assert_eq!(timers.items.len(), 1);
        let id = timers.items[0].id.clone();
        timers.remove(&id);
        assert!(timers.items.is_empty());
        // Removing an unknown id is a no-op.
        timers.remove("does-not-exist");
    }

    #[test]
    fn expire_finished_custom_and_events() {
        let start = at(0);
        let mut timers = Timers::default();
        timers.add_custom("short".into(), 10.0);
        let custom_id = timers.items[0].id.clone();
        timers.observe_event(TimerKind::CargoShip, 1, start);
        timers.observe_event(TimerKind::Explosion, 2, start);

        // Just after the custom timer ends: custom gone, events kept in grace.
        timers.expire_finished(at(11));
        assert!(timers.items.iter().all(|i| i.id != custom_id));
        assert_eq!(timers.items.len(), 2);

        // After the 30 minute grace period on top of the event end times.
        let explosion_end = start + Duration::minutes(10);
        timers.expire_finished(explosion_end + Duration::minutes(31));
        assert_eq!(timers.items.len(), 1);
        assert_eq!(timers.items[0].kind, TimerKind::CargoShip);
    }

    #[test]
    fn active_sorted_by_ends_at() {
        let start = at(0);
        let mut timers = Timers::default();
        timers.observe_event(TimerKind::CargoShip, 1, start);
        timers.observe_event(TimerKind::Ch47, 2, start);
        timers.observe_event(TimerKind::Explosion, 3, start);
        let active = timers.active(start + Duration::minutes(1));
        let ends: Vec<_> = active.iter().filter_map(|i| i.ends_at).collect();
        let mut sorted = ends.clone();
        sorted.sort();
        assert_eq!(ends, sorted);
        // Explosion (10 min) is soonest, cargo ship (180 min) is last.
        assert_eq!(active[0].kind, TimerKind::Explosion);
        assert_eq!(active.last().unwrap().kind, TimerKind::CargoShip);
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = std::env::temp_dir().join("rustcopilotpro_timers_tests");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("timers.json");

        let start = at(0);
        let mut timers = Timers::default();
        timers.add_custom("TC refill".into(), 24.0 * 60.0);
        timers.observe_event(TimerKind::CargoShip, 1234, start);
        timers.observe_event(TimerKind::PatrolHeli, 42, start + Duration::minutes(5));

        timers.save(&path).unwrap();
        let loaded = Timers::load(&path).unwrap();
        assert_eq!(loaded.items.len(), timers.items.len());
        for (orig, restored) in timers.items.iter().zip(loaded.items.iter()) {
            assert_eq!(orig.id, restored.id);
            assert_eq!(orig.name, restored.name);
            assert_eq!(orig.kind, restored.kind);
            assert_eq!(orig.ends_at, restored.ends_at);
            assert_eq!(orig.first_seen, restored.first_seen);
            assert_eq!(orig.external_id, restored.external_id);
        }

        // Loading a missing file is an error, not a panic.
        assert!(Timers::load(&dir.join("does-not-exist.json")).is_err());
        std::fs::remove_file(&path).ok();
    }
}
