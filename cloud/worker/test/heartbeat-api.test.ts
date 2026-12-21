import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

describe("device heartbeat route", () => {
  it("requires an active bearer session", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({ first: async () => null }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/heartbeat", {
        method: "POST",
      }),
      { DB: db },
    );

    expect(response.status).toBe(401);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "UNAUTHORIZED" },
    });
  });

  it("refreshes only the authenticated device and returns server presence time", async () => {
    const statements: string[] = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (..._values: unknown[]) => ({
          first: async <T>() => {
            statements.push(sql);
            if (sql.includes("SELECT s.account_id")) {
              return { account_id: "account-a", device_id: "device-a" } as T;
            }
            if (sql.includes("UPDATE devices")) {
              return { last_seen_at: 6000 } as T;
            }
            return null;
          },
        }),
      }),
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/heartbeat", {
        method: "POST",
        headers: { Authorization: `Bearer ${"a".repeat(43)}` },
      }),
      { DB: db },
    );

    expect(response.status).toBe(200);
    expect(await response.json()).toMatchObject({
      ok: true,
      deviceId: "device-a",
      lastSeenAt: 6000,
    });
    expect(statements.some((sql) => sql.includes("UPDATE devices"))).toBe(true);
  });
});
