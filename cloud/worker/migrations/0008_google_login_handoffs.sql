-- Separate one-time PKCE handoffs keep bearer tokens out of callback URLs.
ALTER TABLE oidc_transactions ADD COLUMN web_code_challenge TEXT;

CREATE TABLE IF NOT EXISTS google_login_handoffs (
  code_hash TEXT PRIMARY KEY NOT NULL,
  provider_subject TEXT NOT NULL,
  code_challenge TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  consumed_at INTEGER,
  CHECK (expires_at > created_at)
);

CREATE INDEX IF NOT EXISTS idx_google_login_handoffs_expiry
  ON google_login_handoffs(expires_at);

CREATE INDEX IF NOT EXISTS idx_google_login_handoffs_consumed
  ON google_login_handoffs(consumed_at)
  WHERE consumed_at IS NOT NULL;
