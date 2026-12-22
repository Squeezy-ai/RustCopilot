const DEFAULT_SESSION_TTL_SECONDS = 60 * 60 * 24 * 7;

export interface D1PreparedStatement {
  bind(...values: unknown[]): D1PreparedStatement;
  run(): Promise<unknown>;
  first<T = Record<string, unknown>>(): Promise<T | null>;
  all<T = Record<string, unknown>>(): Promise<{ results?: T[] }>;
}

export interface D1Database {
  prepare(query: string): D1PreparedStatement;
  batch<T = unknown>(statements: D1PreparedStatement[]): Promise<T[]>;
}

export interface AuthPrincipal {
  accountId: string;
  deviceId: string;
}

export interface AccessSessionStatement {
  token: string;
  expiresAt: number;
  statement: D1PreparedStatement;
}

interface SessionRow {
  account_id: string;
  device_id: string;
}

function toBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

export async function hashAccessToken(token: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(token));
  return toBase64Url(new Uint8Array(digest));
}

/** Prepares a 256-bit opaque bearer session whose token is never stored raw. */
export async function prepareAccessSession(
  db: D1Database,
  accountId: string,
  deviceId: string,
  nowSeconds = Math.floor(Date.now() / 1000),
  ttlSeconds = DEFAULT_SESSION_TTL_SECONDS,
): Promise<AccessSessionStatement> {
  if (!accountId || !deviceId) throw new Error("accountId and deviceId are required");
  if (!Number.isInteger(ttlSeconds) || ttlSeconds < 60 || ttlSeconds > 60 * 60 * 24 * 30) {
    throw new Error("ttlSeconds must be between 60 seconds and 30 days");
  }

  const bytes = crypto.getRandomValues(new Uint8Array(32));
  const token = toBase64Url(bytes);
  const tokenHash = await hashAccessToken(token);
  const expiresAt = nowSeconds + ttlSeconds;
  const statement = db.prepare(
    "INSERT INTO sessions (id, account_id, device_id, token_hash, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?)",
  ).bind(crypto.randomUUID(), accountId, deviceId, tokenHash, nowSeconds, expiresAt);

  return { token, expiresAt, statement };
}

/** Creates a 256-bit opaque bearer token. Only its SHA-256 hash is persisted. */
export async function createAccessSession(
  db: D1Database,
  accountId: string,
  deviceId: string,
  nowSeconds = Math.floor(Date.now() / 1000),
  ttlSeconds = DEFAULT_SESSION_TTL_SECONDS,
): Promise<{ token: string; expiresAt: number }> {
  const session = await prepareAccessSession(db, accountId, deviceId, nowSeconds, ttlSeconds);
  await session.statement.run();
  return { token: session.token, expiresAt: session.expiresAt };
}

/** Returns an authenticated principal only for active, unexpired sessions on active devices/accounts. */
export async function authenticateRequest(
  request: Request,
  db: D1Database,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<AuthPrincipal | null> {
  const authorization = request.headers.get("Authorization");
  const match = authorization?.match(/^Bearer ([A-Za-z0-9_-]{43})$/);
  if (!match) return null;

  const tokenHash = await hashAccessToken(match[1]);
  const row = await db.prepare(
    `SELECT s.account_id, s.device_id
     FROM sessions s
     JOIN accounts a ON a.id = s.account_id AND a.status = 'active'
     JOIN devices d ON d.id = s.device_id AND d.account_id = s.account_id
     WHERE s.token_hash = ?
       AND s.revoked_at IS NULL
       AND s.expires_at > ?
       AND d.revoked_at IS NULL
     LIMIT 1`,
  ).bind(tokenHash, nowSeconds).first<SessionRow>();

  return row ? { accountId: row.account_id, deviceId: row.device_id } : null;
}

export async function revokeAccessSession(
  db: D1Database,
  token: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<void> {
  const tokenHash = await hashAccessToken(token);
  await db.prepare(
    "UPDATE sessions SET revoked_at = ? WHERE token_hash = ? AND revoked_at IS NULL",
  ).bind(nowSeconds, tokenHash).run();
}
