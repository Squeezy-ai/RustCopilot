PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS pairing_rate_limits (
  key_hash TEXT PRIMARY KEY NOT NULL,
  window_started_at INTEGER NOT NULL,
  attempts INTEGER NOT NULL CHECK (attempts > 0),
  updated_at INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_pairing_rate_limits_updated
  ON pairing_rate_limits(updated_at);
