import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

const BASE = "https://cloud.example.test";
const CLIENT_ID = "client-id";
const CLIENT_SECRET = "client-secret";
const REDIRECT_URI = BASE + "/api/v1/auth/google/callback";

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

function mockDatabase(
  transactionRow: Record<string, unknown>,
  linkedAccountId: string | null = null,
) {
  const queries: Array<{ sql: string; values: unknown[] }> = [];
  const batches: unknown[][] = [];
  const db = {
    prepare: (sql: string) => ({
      bind: (...values: unknown[]) => {
        queries.push({ sql, values });
        return {
          first: async () => {
            if (sql.startsWith("UPDATE oidc_transactions")) return transactionRow;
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
      batches.push(statements);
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
};

describe("Google OAuth callback", () => {
  it("completes account linking using the consumed D1 session binding", async () => {
    const state = "S".repeat(43);
    const verifier = "V".repeat(43);
    const nonce = "link-callback-nonce";
    const transactionRow = {
      nonce_hash: await hashNonce(nonce),
      account_id: "account-1",
      device_id: "device-1",
      session_token_hash: "session-token-hash",
    };
    const { idToken, jwks } = await makeGoogleToken(nonce);
    const { db, queries } = mockDatabase(transactionRow);

    const response = await withGoogleFetch(idToken, jwks, () => worker.fetch(new Request(
      BASE + "/api/v1/auth/google/callback?code=google-code&state=" + state,
      { headers: { Cookie: "__Host-rc_google_oidc=" + state + "." + verifier } },
    ), { DB: db, ...googleEnv }));

    expect(response.status).toBe(200);
    expect(await response.json()).toMatchObject({ ok: true, linked: true });
    expect(response.headers.get("Set-Cookie")).toContain("__Host-rc_google_oidc=; Path=/; Max-Age=0");
    expect(queries.some((query) => query.sql.startsWith("UPDATE oidc_transactions"))).toBe(true);
    expect(queries.some((query) => query.sql.includes("FROM sessions s"))).toBe(true);
    expect(queries.some((query) => query.sql.includes("INSERT INTO identity_links"))).toBe(true);
  });

  it("creates a web device session when the Google subject is already linked", async () => {
    const state = "T".repeat(43);
    const verifier = "W".repeat(43);
    const nonce = "login-callback-nonce";
    const transactionRow = {
      nonce_hash: await hashNonce(nonce),
      account_id: null,
      device_id: null,
      session_token_hash: null,
    };
    const { idToken, jwks } = await makeGoogleToken(nonce);
    const { db, batches, queries } = mockDatabase(transactionRow, "account-1");

    const response = await withGoogleFetch(idToken, jwks, () => worker.fetch(new Request(
      BASE + "/api/v1/auth/google/callback?code=google-code&state=" + state,
      { headers: { Cookie: "__Host-rc_google_oidc=" + state + "." + verifier } },
    ), { DB: db, ...googleEnv }));

    expect(response.status).toBe(200);
    const body = await response.json() as { ok: boolean; deviceId: string; accessToken: string; expiresAt: number };
    expect(body.ok).toBe(true);
    expect(body.deviceId).toMatch(/^[0-9a-f-]{36}$/i);
    expect(body.accessToken).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(body.expiresAt).toBeGreaterThan(0);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(2);
    expect(queries.some((query) => query.sql.includes("FROM identity_links il"))).toBe(true);
    expect(response.headers.get("Set-Cookie")).toContain("__Host-rc_google_oidc=; Path=/; Max-Age=0");
  });
});
