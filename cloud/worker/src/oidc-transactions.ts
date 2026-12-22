import type { D1Database, D1PreparedStatement } from "./auth";

const OIDC_TRANSACTION_TTL_SECONDS = 10 * 60;

export interface OidcTransaction {
  state: string;
  nonce: string;
  expiresAt: number;
}

export interface ConsumedOidcTransaction {
  nonceHash: string;
  accountId: string | null;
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
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<OidcTransaction> {
  const state = randomSecret();
  const nonce = randomSecret();
  const expiresAt = nowSeconds + OIDC_TRANSACTION_TTL_SECONDS;
  await db.prepare(
    "INSERT INTO oidc_transactions (state_hash, nonce_hash, account_id, created_at, expires_at) VALUES (?, ?, ?, ?, ?)",
  ).bind(await sha256(state), await sha256(nonce), accountId, nowSeconds, expiresAt).run();
  return { state, nonce, expiresAt };
}

/** Atomically consumes an unexpired state exactly once and returns the stored nonce hash. */
export async function consumeOidcTransaction(
  db: D1Database,
  state: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<ConsumedOidcTransaction | null> {
  if (!/^[A-Za-z0-9_-]{43}$/.test(state)) return null;
  const stateHash = await sha256(state);
  return db.prepare(
    "UPDATE oidc_transactions SET consumed_at = ? WHERE state_hash = ? AND consumed_at IS NULL AND expires_at > ? RETURNING nonce_hash, account_id",
  ).bind(nowSeconds, stateHash, nowSeconds).first<ConsumedOidcTransaction>();
}

/** Compares a provider nonce against the hash stored in the OIDC transaction. */
export async function matchesOidcNonce(nonce: string, nonceHash: string): Promise<boolean> {
  if (!nonce || !nonceHash) return false;
  const actual = await sha256(nonce);
  const a = new TextEncoder().encode(actual);
  const b = new TextEncoder().encode(nonceHash);
  let difference = a.length ^ b.length;
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) difference |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return difference === 0;
}
