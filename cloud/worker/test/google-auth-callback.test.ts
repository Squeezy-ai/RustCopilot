import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

const BASE = "https://cloud.example.test";
const WEB_ORIGIN = "https://app.example.test";
const CLIENT_ID = "client-id";
const CLIENT_SECRET = "client-secret";
const REDIRECT_URI = BASE + "/api/v1/auth/google/callback";
const WEB_REDIRECT_URI = WEB_ORIGIN + "/auth/callback";
const WEB_VERIFIER = "V".repeat(43);

function b64Json(value: unknown): string {
  return Buffer.from(JSON.stringify(value)).toString("base64url");
}

async function makeGoogleToken(nonce: string) {
  const now = Math.floor(Date.now() / 1000);
  const pair = await crypto.subtle.generateKey({
    name: "RSASSA-PKCS1-v1_5",
    modulusLength: 2048,
    publicExponent: new Uint8Array([1, 0, 1]),
    hash: "SHA-256",
  }, true, ["sign", "verify"]);
  const jwk = await crypto.subtle.exportKey("jwk", pair.publicKey) as JsonWebKey & {
    kid: string; use: string; alg: string;
  };
  Object.assign(jwk, { kid: "callback-test-key", use: "sig", alg: "RS256" });
  const header = b64Json({ alg: "RS256", kid: "callback-test-key", typ: "JWT" });
  const payload = b64Json({
    iss: "https://accounts.google.com",
    aud: CLIENT_ID,
    azp: CLIENT_ID,
    exp: now + 300,
    iat: now,
    nonce,
    sub: "google-subject-123",
    email: "person@example.com",
    email_verified: true,
    name: "Test User",
  });
  const signedInput = header + "." + payload;
  const signature = await crypto.subtle.sign(
    "RSASSA-PKCS1-v1_5",
    pair.privateKey,
    new TextEncoder().encode(signedInput),
  );
  return {
    idToken: signedInput + "." + Buffer.from(signature).toString("base64url"),
    jwks: { keys: [jwk] },
  };
}

async function hashNonce(nonce: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(nonce));
  return Buffer.from(digest).toString("base64url");
}

async function codeChallenge(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return Buffer.from(digest).toString("base64url");
}

function mockDatabase(
  transactionRow: Record<string, unknown>,
  linkedAccountId: string | null = null,
) {
  const queries: Array<{ sql: string; values: unknown[] }> = [];
  const batches: Array<Array<{ sql?: string; values?: unknown[] }>> = [];
  const db = {
    prepare: (sql: string) => ({
      bind: (...values: unknown[]) => {
        queries.push({ sql, values });
        return {
          first: async () => {
            if (sql.startsWith("UPDATE oidc_transactions")) return transactionRow;
            if (sql.startsWith("UPDATE google_login_handoffs")) return { provider_subject: "google-subject-123" };
            if (sql.includes("INSERT INTO pairing_rate_limits")) return { attempts: 1 };
            if (sql.includes("FROM sessions s")) return { id: "active-session" };
            if (sql.startsWith("SELECT id FROM accounts")) return { id: "account-1" };
            if (sql.includes("FROM identity_links il")) {
              return linkedAccountId ? { account_id: linkedAccountId } : null;
            }
            return null;
          },
          run: async () => ({}),
        };
      },
    }),
    batch: async (statements: unknown[]) => {
      batches.push(statements as Array<{ sql?: string; values?: unknown[] }>);
      return [];
    },
  } as unknown as D1Database;
  return { db, queries, batches };
}

