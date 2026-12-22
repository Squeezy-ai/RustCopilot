-- Bind account-linking OAuth transactions to the exact initiating device session.
ALTER TABLE oidc_transactions ADD COLUMN device_id TEXT REFERENCES devices(id) ON DELETE CASCADE;
ALTER TABLE oidc_transactions ADD COLUMN session_token_hash TEXT;
CREATE INDEX IF NOT EXISTS idx_oidc_transactions_session
  ON oidc_transactions(account_id, device_id, session_token_hash, expires_at);
