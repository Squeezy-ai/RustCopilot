import type { D1Database } from "./auth";

export const PAIRING_ATTEMPT_LIMIT = 5;
export const PAIRING_WINDOW_SECONDS = 15 * 60;

/**
 * Atomically records a rate-limited attempt for a pre-hashed caller key.
 * The caller must HMAC a stable, non-secret identifier server-side before calling.
 * Returns false once the key exceeds the configured window limit.
 */
export async function allowRateLimitedAttempt(
  db: D1Database,
  callerKeyHash: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<boolean> {
  if (!/^[A-Za-z0-9_-]{43}$/.test(callerKeyHash)) {
    throw new Error("callerKeyHash must be an HMAC-SHA-256 base64url digest");
  }

  const row = await db.prepare(
    `INSERT INTO pairing_rate_limits (key_hash, window_started_at, attempts, updated_at)
     VALUES (?, ?, 1, ?)
     ON CONFLICT(key_hash) DO UPDATE SET
       attempts = CASE
         WHEN pairing_rate_limits.window_started_at <= ? THEN 1
         ELSE pairing_rate_limits.attempts + 1
       END,
       window_started_at = CASE
         WHEN pairing_rate_limits.window_started_at <= ? THEN excluded.window_started_at
         ELSE pairing_rate_limits.window_started_at
       END,
       updated_at = excluded.updated_at
     RETURNING attempts`,
  ).bind(
    callerKeyHash,
    nowSeconds,
    nowSeconds,
    nowSeconds - PAIRING_WINDOW_SECONDS,
    nowSeconds - PAIRING_WINDOW_SECONDS,
  ).first<{ attempts: number }>();

  return !!row && row.attempts <= PAIRING_ATTEMPT_LIMIT;
}

/** Backwards-compatible name for the device-enrollment limiter. */
export const allowPairingAttempt = allowRateLimitedAttempt;
