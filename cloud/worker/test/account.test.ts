import { describe, expect, it } from "vitest";
import { getAccountOverview } from "../src/account";
import type { D1Database } from "../src/auth";

describe("account overview", () => {
  it("returns only safe metadata for the authenticated account", async () => {
    let sql = "";
    let values: unknown[] = [];
    const db = {
      prepare: (query: string) => ({
        bind: (...args: unknown[]) => ({
          first: async <T>() => {
            sql = query;
            values = args;
            return {
              id: "account-a",
              status: "active",
              created_at: 1700000000,
              active_device_count: 2,
            } as T;
          },
        }),
      }),
    } as unknown as D1Database;

    const result = await getAccountOverview(db, {
      accountId: "account-a",
      deviceId: "device-a",
    });

    expect(result).toEqual({
      id: "account-a",
      status: "active",
      createdAt: 1700000000,
      activeDeviceCount: 2,
    });
    expect(values).toEqual(["account-a"]);
    expect(sql).toContain("WHERE a.id = ?");
    expect(sql).toContain("d.revoked_at IS NULL");
  });

  it("returns null for an unavailable or inactive account", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({ first: async () => null }),
      }),
    } as unknown as D1Database;

    await expect(getAccountOverview(db, {
      accountId: "account-a",
      deviceId: "device-a",
    })).resolves.toBeNull();
  });
});
