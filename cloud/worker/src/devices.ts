import type { AuthPrincipal, D1Database } from "./auth";

const DEVICE_ID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[1-5][0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/i;

export interface DeviceRow {
  id: string;
  account_id: string;
  platform: string;
  display_name: string;
  app_version: string | null;
  created_at: number;
  last_seen_at: number | null;
  revoked_at: number | null;
}

export interface DeviceSummary {
  id: string;
  platform: string;
  displayName: string;
  appVersion: string | null;
  createdAt: number;
  lastSeenAt: number | null;
  revokedAt: number | null;
}

export type RevokeDeviceResult =
  | { status: "revoked"; device: DeviceSummary }
  | { status: "already_revoked"; device: DeviceSummary }
  | { status: "not_found" };

const DEVICE_COLUMNS = "id, platform, display_name, app_version, created_at, last_seen_at, revoked_at";

export function isValidDeviceId(value: string): boolean {
  return DEVICE_ID_PATTERN.test(value);
}

function toDeviceSummary(row: DeviceRow): DeviceSummary {
  return {
    id: row.id,
    platform: row.platform,
    displayName: row.display_name,
    appVersion: row.app_version,
    createdAt: row.created_at,
    lastSeenAt: row.last_seen_at,
    revokedAt: row.revoked_at,
  };
}

/** Lists active devices owned by the authenticated account. Never returns credentials. */
export async function listDevices(
  db: D1Database,
  principal: AuthPrincipal,
): Promise<DeviceSummary[]> {
  if (!principal.accountId) throw new Error("An authenticated account principal is required");

  const result = await db.prepare(
    `SELECT ${DEVICE_COLUMNS}
     FROM devices
     WHERE account_id = ? AND revoked_at IS NULL
     ORDER BY created_at ASC, id ASC`,
  ).bind(principal.accountId).all<DeviceRow>();

  return (result.results ?? []).map(toDeviceSummary);
}

/**
 * Revokes a device owned by the account and all its sessions.
 * A device owned by another account is reported as not found, so device IDs
 * cannot be used to probe other accounts. Revocation is idempotent.
 */
export async function revokeDevice(
  db: D1Database,
  accountId: string,
  deviceId: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<RevokeDeviceResult> {
  if (!accountId) throw new Error("An authenticated account principal is required");
  if (!isValidDeviceId(deviceId)) throw new Error("deviceId must be a UUID");
  const normalizedDeviceId = deviceId.toLowerCase();

  const revoked = await db.prepare(
    `UPDATE devices
     SET revoked_at = ?
     WHERE id = ? AND account_id = ? AND revoked_at IS NULL
     RETURNING ${DEVICE_COLUMNS}`,
  ).bind(nowSeconds, normalizedDeviceId, accountId).first<DeviceRow>();

  if (revoked) {
    await revokeDeviceSessions(db, normalizedDeviceId, nowSeconds);
    return { status: "revoked", device: toDeviceSummary(revoked) };
  }

  const existing = await db.prepare(
    `SELECT ${DEVICE_COLUMNS}
     FROM devices
     WHERE id = ? AND account_id = ?
     LIMIT 1`,
  ).bind(normalizedDeviceId, accountId).first<DeviceRow>();

  if (!existing) return { status: "not_found" };

  // Repair any sessions that may have survived a partial earlier revocation.
  await revokeDeviceSessions(db, normalizedDeviceId, nowSeconds);
  return { status: "already_revoked", device: toDeviceSummary(existing) };
}

async function revokeDeviceSessions(db: D1Database, deviceId: string, nowSeconds: number): Promise<void> {
  await db.prepare(
    "UPDATE sessions SET revoked_at = ? WHERE device_id = ? AND revoked_at IS NULL",
  ).bind(nowSeconds, deviceId).run();
}
