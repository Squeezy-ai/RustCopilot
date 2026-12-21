import { describe, expect, it } from "vitest";
import { listDevices, revokeDevice, isValidDeviceId, type DeviceRow } from "../src/devices";
import type { D1Database } from "../src/auth";

const DEVICE_ID = "11111111-1111-4111-8111-111111111111";

function deviceRow(overrides: Partial<DeviceRow> = {}): DeviceRow {
  return {
    id: DEVICE_ID,
    account_id: "account-1",
    platform: "windows",
    display_name: "Desktop",
    app_version: "1.0.0",
    created_at: 100,
    last_seen_at: 200,
    revoked_at: null,
    ...overrides,
  };
}

describe("device management module", () => {
  it("validates device identifiers as UUIDs", () => {
    expect(isValidDeviceId(DEVICE_ID)).toBe(true);
    expect(isValidDeviceId("not-a-uuid")).toBe(false);
    expect(isValidDeviceId(`${DEVICE_ID}/extra`)).toBe(false);
    expect(isValidDeviceId("")).toBe(false);
  });

  it("lists only safe fields for the authenticated account", async () => {
    let bound: unknown[] = [];
    let query = "";
    const db = {
      prepare: (sql: string) => {
        query = sql;
        return {
          bind: (...values: unknown[]) => {
            bound = values;
            return {
              all: async () => ({ results: [deviceRow()] }),
            };
          },
        };
      },
    } as unknown as D1Database;

    const devices = await listDevices(db, { accountId: "account-1", deviceId: DEVICE_ID });

    expect(query).toContain("WHERE account_id = ? AND revoked_at IS NULL");
    expect(query).not.toContain("token");
    expect(bound).toEqual(["account-1"]);
    expect(devices).toEqual([
      {
        id: DEVICE_ID,
        platform: "windows",
        displayName: "Desktop",
        appVersion: "1.0.0",
        createdAt: 100,
        lastSeenAt: 200,
        revokedAt: null,
      },
    ]);
  });

  it("revokes a device and all of its sessions", async () => {
    const sessionUpdates: Array<{ query: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => ({
          first: async () => {
            if (sql.includes("UPDATE devices")) return deviceRow({ revoked_at: 1000 });
            return null;
          },
          run: async () => {
            sessionUpdates.push({ query: sql, values });
            return { success: true };
          },
          all: async () => ({ results: [] }),
        }),
      }),
    } as unknown as D1Database;

    const result = await revokeDevice(db, "account-1", DEVICE_ID, 1000);

    expect(result.status).toBe("revoked");
    expect(sessionUpdates).toHaveLength(1);
    expect(sessionUpdates[0].query).toContain("UPDATE sessions SET revoked_at = ? WHERE device_id = ?");
    expect(sessionUpdates[0].values).toEqual([1000, DEVICE_ID]);
  });

  it("reports another account's device as not found without revoking it", async () => {
    let revoked = false;
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({
          first: async () => null,
          run: async () => {
            if (sql.includes("UPDATE sessions")) revoked = true;
            return { success: true };
          },
          all: async () => ({ results: [] }),
        }),
      }),
    } as unknown as D1Database;

    const result = await revokeDevice(db, "account-1", DEVICE_ID, 1000);

    expect(result).toEqual({ status: "not_found" });
    expect(revoked).toBe(false);
  });

  it("rejects malformed device identifiers without querying the database", async () => {
    const db = {} as D1Database;
    await expect(revokeDevice(db, "account-1", "bad-id", 1000)).rejects.toThrow();
  });
});
