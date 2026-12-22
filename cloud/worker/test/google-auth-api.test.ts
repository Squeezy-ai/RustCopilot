import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

const BASE = "https://cloud.example.test";
const ENV = { GOOGLE_CLIENT_ID: "client-id", GOOGLE_CLIENT_SECRET: "client-secret", GOOGLE_REDIRECT_URI: BASE + "/api/v1/auth/google/callback" };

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

  it("starts login with state, nonce and PKCE and binds state to an HttpOnly cookie", async () => {
    const calls: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({ bind: (...values: unknown[]) => ({ run: async () => { calls.push({ sql, values }); return {}; } }) }),
    } as unknown as D1Database;
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start"), { DB: db, ...ENV });
    expect(response.status).toBe(302);
    expect(response.headers.get("Location")).toContain("accounts.google.com/o/oauth2/v2/auth");
    expect(response.headers.get("Location")).toContain("code_challenge_method=S256");
    expect(response.headers.get("Set-Cookie")).toMatch(/^rc_google_oidc=[A-Za-z0-9_-]{43}\.[A-Za-z0-9_-]{43};.*HttpOnly; Secure; SameSite=Lax$/);
    expect(calls).toHaveLength(1);
    expect(calls[0].sql).toContain("INSERT INTO oidc_transactions");
  });

  it("requires an authenticated session before starting account linking", async () => {
    const db = { prepare: () => ({ bind: () => ({ first: async () => null }) }) } as unknown as D1Database;
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", { method: "POST" }), { DB: db, ...ENV });
    expect(response.status).toBe(401);
  });

  it("returns an authorization URL for authenticated browser account linking", async () => {
    const calls: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => ({
          first: async () => ({ account_id: "account-1", device_id: "device-1" }),
          run: async () => { calls.push({ sql, values }); return {}; },
        }),
      }),
    } as unknown as D1Database;
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/link/start", {
      method: "POST",
      headers: { Authorization: "Bearer " + "A".repeat(43), Origin: "https://app.example.test" },
    }), { DB: db, ALLOWED_ORIGINS: "https://app.example.test", ...ENV });
    expect(response.status).toBe(200);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(response.headers.get("Access-Control-Allow-Credentials")).toBe("true");
    const body = await response.json() as { authorizationUrl: string };
    expect(body.authorizationUrl).toContain("accounts.google.com/o/oauth2/v2/auth");
    expect(body.authorizationUrl).toContain("code_challenge_method=S256");
    expect(response.headers.get("Set-Cookie")).toContain("HttpOnly");
    expect(response.headers.get("Set-Cookie")).toContain("SameSite=Lax");
    expect(calls).toHaveLength(1);
    expect(calls[0].sql).toContain("INSERT INTO oidc_transactions");
    expect(calls[0].values[2]).toBe("account-1");
    expect(calls[0].values[3]).toBe("device-1");
    expect(calls[0].values[4]).toMatch(/^[A-Za-z0-9_-]{43}$/);
  });

  it("rejects callback state that is not bound to the browser cookie", async () => {
    const db = { prepare: () => { throw new Error("state must not be consumed"); } } as unknown as D1Database;
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/callback?code=auth-code&state=" + "s".repeat(43)), { DB: db, ...ENV });
    expect(response.status).toBe(400);
    expect(response.headers.get("Set-Cookie")).toContain("Max-Age=0");
    expect(await response.json()).toMatchObject({ error: { code: "OIDC_STATE_INVALID" } });
  });

  it("rejects unsupported methods", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/auth/google/start", { method: "POST" }), {});
    expect(response.status).toBe(405);
  });
});
