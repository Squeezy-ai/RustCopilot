import type { AuthPrincipal, D1Database } from "./auth";

export const HEARTBEAT_WRITE_INTERVAL_SECONDS = 30;

interface HeartbeatRow {
  last_seen_at: number | null;
}

/**
 * Updates only the authenticated device's presence.
 * Writes are throttled to once per 30 seconds; the server owns the timestamp.
 * Returns null if the device is no longer active or does not belong to the account.
 */
export async function recordDeviceHeartbeat(
  db: D1Database,
  principal: AuthPrincipal,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<{ lastSeenAt: number } | null> {
  if (!principal.accountId || !principal.deviceId) {
    throw new Error("An authenticated device principal is required");
  }
  if (!Number.isSafeInteger(nowSeconds) || nowSeconds < 0) {
    throw new Error("nowSeconds must be a non-negative safe integer");
  }

  const updated = await db.prepare(
    `UPDATE devices
     SET last_seen_at = ?
     WHERE id = ?
       AND account_id = ?
       AND revoked_at IS NULL
       AND (last_seen_at IS NULL OR last_seen_at <= ?)
       AND EXISTS (
         SELECT 1 FROM accounts
         WHERE id = ? AND status = 'active'
       )
     RETURNING last_seen_at`,
  ).bind(
    nowSeconds,
    principal.deviceId,
    principal.accountId,
    nowSeconds - HEARTBEAT_WRITE_INTERVAL_SECONDS,
    principal.accountId,
  ).first<HeartbeatRow>();

  if (updated) return { lastSeenAt: updated.last_seen_at ?? nowSeconds };

  // A recent heartbeat may have been intentionally left untouched. Confirm
  // that the device is still active and account-scoped before returning it.
  const current = await db.prepare(
    `SELECT d.last_seen_at
     FROM devices d
     JOIN accounts a ON a.id = d.account_id AND a.status = 'active'
     WHERE d.id = ? AND d.account_id = ? AND d.revoked_at IS NULL
     LIMIT 1`,
  ).bind(principal.deviceId, principal.accountId).first<HeartbeatRow>();

  return current ? { lastSeenAt: current.last_seen_at ?? nowSeconds } : null;
}
