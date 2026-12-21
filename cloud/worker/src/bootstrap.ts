import { hashAccessToken, type D1Database } from "./auth";

const SESSION_TTL_SECONDS = 60 * 60 * 24 * 7;

export interface BootstrapInput {
  displayName: string;
  platform: "windows" | "android" | "web";
  appVersion?: string | null;
  nowSeconds?: number;
}

export type BootstrapResult =
  | { status: "created"; deviceId: string; accessToken: string; expiresAt: number }
  | { status: "already_claimed" };

function toBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

/**
 * Atomically creates the first account, its first device, and a session.
 * The singleton claim and all account rows are committed in one D1 batch.
 * Only the SHA-256 hash of the bearer token is stored.
 */
export async function createInitialAccount(
  db: D1Database,
  input: BootstrapInput,
): Promise<BootstrapResult> {
  const displayName = input.displayName.trim();
  if (displayName.length < 1 || displayName.length > 80) {
    throw new Error("displayName must contain 1 to 80 characters");
  }
  if (!["windows", "android", "web"].includes(input.platform)) {
    throw new Error("platform is invalid");
  }
  const appVersion = input.appVersion?.trim() || null;
  if (appVersion !== null && appVersion.length > 40) {
    throw new Error("appVersion must not exceed 40 characters");
  }

  const now = input.nowSeconds ?? Math.floor(Date.now() / 1000);
  const accountId = crypto.randomUUID();
  const deviceId = crypto.randomUUID();
  const sessionId = crypto.randomUUID();
  const accessToken = toBase64Url(crypto.getRandomValues(new Uint8Array(32)));
  const tokenHash = await hashAccessToken(accessToken);
  const expiresAt = now + SESSION_TTL_SECONDS;

  try {
    await db.batch([
      db.prepare("INSERT INTO bootstrap_state (id, claimed_at) VALUES ('initial', ?)").bind(now),
      db.prepare("INSERT INTO accounts (id, status, created_at) VALUES (?, 'active', ?)").bind(accountId, now),
      db.prepare(
        "INSERT INTO devices (id, account_id, platform, display_name, app_version, created_at, last_seen_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
      ).bind(deviceId, accountId, input.platform, displayName, appVersion, now, now),
      db.prepare(
        "INSERT INTO sessions (id, account_id, device_id, token_hash, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)",
      ).bind(sessionId, accountId, deviceId, tokenHash, now, expiresAt),
    ]);
  } catch (cause) {
    // A competing request may have won the singleton claim. Distinguish that
    // from a real database failure without exposing SQL errors to the caller.
    const claimed = await db.prepare(
      "SELECT id FROM bootstrap_state WHERE id = 'initial' LIMIT 1",
    ).first<{ id: string }>();
    if (claimed) return { status: "already_claimed" };

    // Also fail closed if an account was created by another supported path
    // before bootstrap was attempted (for example, a future identity flow).
    const existingAccount = await db.prepare(
      "SELECT id FROM accounts LIMIT 1",
    ).first<{ id: string }>();
    if (existingAccount) return { status: "already_claimed" };
    throw cause;
  }

  return { status: "created", deviceId, accessToken, expiresAt };
}
