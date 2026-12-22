import { describe, expect, it } from "vitest";
import { hashAccessToken, type D1Database } from "../src/auth";
import worker from "../src/index";

const TOKEN = "L".repeat(43);
const BASE = "https://cloud.example.test";

describe("session logout route", () => {
  it("revokes only the authenticated bearer session", async () => {
    const statements: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => ({
          first: async <T>() => {
            statements.push({ sql, values });
            if (sql.includes("FROM sessions s")) {
              return { account_id: "account-a", device_id: "device-a" } as T;
            }
            return null;
          },
          run: async () => {
            statements.push({ sql, values });
            return { success: true };
          },
        }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/auth/logout`, {
        method: "POST",
        headers: { Authorization: `Bearer ${TOKEN}` },
      }),
      { DB: db },
    );

    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({ ok: true, sessionRevoked: true });
    expect(statements).toHaveLength(2);
    expect(statements[1].sql).toContain("UPDATE sessions SET revoked_at");
    expect(statements[1].values).toEqual([
      expect.any(Number),
      await hashAccessToken(TOKEN),
    ]);
  });

  it("rejects logout without a valid active session", async () => {
    let writes = 0;
    const db = {
      prepare: () => ({
        bind: () => ({
          first: async () => null,
          run: async () => { writes += 1; return { success: true }; },
        }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/auth/logout`, { method: "POST" }),
      { DB: db },
    );

    expect(response.status).toBe(401);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "UNAUTHORIZED" },
    });
    expect(writes).toBe(0);
  });

  it("returns 503 when session revocation fails", async () => {
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({
          first: async <T>() => sql.includes("FROM sessions s")
            ? ({ account_id: "account-a", device_id: "device-a" } as T)
            : null,
          run: async () => { throw new Error("D1 unavailable"); },
        }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/auth/logout`, {
        method: "POST",
        headers: { Authorization: `Bearer ${TOKEN}` },
      }),
      { DB: db },
    );

    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "LOGOUT_UNAVAILABLE" },
    });
  });

  it("returns 405 for unsupported methods", async () => {
    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/auth/logout`, { method: "GET" }),
      {},
    );
    expect(response.status).toBe(405);
    expect(response.headers.get("Allow")).toBe("POST, OPTIONS");
  });
});
