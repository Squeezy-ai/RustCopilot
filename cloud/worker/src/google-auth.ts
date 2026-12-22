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

export async function createGoogleLoginSession(
  db: D1Database,
  identity: GoogleIdentity,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<{ token: string; expiresAt: number; deviceId: string }> {
  const row = await db.prepare(
    `SELECT il.account_id
     FROM identity_links il
     JOIN accounts a ON a.id = il.account_id AND a.status = 'active'
     WHERE il.provider = 'google' AND il.provider_subject = ?
     LIMIT 1`,
  ).bind(identity.subject).first<{ account_id: string }>();
  if (!row) throw new Error("Google identity is not linked to an account");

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
