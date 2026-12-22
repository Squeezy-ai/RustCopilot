import type { D1Database } from "./auth";

const OIDC_TRANSACTION_TTL_SECONDS = 10 * 60;

export interface OidcTransaction {
  state: string;
  nonce: string;
  expiresAt: number;
}

export interface ConsumedOidcTransaction {
  nonceHash: string;
  accountId: string | null;
  deviceId: string | null;
  sessionTokenHash: string | null;
  webCodeChallenge: string | null;
}

interface ConsumedOidcTransactionRow {
  nonce_hash: string;
  account_id: string | null;
  device_id: string | null;
  session_token_hash: string | null;
  web_code_challenge: string | null;
}

function toBase64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

async function sha256(value: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  return toBase64Url(new Uint8Array(digest));
}

function randomSecret(): string {
  return toBase64Url(crypto.getRandomValues(new Uint8Array(32)));
}

/** Creates short-lived OIDC state/nonce values; only their hashes are persisted. */
export async function createOidcTransaction(
  db: D1Database,
  accountId: string | null = null,
  deviceId: string | null = null,
  sessionTokenHash: string | null = null,
  nowSeconds = Math.floor(Date.now() / 1000),
  webCodeChallenge: string | null = null,
): Promise<OidcTransaction> {
  if ((accountId === null) !== (deviceId === null) || (accountId === null) !== (sessionTokenHash === null)) {
    throw new Error("Account-linking transactions require a complete session binding");
  }
  if (accountId === null && (!webCodeChallenge || !/^[A-Za-z0-9_-]{43}$/.test(webCodeChallenge))) {
    throw new Error("Login transactions require a valid web client PKCE challenge");
  }
  if (webCodeChallenge !== null && !/^[A-Za-z0-9_-]{43}$/.test(webCodeChallenge)) {
    throw new Error("Web client PKCE challenge is invalid");
  }
  const state = randomSecret();
  const nonce = randomSecret();
  const expiresAt = nowSeconds + OIDC_TRANSACTION_TTL_SECONDS;
  const statements = [
    db.prepare("DELETE FROM oidc_transactions WHERE expires_at <= ?").bind(nowSeconds),
    db.prepare("DELETE FROM oidc_transactions WHERE consumed_at IS NOT NULL"),
    db.prepare(
      "INSERT INTO oidc_transactions (state_hash, nonce_hash, account_id, device_id, session_token_hash, created_at, expires_at, web_code_challenge) VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
    ).bind(await sha256(state), await sha256(nonce), accountId, deviceId, sessionTokenHash, nowSeconds, expiresAt, webCodeChallenge),
  ];
  // Cleanup and insertion are atomic; consumed/expired states can never be reused.
  await db.batch(statements);
  return { state, nonce, expiresAt };
}

/** Atomically consumes an unexpired state exactly once and returns its binding. */
export async function consumeOidcTransaction(
  db: D1Database,
  state: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<ConsumedOidcTransaction | null> {
  if (!/^[A-Za-z0-9_-]{43}$/.test(state)) return null;
  const stateHash = await sha256(state);
  const row = await db.prepare(
    "UPDATE oidc_transactions SET consumed_at = ? WHERE state_hash = ? AND consumed_at IS NULL AND expires_at > ? RETURNING nonce_hash, account_id, device_id, session_token_hash, web_code_challenge",
  ).bind(nowSeconds, stateHash, nowSeconds).first<ConsumedOidcTransactionRow>();
  if (!row) return null;
  return {
    nonceHash: row.nonce_hash,
    accountId: row.account_id,
    deviceId: row.device_id,
    sessionTokenHash: row.session_token_hash,
    webCodeChallenge: row.web_code_challenge,
  };
}

/** Checks that the exact session which initiated account linking is still active. */
export async function isOidcLinkSessionActive(
  db: D1Database,
  transaction: ConsumedOidcTransaction,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<boolean> {
  if (!transaction.accountId || !transaction.deviceId || !transaction.sessionTokenHash) return false;
  const row = await db.prepare(
    `SELECT s.id
     FROM sessions s
     JOIN accounts a ON a.id = s.account_id AND a.status = 'active'
     JOIN devices d ON d.id = s.device_id AND d.account_id = s.account_id
     WHERE s.account_id = ? AND s.device_id = ? AND s.token_hash = ?
       AND s.revoked_at IS NULL AND s.expires_at > ? AND d.revoked_at IS NULL
     LIMIT 1`,
  ).bind(transaction.accountId, transaction.deviceId, transaction.sessionTokenHash, nowSeconds).first<{ id: string }>();
  return row !== null;
}
