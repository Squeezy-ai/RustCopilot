import { describe, expect, it } from "vitest";
import { authenticateRequest, createAccessSession, hashAccessToken, type D1Database } from "../src/auth";

function fakeDatabase(row: { account_id: string; device_id: string } | null = null): D1Database {
  return {
    prepare: () => ({
      bind: () => ({
        run: async () => ({ success: true }),
        first: async <T>() => row as T | null,
      }),
    }),
  } as unknown as D1Database;
}

describe("opaque access sessions", () => {
  it("creates a high-entropy bearer token and stores only its hash", async () => {
    let inserted: unknown[] = [];
    const db = {
      prepare: () => ({
        bind: (...values: unknown[]) => {
          inserted = values;
          return { run: async () => ({ success: true }), first: async () => null };
        },
      }),
    } as unknown as D1Database;

    const session = await createAccessSession(db, "account-1", "device-1", 1000, 3600);
    expect(session.token).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(session.expiresAt).toBe(4600);
    expect(inserted).toHaveLength(6);
    expect(inserted[3]).toBe(await hashAccessToken(session.token));
    expect(inserted[3]).not.toBe(session.token);
  });

  it("rejects malformed or missing bearer tokens without querying the database", async () => {
    const db = fakeDatabase({ account_id: "a", device_id: "d" });
    expect(await authenticateRequest(new Request("https://api.test"), db, 1000)).toBeNull();
    expect(await authenticateRequest(new Request("https://api.test", {
      headers: { Authorization: "Bearer short" },
    }), db, 1000)).toBeNull();
  });

  it("returns only the account and device for a valid session", async () => {
    const db = fakeDatabase({ account_id: "account-1", device_id: "device-1" });
    const request = new Request("https://api.test", {
      headers: { Authorization: "Bearer " + "a".repeat(43) },
    });
    expect(await authenticateRequest(request, db, 1000)).toEqual({
      accountId: "account-1",
      deviceId: "device-1",
    });
  });

  it("rejects session lifetimes outside the supported range", async () => {
    await expect(createAccessSession(fakeDatabase(), "a", "d", 1000, 30)).rejects.toThrow();
    await expect(createAccessSession(fakeDatabase(), "a", "d", 1000, 60 * 60 * 24 * 31)).rejects.toThrow();
  });
});
