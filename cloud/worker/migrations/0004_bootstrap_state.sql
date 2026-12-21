PRAGMA foreign_keys = ON;

-- A single durable marker makes first-account creation globally one-time.
-- It is inserted in the same D1 batch as the account, device, and session.
CREATE TABLE IF NOT EXISTS bootstrap_state (
  id TEXT PRIMARY KEY NOT NULL CHECK (id = 'initial'),
  claimed_at INTEGER NOT NULL
);
