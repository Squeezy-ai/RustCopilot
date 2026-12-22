import { prepareAccessSession, type D1Database } from "./auth";
import type { GoogleIdentity } from "./google-oidc";

export interface GoogleOAuthConfig {
  clientId: string;
  clientSecret: string;
  redirectUri: string;
}

function base64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

const GOOGLE_LOGIN_HANDOFF_TTL_SECONDS = 2 * 60;

function randomHandoffCode(): string {
  return base64Url(crypto.getRandomValues(new Uint8Array(32)));
}

async function sha256Base64Url(value: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  return base64Url(new Uint8Array(digest));
}

/** Creates a short-lived PKCE-protected handoff; only a hash of the code is stored. */
export async function createGoogleLoginHandoff(
  db: D1Database,
  providerSubject: string,
  codeChallenge: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<string> {
  if (!providerSubject || providerSubject.length > 255 || !/^[A-Za-z0-9_-]{43}$/.test(codeChallenge)) {
    throw new Error("Google login handoff input is invalid");
  }
  const code = randomHandoffCode();
  const expiresAt = nowSeconds + GOOGLE_LOGIN_HANDOFF_TTL_SECONDS;
  await db.batch([
    db.prepare("DELETE FROM google_login_handoffs WHERE expires_at <= ?").bind(nowSeconds),
    db.prepare("DELETE FROM google_login_handoffs WHERE consumed_at IS NOT NULL"),
    db.prepare(
      "INSERT INTO google_login_handoffs (code_hash, provider_subject, code_challenge, created_at, expires_at) VALUES (?, ?, ?, ?, ?)",
    ).bind(await sha256Base64Url(code), providerSubject, codeChallenge, nowSeconds, expiresAt),
  ]);
  return code;
}

/** Atomically consumes a handoff only when the browser proves possession of its PKCE verifier. */
export async function consumeGoogleLoginHandoff(
  db: D1Database,
  code: string,
  verifier: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<string | null> {
  if (!/^[A-Za-z0-9_-]{43}$/.test(code) || !/^[A-Za-z0-9._~-]{43,128}$/.test(verifier)) return null;
  const codeHash = await sha256Base64Url(code);
  const challenge = await sha256Base64Url(verifier);
  const row = await db.prepare(
    "UPDATE google_login_handoffs SET consumed_at = ? WHERE code_hash = ? AND code_challenge = ? AND consumed_at IS NULL AND expires_at > ? RETURNING provider_subject",
  ).bind(nowSeconds, codeHash, challenge, nowSeconds).first<{ provider_subject: string }>();
  return row?.provider_subject ?? null;
}

export function createPkceVerifier(): string {
  return base64Url(crypto.getRandomValues(new Uint8Array(32)));
}

export async function createGoogleAuthorizationUrl(
  config: GoogleOAuthConfig,
  state: string,
  nonce: string,
  verifier: string,
): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  const challenge = base64Url(new Uint8Array(digest));
  const url = new URL("https://accounts.google.com/o/oauth2/v2/auth");
  url.search = new URLSearchParams({
    client_id: config.clientId,
    redirect_uri: config.redirectUri,
    response_type: "code",
    scope: "openid email profile",
    state,
    nonce,
    code_challenge: challenge,
    code_challenge_method: "S256",
    prompt: "select_account",
  }).toString();
  return url.toString();
}

export async function exchangeGoogleAuthorizationCode(
  code: string,
  verifier: string,
  config: GoogleOAuthConfig,
  fetcher: typeof fetch = fetch,
): Promise<string> {
  const response = await fetcher("https://oauth2.googleapis.com/token", {
    method: "POST",
    headers: { "Content-Type": "application/x-www-form-urlencoded", Accept: "application/json" },
    body: new URLSearchParams({
      code,
      client_id: config.clientId,
      client_secret: config.clientSecret,
      redirect_uri: config.redirectUri,
      grant_type: "authorization_code",
      code_verifier: verifier,
    }),
  });
  if (!response.ok) throw new Error("Google authorization code exchange failed");
  const payload = await response.json() as { id_token?: unknown };
  if (typeof payload.id_token !== "string" || payload.id_token.length > 16_384) {
    throw new Error("Google did not return a valid ID token");
  }
  return payload.id_token;
}

export async function linkGoogleIdentity(
  db: D1Database,
  accountId: string,
  identity: GoogleIdentity,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<void> {
  const account = await db.prepare(
    "SELECT id FROM accounts WHERE id = ? AND status = 'active' LIMIT 1",
  ).bind(accountId).first<{ id: string }>();
  if (!account) throw new Error("Account is not active");
  await db.prepare(
    "INSERT INTO identity_links (id, account_id, provider, provider_subject, created_at) VALUES (?, ?, 'google', ?, ?)",
  ).bind(crypto.randomUUID(), accountId, identity.subject, nowSeconds).run();
}

export async function createGoogleLoginSessionForSubject(
  db: D1Database,
  subject: string,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<{ token: string; expiresAt: number; deviceId: string } | null> {
  const row = await db.prepare(
    `SELECT il.account_id
     FROM identity_links il
     JOIN accounts a ON a.id = il.account_id AND a.status = 'active'
     WHERE il.provider = 'google' AND il.provider_subject = ?
     LIMIT 1`,
  ).bind(subject).first<{ account_id: string }>();
  if (!row) return null;

  const deviceId = crypto.randomUUID();
  const session = await prepareAccessSession(db, row.account_id, deviceId, nowSeconds);
  await db.batch([
    db.prepare(
      "INSERT INTO devices (id, account_id, platform, display_name, app_version, created_at, last_seen_at) VALUES (?, ?, 'web', 'RustCopilot Web', NULL, ?, ?)",
    ).bind(deviceId, row.account_id, nowSeconds, nowSeconds),
    session.statement,
  ]);
  return { token: session.token, expiresAt: session.expiresAt, deviceId };
}
