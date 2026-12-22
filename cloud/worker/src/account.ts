import type { AuthPrincipal, D1Database } from "./auth";

interface AccountOverviewRow {
  id: string;
  status: "active" | "suspended" | "deleted";
  created_at: number;
  active_device_count: number;
}

export interface AccountOverview {
  id: string;
  status: "active" | "suspended" | "deleted";
  createdAt: number;
  activeDeviceCount: number;
}

/** Returns only non-secret account metadata for the authenticated account. */
export async function getAccountOverview(
  db: D1Database,
  principal: AuthPrincipal,
): Promise<AccountOverview | null> {
  const row = await db.prepare(
    `SELECT a.id, a.status, a.created_at,
            (SELECT COUNT(*) FROM devices d
             WHERE d.account_id = a.id AND d.revoked_at IS NULL) AS active_device_count
     FROM accounts a
     WHERE a.id = ? AND a.status = 'active'
     LIMIT 1`,
  ).bind(principal.accountId).first<AccountOverviewRow>();

  if (!row) return null;
  return {
    id: row.id,
    status: row.status,
    createdAt: row.created_at,
    activeDeviceCount: row.active_device_count,
  };
}
