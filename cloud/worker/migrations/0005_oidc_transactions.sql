PRAGMA foreign_keys = ON;

-- Short-lived, one-time OIDC transactions. Persist only hashes of state and nonce.
CREATE TABLE IF NOT EXISTS oidc_transactions (
  state_hash TEXT PRIMARY KEY NOT NULL,
  nonce_hash TEXT NOT NULL,
  account_id TEXT REFERENCES accounts(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  consumed_at INTEGER,
  CHECK (expires_at > created_at)
);

CREATE INDEX IF NOT EXISTS idx_oidc_transactions_expiry
  ON oidc_transactions(expires_at, consumed_at);
