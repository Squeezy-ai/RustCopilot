import { describe, expect, it } from "vitest";
import { allowPairingAttempt } from "../src/pairing-rate-limit";
import type { D1Database } from "../src/auth";

describe("pairing attempt rate limit", () => {
  it("uses an atomic upsert and allows attempts within the configured limit", async () => {
    let query = "";
    let values: unknown[] = [];
    const db = {
      prepare: (sql: string) => {
        query = sql;
        return {
          bind: (...args: unknown[]) => {
            values = args;
            return { first: async <T>() => ({ attempts: 3 }) as T },
          };
        };
      },
    } as unknown as D1Database;

    expect(await allowPairingAttempt(db, "a".repeat(43), 1000)).toBe(true);
    expect(query).toContain("ON CONFLICT(key_hash) DO UPDATE");
    expect(query).toContain("RETURNING attempts");
    expect(values).toEqual(["a".repeat(43), 1000, 1000, -800, -800]);
  });

  it("blocks attempts above the limit", async () => {
    const db = {
      prepare: () => ({
        bind: () => ({ first: async <T>() => ({ attempts: 6 }) as T }),
      }),
    } as unknown as D1Database;
    expect(await allowPairingAttempt(db, "b".repeat(43), 1000)).toBe(false);
  });

  it("rejects raw or malformed caller identifiers", async () => {
    const db = {} as D1Database;
    await expect(allowPairingAttempt(db, "192.0.2.1", 1000)).rejects.toThrow();
  });
});
