-- Keep the hot cleanup paths indexed as OIDC transactions accumulate.
CREATE INDEX IF NOT EXISTS idx_oidc_transactions_consumed
  ON oidc_transactions(consumed_at)
  WHERE consumed_at IS NOT NULL;
