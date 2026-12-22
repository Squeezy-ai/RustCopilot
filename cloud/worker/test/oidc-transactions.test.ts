import { describe, expect, it } from "vitest";
import { createOidcTransaction } from "../src/oidc-transactions";
import type { D1Database } from "../src/auth";

describe("OIDC transaction creation", () => {
  it("atomically removes expired and consumed states before storing only new hashes", async () => {
    const prepared: Array<{ sql: string; values: unknown[] }> = [];
    let batchSize = 0;
    const db = {
      prepare: (sql: string) => {
        const statement = { sql, values: [] as unknown[] };
        prepared.push(statement);
        return {
          bind: (...values: unknown[]) => {
            statement.values = values;
            return statement;
          },
        };
      },
      batch: async (statements: unknown[]) => {
        batchSize = statements.length;
        return [];
      },
    } as unknown as D1Database;

    const transaction = await createOidcTransaction(db, null, null, null, 1_000);

    expect(batchSize).toBe(3);
    expect(prepared[0].sql).toContain("DELETE FROM oidc_transactions WHERE expires_at <= ?");
    expect(prepared[0].values).toEqual([1_000]);
    expect(prepared[1].sql).toContain("DELETE FROM oidc_transactions WHERE consumed_at IS NOT NULL");
    expect(prepared[2].sql).toContain("INSERT INTO oidc_transactions");
    expect(prepared[2].values[0]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(prepared[2].values[1]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(prepared[2].values[0]).not.toBe(transaction.state);
    expect(prepared[2].values[1]).not.toBe(transaction.nonce);
    expect(prepared[2].values[2]).toBeNull();
    expect(prepared[2].values[5]).toBe(1_000);
    expect(prepared[2].values[6]).toBe(1_600);
    expect(transaction.expiresAt).toBe(1_600);
  });

  it("rejects incomplete account-link bindings before writing", async () => {
    let batchCalled = false;
    const db = {
      prepare: () => { throw new Error("must not prepare statements"); },
      batch: async () => { batchCalled = true; return []; },
    } as unknown as D1Database;
    await expect(createOidcTransaction(db, "account-1", null, null, 1_000)).rejects.toThrow();
    expect(batchCalled).toBe(false);
  });
});
