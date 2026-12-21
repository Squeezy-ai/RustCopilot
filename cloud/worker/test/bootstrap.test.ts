import { describe, expect, it } from "vitest";
import { createInitialAccount } from "../src/bootstrap";
import type { D1Database } from "../src/auth";

describe("first account bootstrap", () => {
  it("creates account, first device and hashed session in one atomic D1 batch", async () => {
    const statements: Array<{ sql: string; values: unknown[] }> = [];
    let batchCalls = 0;
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => {
          const statement = { sql, values };
          statements.push(statement);
          return statement;
        },
        first: async () => null,
      }),
      batch: async (items: Array<{ sql: string; values: unknown[] }>) => {
        batchCalls += 1;
        expect(items).toHaveLength(4);
        return [];
      },
    } as unknown as D1Database;

    const result = await createInitialAccount(db, {
      displayName: "My Windows PC",
      platform: "windows",
      appVersion: "0.7.7",
      nowSeconds: 1000,
    });

    expect(result.status).toBe("created");
    if (result.status !== "created") return;
    expect(result.accessToken).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(result.expiresAt).toBe(1000 + 7 * 24 * 60 * 60);
    expect(batchCalls).toBe(1);
    expect(statements).toHaveLength(4);
    expect(statements[0].sql).toContain("bootstrap_state");
    expect(statements[1].sql).toContain("INSERT INTO accounts");
    expect(statements[2].sql).toContain("INSERT INTO devices");
    expect(statements[3].sql).toContain("INSERT INTO sessions");
    expect(statements[3].values[3]).not.toBe(result.accessToken);
  });

  it("reports an already-claimed bootstrap marker without creating another account", async () => {
    let batchCalls = 0;
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({ sql }),
        first: async () => sql.includes("SELECT id FROM bootstrap_state") ? { id: "initial" } : null,
      }),
      batch: async () => {
        batchCalls += 1;
        throw new Error("unique constraint");
      },
    } as unknown as D1Database;

    const result = await createInitialAccount(db, {
      displayName: "Second PC",
      platform: "windows",
      nowSeconds: 1000,
    });
    expect(result).toEqual({ status: "already_claimed" });
    expect(batchCalls).toBe(1);
  });

  it("refuses bootstrap when an account already exists without a bootstrap marker", async () => {
    const db = {
      prepare: (sql: string) => ({
        bind: () => ({ sql }),
        first: async () => sql.includes("SELECT id FROM accounts")
          ? { id: "existing-account" }
          : null,
      }),
      batch: async () => {
        throw new Error("initial account already exists");
      },
    } as unknown as D1Database;

    const result = await createInitialAccount(db, {
      displayName: "Another PC",
      platform: "windows",
      nowSeconds: 1000,
    });
    expect(result).toEqual({ status: "already_claimed" });
  });

  it("rejects invalid device names before touching the database", async () => {
    const db = {} as D1Database;
    await expect(createInitialAccount(db, {
      displayName: " ".repeat(81),
      platform: "windows",
    })).rejects.toThrow();
  });
});
