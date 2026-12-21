PRAGMA foreign_keys = ON;

-- A single durable marker makes first-account creation globally one-time.
-- It is inserted in the same D1 batch as the account, device, and session.
CREATE TABLE IF NOT EXISTS bootstrap_state (
  id TEXT PRIMARY KEY NOT NULL CHECK (id = 'initial'),
  claimed_at INTEGER NOT NULL
);

-- Do not allow the one-time bootstrap claim after any account already exists.
CREATE TRIGGER IF NOT EXISTS bootstrap_state_requires_empty_accounts
BEFORE INSERT ON bootstrap_state
WHEN EXISTS (SELECT 1 FROM accounts LIMIT 1)
BEGIN
  SELECT RAISE(ABORT, 'initial account already exists');
END;
