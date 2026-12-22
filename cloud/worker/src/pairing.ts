import type { AuthPrincipal, D1Database } from "./auth";

const PAIRING_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
export const DEFAULT_PAIRING_TTL_SECONDS = 5 * 60;
const MAX_PAIRING_TTL_SECONDS = 15 * 60;

function createPairingCode(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(10));
  return Array.from(bytes, (byte) => PAIRING_ALPHABET[byte & 31]).join("");
}

/** Issues a short-lived, single-use code for enrolling another device on this account. */
export async function issuePairingCode(
  db: D1Database,
  principal: AuthPrincipal,
  nowSeconds = Math.floor(Date.now() / 1000),
  ttlSeconds = DEFAULT_PAIRING_TTL_SECONDS,
): Promise<{ code: string; expiresAt: number }> {
  if (!principal.accountId || !principal.deviceId) {
    throw new Error("An authenticated device principal is required");
  }
  if (!Number.isInteger(ttlSeconds) || ttlSeconds < 60 || ttlSeconds > MAX_PAIRING_TTL_SECONDS) {
    throw new Error("Pairing code lifetime must be between 60 seconds and 15 minutes");
  }

  const code = createPairingCode();
  const codeHash = await hashPairingCode(code);
  const expiresAt = nowSeconds + ttlSeconds;

  await db.prepare(
    "INSERT INTO pairing_codes (id, account_id, created_by_device_id, code_hash, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)",
  ).bind(crypto.randomUUID(), principal.accountId, principal.deviceId, codeHash, nowSeconds, expiresAt).run();

  return { code, expiresAt };
}

/** Atomically consumes a code. The caller may create the enrolled device only when an account ID is returned. */
export async function consumePairingCode(
  db: D1Database,
  code: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<string | null> {
  const normalized = code.trim().toUpperCase();
  if (!/^[A-HJ-NP-Z2-9]{10}$/.test(normalized)) return null;

  const codeHash = await hashPairingCode(normalized);
  const row = await db.prepare(
    `UPDATE pairing_codes
     SET consumed_at = ?
     WHERE code_hash = ?
       AND consumed_at IS NULL
       AND expires_at > ?
       AND EXISTS (
         SELECT 1 FROM accounts a
         WHERE a.id = pairing_codes.account_id AND a.status = 'active'
       )
       AND EXISTS (
         SELECT 1 FROM devices d
         WHERE d.id = pairing_codes.created_by_device_id
           AND d.account_id = pairing_codes.account_id
           AND d.revoked_at IS NULL
       )
     RETURNING account_id`,
  ).bind(nowSeconds, codeHash, nowSeconds).first<{ account_id: string }>();

  return row?.account_id ?? null;
}

async function hashPairingCode(code: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(code));
  let binary = "";
  for (const byte of new Uint8Array(digest)) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}
