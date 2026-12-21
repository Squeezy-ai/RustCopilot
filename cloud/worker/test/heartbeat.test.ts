import { describe, expect, it } from "vitest";
import { recordDeviceHeartbeat } from "../src/heartbeat";
import type { D1Database } from "../src/auth";

describe("device heartbeat", () => {
  it("updates the authenticated device using server time", async () => {
    const calls: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => ({
          first: async <T>() => {
            calls.push({ sql, values });
            return { last_seen_at: 5000 } as T;
          },
        }),
      }),
    } as unknown as D1Database;

    const result = await recordDeviceHeartbeat(
      db,
      { accountId: "account-a", deviceId: "device-a" },
      5000,
    );

    expect(result).toEqual({ lastSeenAt: 5000 });
    expect(calls).toHaveLength(1);
    expect(calls[0].sql).toContain("UPDATE devices");
    expect(calls[0].values).toEqual([5000, "device-a", "account-a", 4970, "account-a"]);
  });

  it("does not write again inside the 30-second interval and returns stored presence", async () => {
    const calls: string[] = [];
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({
          first: async <T>() => {
            calls.push(sql);
            return (sql.includes("UPDATE") ? null : { last_seen_at: 5000 }) as T | null;
          },
        }),
      }),
    } as unknown as D1Database;

    const result = await recordDeviceHeartbeat(
      db,
      { accountId: "account-a", deviceId: "device-a" },
      5020,
    );

    expect(result).toEqual({ lastSeenAt: 5000 });
    expect(calls).toHaveLength(2);
    expect(calls[1]).toContain("JOIN accounts");
  });

  it("returns null when the device is inactive or outside the account", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({ first: async () => null }),
      }),
    } as unknown as D1Database;

    await expect(recordDeviceHeartbeat(
      db,
      { accountId: "account-a", deviceId: "device-b" },
      5000,
    )).resolves.toBeNull();
  });
});
