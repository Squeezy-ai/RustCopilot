//! Alert deduplication / rate limiting so repeated events do not spam the
//! configured Telegram/Discord channels.

use std::collections::hash_map::DefaultHasher;
use std::collections::{HashMap, VecDeque};
use std::hash::{Hash, Hasher};

/// Hashes an alert key (e.g. `"raid:marker_17"`) to a `u64` for [`Deduper`].
pub fn hash_key(s: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    s.hash(&mut hasher);
    hasher.finish()
}

/// Sliding-window hourly rate limiter, keyed independently per alert key.
///
/// Each key keeps its own timestamps of sends within the last hour; a key is
/// allowed while it has fewer than `max_per_hour` sends in that window.
#[derive(Debug, Default)]
pub struct RateLimiter {
    sends: HashMap<u64, VecDeque<chrono::DateTime<chrono::Local>>>,
}

impl RateLimiter {
    /// Creates an empty rate limiter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `key` has been sent fewer than `max_per_hour` times
    /// within the last hour and records the send; returns `false` (and records
    /// nothing) otherwise.
    ///
    /// Timestamps older than one hour are pruned on every call, so memory per
    /// key stays bounded by `max_per_hour`.
    pub fn allow(&mut self, key: u64, max_per_hour: usize) -> bool {
        self.allow_at(key, max_per_hour, chrono::Local::now())
    }

    /// [`RateLimiter::allow`] at an explicit point in time (test seam).
    fn allow_at(
        &mut self,
        key: u64,
        max_per_hour: usize,
        now: chrono::DateTime<chrono::Local>,
    ) -> bool {
        let window_start = now - chrono::Duration::hours(1);

        let entry = self.sends.entry(key).or_default();
        while entry.front().is_some_and(|ts| *ts <= window_start) {
            entry.pop_front();
        }
        if entry.len() >= max_per_hour {
            return false;
        }

        entry.push_back(now);
        true
    }
}

/// Remembers when each alert key was last allowed and suppresses repeats
/// within their cooldown window.
#[derive(Debug, Default)]
pub struct Deduper {
    last: HashMap<u64, chrono::DateTime<chrono::Local>>,
}

impl Deduper {
    /// Creates an empty deduper.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `key` was not sent within `cooldown` and records the
    /// send time; returns `false` (and records nothing) if the key is still
    /// cooling down.
    pub fn allow(&mut self, key: u64, cooldown: chrono::Duration) -> bool {
        self.allow_at(key, cooldown, chrono::Local::now())
    }

    /// Evaluates a cooldown at an explicit time for deterministic tests.
    fn allow_at(
        &mut self,
        key: u64,
        cooldown: chrono::Duration,
        now: chrono::DateTime<chrono::Local>,
    ) -> bool {
        match self.last.get(&key) {
            Some(last) if now - *last < cooldown => false,
            _ => {
                self.last.insert(key, now);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_key_is_deterministic_and_distinct() {
        assert_eq!(hash_key("raid:marker_17"), hash_key("raid:marker_17"));
        assert_ne!(hash_key("raid:marker_17"), hash_key("alarm:siren_3"));
    }

    #[test]
    fn first_call_allowed_then_blocked_within_cooldown() {
        let mut d = Deduper::new();
        let key = hash_key("tracker:player_1");
        assert!(d.allow(key, chrono::Duration::seconds(60)));
        assert!(!d.allow(key, chrono::Duration::seconds(60)));
    }

    #[test]
    fn keys_are_independent() {
        let mut d = Deduper::new();
        let a = hash_key("a");
        let b = hash_key("b");
        assert!(d.allow(a, chrono::Duration::seconds(60)));
        assert!(d.allow(b, chrono::Duration::seconds(60)));
        assert!(!d.allow(a, chrono::Duration::seconds(60)));
        assert!(!d.allow(b, chrono::Duration::seconds(60)));
    }

    #[test]
    fn allowed_again_after_cooldown_expires() {
        let mut d = Deduper::new();
        let key = hash_key("raid");
        let start = chrono::Local::now();
        let cooldown = chrono::Duration::milliseconds(5);

        assert!(d.allow_at(key, cooldown, start));
        assert!(!d.allow_at(key, cooldown, start + chrono::Duration::milliseconds(4)));
        assert!(d.allow_at(key, cooldown, start + cooldown));
        assert!(!d.allow_at(key, cooldown, start + cooldown));
    }

    fn at(mins_ago: i64) -> chrono::DateTime<chrono::Local> {
        chrono::Local::now() - chrono::Duration::minutes(mins_ago)
    }

    #[test]
    fn rate_limiter_passes_first_n_then_blocks() {
        let mut rl = RateLimiter::new();
        let key = hash_key("raid:marker_17");
        for _ in 0..5 {
            assert!(rl.allow(key, 5));
        }
        assert!(!rl.allow(key, 5));
    }

    #[test]
    fn rate_limiter_recovers_after_an_hour() {
        let mut rl = RateLimiter::new();
        let key = hash_key("raid");
        let start = at(0);
        for i in 0..3 {
            assert!(rl.allow_at(key, 3, start - chrono::Duration::seconds(i)));
        }
        // Just under an hour later: still blocked.
        assert!(!rl.allow_at(key, 3, start + chrono::Duration::minutes(59)));
        // Just past the hour: the oldest sends fell out of the window.
        assert!(rl.allow_at(key, 3, start + chrono::Duration::seconds(3601)));
    }

    #[test]
    fn rate_limiter_keys_are_independent() {
        let mut rl = RateLimiter::new();
        let a = hash_key("a");
        let b = hash_key("b");
        for _ in 0..3 {
            assert!(rl.allow(a, 3));
        }
        assert!(!rl.allow(a, 3));
        assert!(rl.allow(b, 3));
    }
}