async function withGoogleFetch<T>(
  idToken: string,
  jwks: unknown,
  action: () => Promise<T>,
): Promise<T> {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = (async (input: RequestInfo | URL) => {
    const url = String(input);
    if (url === "https://oauth2.googleapis.com/token") {
      return new Response(JSON.stringify({ id_token: idToken }), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    if (url === "https://www.googleapis.com/oauth2/v3/certs") {
      return new Response(JSON.stringify(jwks), {
        status: 200,
        headers: { "Content-Type": "application/json" },
      });
    }
    throw new Error("Unexpected Google endpoint: " + url);
  }) as typeof fetch;
  try {
    return await action();
  } finally {
    globalThis.fetch = originalFetch;
  }
}

const googleEnv = {
  GOOGLE_CLIENT_ID: CLIENT_ID,
  GOOGLE_CLIENT_SECRET: CLIENT_SECRET,
  GOOGLE_REDIRECT_URI: REDIRECT_URI,
  WEB_APP_REDIRECT_URI: WEB_REDIRECT_URI,
  ALLOWED_ORIGINS: WEB_ORIGIN,
};

describe("Google OAuth callback and browser handoff", () => {
  it("completes account linking and redirects without returning a bearer token", async () => {
    const state = "S".repeat(43);
    const verifier = "V".repeat(43);
    const nonce = "link-callback-nonce";
    const transactionRow = {
      nonce_hash: await hashNonce(nonce),
      account_id: "account-1",
      device_id: "device-1",
      session_token_hash: "session-token-hash",
      web_code_challenge: null,
    };
    const { idToken, jwks } = await makeGoogleToken(nonce);
    const { db, queries } = mockDatabase(transactionRow);

    const response = await withGoogleFetch(idToken, jwks, () => worker.fetch(new Request(
      BASE + "/api/v1/auth/google/callback?code=google-code&state=" + state,
      { headers: { Cookie: "__Host-rc_google_oidc=" + state + "." + verifier } },
    ), { DB: db, ...googleEnv }));

    expect(response.status).toBe(303);
    expect(response.headers.get("Location")).toBe(WEB_REDIRECT_URI + "#google_link=success");
    expect(response.headers.get("Location")).not.toContain("accessToken");
    expect(response.headers.get("Set-Cookie")).toContain("__Host-rc_google_oidc=; Path=/; Max-Age=0");
    expect(queries.some((query) => query.sql.startsWith("UPDATE oidc_transactions"))).toBe(true);
    expect(queries.some((query) => query.sql.includes("FROM sessions s"))).toBe(true);
    expect(queries.some((query) => query.sql.includes("INSERT INTO identity_links"))).toBe(true);
  });

  it("exchanges a PKCE-protected one-time browser code for a web device session", async () => {
    const state = "T".repeat(43);
    const googleVerifier = "W".repeat(43);
    const nonce = "login-callback-nonce";
    const transactionRow = {
      nonce_hash: await hashNonce(nonce),
      account_id: null,
      device_id: null,
      session_token_hash: null,
      web_code_challenge: await codeChallenge(WEB_VERIFIER),
    };
    const { idToken, jwks } = await makeGoogleToken(nonce);
    const { db, batches, queries } = mockDatabase(transactionRow, "account-1");

    const callback = await withGoogleFetch(idToken, jwks, () => worker.fetch(new Request(
      BASE + "/api/v1/auth/google/callback?code=google-code&state=" + state,
      { headers: { Cookie: "__Host-rc_google_oidc=" + state + "." + googleVerifier } },
    ), { DB: db, ...googleEnv }));

    expect(callback.status).toBe(303);
    const location = new URL(callback.headers.get("Location")!);
    expect(location.origin).toBe(WEB_ORIGIN);
    const handoffCode = new URLSearchParams(location.hash.slice(1)).get("auth_code");
    expect(handoffCode).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(location.hash).not.toContain("accessToken");
    expect(callback.headers.get("Set-Cookie")).toContain("Max-Age=0");
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(3);
    const handoffInsert = queries.find((query) => query.sql.includes("INSERT INTO google_login_handoffs"));
    expect(handoffInsert).toBeDefined();
    expect(handoffInsert?.values[0]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(handoffInsert?.values[0]).not.toBe(handoffCode);
    expect(handoffInsert?.values[1]).toBe("google-subject-123");
    expect(handoffInsert?.values[2]).toBe(await codeChallenge(WEB_VERIFIER));

    const exchange = await worker.fetch(new Request(BASE + "/api/v1/auth/google/exchange", {
      method: "POST",
      headers: {
        Origin: WEB_ORIGIN,
        "CF-Connecting-IP": "192.0.2.24",
        "Content-Type": "application/json",
      },
      body: JSON.stringify({ code: handoffCode, verifier: WEB_VERIFIER }),
    }), { DB: db, PAIRING_RATE_LIMIT_SECRET: "r".repeat(32), ALLOWED_ORIGINS: WEB_ORIGIN }));

    expect(exchange.status).toBe(200);
    const body = await exchange.json() as { ok: boolean; deviceId: string; accessToken: string; expiresAt: number };
    expect(body.ok).toBe(true);
    expect(body.deviceId).toMatch(/^[0-9a-f-]{36}$/i);
    expect(body.accessToken).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(body.expiresAt).toBeGreaterThan(0);
    expect(batches).toHaveLength(2);
    expect(batches[1]).toHaveLength(2);
    expect(queries.some((query) => query.sql.startsWith("UPDATE google_login_handoffs"))).toBe(true);
    expect(queries.some((query) => query.sql.includes("FROM identity_links il"))).toBe(true);
  });
});
