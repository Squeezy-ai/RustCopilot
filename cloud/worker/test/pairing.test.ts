import { describe, expect, it } from "vitest";
import { consumePairingCode, issuePairingCode } from "../src/pairing";
import type { D1Database } from "../src/auth";

describe("single-use device pairing codes", () => {
  it("stores only a hash and returns a short-lived code", async () => {
    let inserted: unknown[] = [];
    const db = {
      prepare: () => ({
        bind: (...values: unknown[]) => {
          inserted = values;
          return { run: async () => ({ success: true }) };
        },
      }),
    } as unknown as D1Database;

    const result = await issuePairingCode(db, { accountId: "account-1", deviceId: "device-1" }, 1000);
    expect(result.code).toMatch(/^[A-HJ-NP-Z2-9]{10}$/);
    expect(result.expiresAt).toBe(1300);
    expect(inserted).toHaveLength(6);
    expect(inserted[1]).toBe("account-1");
    expect(inserted[2]).toBe("device-1");
    expect(inserted[3]).not.toBe(result.code);
  });

  it("rejects malformed codes without querying the database", async () => {
    let queried = false;
    const db = {
      prepare: () => {
        queried = true;
        throw new Error("should not query");
      },
    } as unknown as D1Database;
    expect(await consumePairingCode(db, "not-a-code", 1000)).toBeNull();
    expect(queried).toBe(false);
  });

  it("returns the account only when the atomic consume update returns a row", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({
          first: async <T>() => ({ account_id: "account-1" }) as T,
        }),
      }),
    } as unknown as D1Database;
    expect(await consumePairingCode(db, "ABCDEFGH23", 1000)).toBe("account-1");
  });

  it("returns null for expired or already-consumed codes", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({ first: async () => null }),
      }),
    } as unknown as D1Database;
    expect(await consumePairingCode(db, "ABCDEFGH23", 1000)).toBeNull();
  });

  it("rejects unsafe pairing lifetimes", async () => {
    const db = {} as D1Database;
    await expect(issuePairingCode(db, { accountId: "a", deviceId: "d" }, 1000, 30)).rejects.toThrow();
    await expect(issuePairingCode(db, { accountId: "a", deviceId: "d" }, 1000, 901)).rejects.toThrow();
  });
});
