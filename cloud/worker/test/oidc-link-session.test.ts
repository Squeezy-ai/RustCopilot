import { describe, expect, it } from "vitest";
import { isOidcLinkSessionActive, type ConsumedOidcTransaction } from "../src/oidc-transactions";
import type { D1Database } from "../src/auth";

const transaction: ConsumedOidcTransaction = {
  nonceHash: "nonce-hash",
  accountId: "account-1",
  deviceId: "device-1",
  sessionTokenHash: "session-hash",
  webCodeChallenge: null,
};

describe("OIDC account-link session binding", () => {
  it("rejects a transaction without a complete session binding", async () => {
    const db = { prepare: () => { throw new Error("database must not be queried"); } } as unknown as D1Database;
    await expect(isOidcLinkSessionActive(db, { ...transaction, sessionTokenHash: null })).resolves.toBe(false);
  });

  it("checks the exact session, device and active account at callback time", async () => {
    let sql = "";
    let values: unknown[] = [];
    const db = {
      prepare: (query: string) => {
        sql = query;
        return { bind: (...args: unknown[]) => {
          values = args;
          return { first: async () => ({ id: "session-row" }) };
        } };
      },
    } as unknown as D1Database;
    await expect(isOidcLinkSessionActive(db, transaction, 1234)).resolves.toBe(true);
    expect(sql).toContain("s.token_hash = ?");
    expect(sql).toContain("s.revoked_at IS NULL");
    expect(sql).toContain("d.revoked_at IS NULL");
    expect(values).toEqual(["account-1", "device-1", "session-hash", 1234]);
  });

  it("rejects a revoked or expired session when no active row matches", async () => {
    const db = {
      prepare: () => ({ bind: () => ({ first: async () => null }) }),
    } as unknown as D1Database;
    await expect(isOidcLinkSessionActive(db, transaction, 1234)).resolves.toBe(false);
  });
});
