import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

const BASE = "https://cloud.example.test";
const TOKEN = "A".repeat(43);

describe("account overview API", () => {
  it("requires authentication", async () => {
    const db = {
      prepare: () => ({ bind: () => ({ first: async () => null }) }),
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/account`),
      { DB: db },
    );
    expect(response.status).toBe(401);
  });

  it("returns account metadata scoped to the authenticated principal", async () => {
    const queries: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => ({
          first: async <T>() => {
            queries.push({ sql, values });
            if (sql.includes("FROM sessions s")) {
              return { account_id: "account-a", device_id: "device-a" } as T;
            }
            return {
              id: "account-a",
              status: "active",
              created_at: 1700000000,
              active_device_count: 3,
            } as T;
          },
        }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/account`, {
        headers: { Authorization: `Bearer ${TOKEN}` },
      }),
      { DB: db },
    );
    expect(response.status).toBe(200);
    expect(await response.json()).toEqual({
      ok: true,
      account: {
        id: "account-a",
        status: "active",
        createdAt: 1700000000,
        activeDeviceCount: 3,
      },
    });
    expect(queries[1].values).toEqual(["account-a"]);
    expect(queries[1].sql).toContain("WHERE a.id = ?");
  });

  it("rejects unsupported methods", async () => {
    const response = await worker.fetch(
      new Request(`${BASE}/api/v1/account`, { method: "POST" }),
      {},
    );
    expect(response.status).toBe(405);
    expect(response.headers.get("Allow")).toBe("GET, OPTIONS");
  });
})
  it("returns service unavailable when the database is not configured", async () => {
    const response = await worker.fetch(new Request(BASE + "/api/v1/account"), {});
    expect(response.status).toBe(503);
  });

  it("rejects malformed bearer tokens before querying the database", async () => {
    let queried = false;
    const db = {
      prepare: () => {
        queried = true;
        return { bind: () => ({ first: async () => null }) };
      },
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request(BASE + "/api/v1/account", {
        headers: { Authorization: "Bearer invalid" },
      }),
      { DB: db },
    );
    expect(response.status).toBe(401);
    expect(queried).toBe(false);
  });

  it("returns service unavailable when authentication storage fails", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({
          first: async () => { throw new Error("database failure"); },
        }),
      }),
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request(BASE + "/api/v1/account", {
        headers: { Authorization: "Bearer " + TOKEN },
      }),
      { DB: db },
    );
    expect(response.status).toBe(503);
  });

  it("returns account unavailable when the account query fails", async () => {
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({
          first: async () => {
            if (sql.includes("FROM sessions s")) {
              return { account_id: "account-a", device_id: "device-a" };
            }
            throw new Error("account query failure");
          },
        }),
      }),
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request(BASE + "/api/v1/account", {
        headers: { Authorization: "Bearer " + TOKEN },
      }),
      { DB: db },
    );
    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      error: { code: "ACCOUNT_UNAVAILABLE" },
    });
  });

  it("returns not found when the authenticated account is inactive", async () => {
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({
          first: async () => sql.includes("FROM sessions s")
            ? { account_id: "account-a", device_id: "device-a" }
            : null,
        }),
      }),
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request(BASE + "/api/v1/account", {
        headers: { Authorization: "Bearer " + TOKEN },
      }),
      { DB: db },
    );
    expect(response.status).toBe(404);
  });
});
