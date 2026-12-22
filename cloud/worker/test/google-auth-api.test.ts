import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

const BASE = "https://cloud.example.test";
const ENV = {
  GOOGLE_CLIENT_ID: "client-id",
  GOOGLE_CLIENT_SECRET: "client-secret",
  GOOGLE_REDIRECT_URI: BASE + "/api/v1/auth/google/callback",
  PAIRING_RATE_LIMIT_SECRET: "r".repeat(32),
  WEB_APP_REDIRECT_URI: "https://app.example.test/auth/callback",
  ALLOWED_ORIGINS: "https://app.example.test",
};

function mockDb(rateAttempts = 1, principal: { account_id: string; device_id: string } | null = null) {
  const calls: Array<{ sql: string; values: unknown[] }> = [];
  const batches: unknown[][] = [];
  const db = {
    prepare: (sql: string) => ({
      bind: (...values: unknown[]) => {
        calls.push({ sql, values });
        return {
          first: async () => {
            if (sql.includes("INSERT INTO pairing_rate_limits")) return { attempts: rateAttempts };
            if (sql.includes("FROM sessions s")) return principal;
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
  return { db, calls, batches };
}

describe("Google OAuth routes", () => {
  it("allows credentialed CORS only for configured origins", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", {
      method: "OPTIONS",
      headers: { Origin: "https://app.example.test", "Access-Control-Request-Method": "POST" },
    }), { ALLOWED_ORIGINS: "https://app.example.test" });
    expect(response.status).toBe(204);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(response.headers.get("Access-Control-Allow-Credentials")).toBe("true");
  });

  it("fails closed when Google credentials are missing", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start"), {});
    expect(response.status).toBe(503);
  });

  it("fails closed when the OAuth rate limiter is not configured", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start", {
      headers: { "CF-Connecting-IP": "192.0.2.10" },
    }), { ...ENV, ALLOWED_ORIGINS: "https://app.example.test", PAIRING_RATE_LIMIT_SECRET: undefined });
    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({ error: { code: "SERVICE_UNAVAILABLE" } });
  });

  it("starts login with state, nonce and PKCE after recording a rate-limited attempt", async () => {
    const { db, calls, batches } = mockDb();
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start?code_challenge=" + "C".repeat(43), {
      headers: { "CF-Connecting-IP": "192.0.2.10" },
    }), { DB: db, ...ENV });
    expect(response.status).toBe(302);
    expect(response.headers.get("Location")).toContain("accounts.google.com/o/oauth2/v2/auth");
    expect(response.headers.get("Location")).toContain("code_challenge_method=S256");
    expect(response.headers.get("Set-Cookie")).toMatch(/^__Host-rc_google_oidc=[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{43};.*HttpOnly; Secure; SameSite=Lax$/);
    expect(calls.some((call) => call.sql.includes("INSERT INTO pairing_rate_limits"))).toBe(true);
    expect(calls.find((call) => call.sql.includes("INSERT INTO pairing_rate_limits"))?.values[0]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(calls.some((call) => call.sql.includes("INSERT INTO oidc_transactions"))).toBe(true);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(3);
  });

  it("rejects excess Google sign-in starts before creating an OIDC transaction", async () => {
    const { db, calls, batches } = mockDb(6);
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start?code_challenge=" + "C".repeat(43), {
      headers: { "CF-Connecting-IP": "192.0.2.11" },
    }), { DB: db, ...ENV });
    expect(response.status).toBe(429);
    expect(await response.json()).toMatchObject({ error: { code: "RATE_LIMITED" } });
    expect(calls.some((call) => call.sql.includes("INSERT INTO pairing_rate_limits"))).toBe(true);
    expect(calls.some((call) => call.sql.includes("INSERT INTO oidc_transactions"))).toBe(false);
    expect(batches).toHaveLength(0);
  });

  it("requires an authenticated session before starting account linking", async () => {
    const { db } = mockDb(1, null);
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", { method: "POST" }), { DB: db, ...ENV });
    expect(response.status).toBe(401);
  });

  it("returns an authorization URL for authenticated browser account linking", async () => {
    const { db, calls, batches } = mockDb(1, { account_id: "account-1", device_id: "device-1" });
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", {
      method: "POST",
      headers: {
        Authorization: "Bearer " + "A".repeat(43),
        Origin: "https://app.example.test",
        "CF-Connecting-IP": "192.0.2.12",
      },
    }), { DB: db, ...ENV });
    expect(response.status).toBe(200);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(response.headers.get("Access-Control-Allow-Credentials")).toBe("true");
    const body = await response.json() as { authorizationUrl: string };
    expect(body.authorizationUrl).toContain("accounts.google.com/o/oauth2/v2/auth");
    expect(body.authorizationUrl).toContain("code_challenge_method=S256");
    expect(response.headers.get("Set-Cookie")).toContain("Path=/;");
    expect(response.headers.get("Set-Cookie")).not.toContain("Domain=");
    expect(response.headers.get("Set-Cookie")).toContain("HttpOnly");
    expect(response.headers.get("Set-Cookie")).toContain("SameSite=Lax");
    expect(calls.some((call) => call.sql.includes("INSERT INTO pairing_rate_limits"))).toBe(true);
    const insert = calls.find((call) => call.sql.includes("INSERT INTO oidc_transactions"));
    expect(insert).toBeDefined();
    expect(insert?.values[2]).toBe("account-1");
    expect(insert?.values[3]).toBe("device-1");
    expect(insert?.values[4]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(3);
  });


  it("supports first-party popup form posting for account linking", async () => {
    const { db, calls, batches } = mockDb(1, { account_id: "account-1", device_id: "device-1" });
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", {
      method: "POST",
      headers: {
        Origin: "https://app.example.test",
        "CF-Connecting-IP": "192.0.2.13",
        "Content-Type": "application/x-www-form-urlencoded",
      },
      body: new URLSearchParams({ access_token: "B".repeat(43) }).toString(),
    }), { DB: db, ...ENV });

    expect(response.status).toBe(303);
    expect(response.headers.get("Location")).toContain("accounts.google.com/o/oauth2/v2/auth");
    expect(response.headers.get("Location")).not.toContain("access_token");
    expect(response.headers.get("Set-Cookie")).toContain("__Host-rc_google_oidc=");
    expect(response.headers.get("Set-Cookie")).toContain("SameSite=Lax");
    expect(calls.some((call) => call.sql.includes("FROM sessions s"))).toBe(true);
    expect(calls.some((call) => call.sql.includes("INSERT INTO oidc_transactions"))).toBe(true);
    expect(batches).toHaveLength(1);
    expect(batches[0]).toHaveLength(3);
  });


  it("rejects oversized or ambiguous popup form bodies before creating a link transaction", async () => {
    const { db, calls, batches } = mockDb(1, { account_id: "account-1", device_id: "device-1" });
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", {
      method: "POST",
      headers: {
        Origin: "https://app.example.test",
        "CF-Connecting-IP": "192.0.2.14",
        "Content-Type": "application/x-www-form-urlencoded",
      },
      body: new URLSearchParams({ access_token: "C".repeat(1_500) }).toString(),
    }), { DB: db, ...ENV });

    expect(response.status).toBe(401);
    expect(calls.some((call) => call.sql.includes("INSERT INTO oidc_transactions"))).toBe(false);
    expect(batches).toHaveLength(0);
  });

  it("rejects callback state that is not bound to the browser cookie", async () => {
    const db = { prepare: () => { throw new Error("state must not be consumed"); } } as unknown as D1Database;
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/callback?code=auth-code&state=" + "s".repeat(43)), { DB: db, ...ENV });
    expect(response.status).toBe(303);
    expect(response.headers.get("Location")).toBe("https://app.example.test/auth/callback#google_error=OIDC_STATE_INVALID");
    expect(response.headers.get("Set-Cookie")).toContain("Max-Age=0");
  });

  it("rejects unsupported methods", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start", { method: "POST" }), {});
    expect(response.status).toBe(405);
  });
});
