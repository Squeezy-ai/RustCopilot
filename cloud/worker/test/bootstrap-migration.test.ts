import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const bootstrapMigration = readFileSync(new URL("../migrations/0004_bootstrap_state.sql", import.meta.url), "utf8");

describe("bootstrap state migration contract", () => {
  it("creates a singleton bootstrap marker table", () => {
    expect(bootstrapMigration).toContain("CREATE TABLE IF NOT EXISTS bootstrap_state");
    expect(bootstrapMigration).toContain("id TEXT PRIMARY KEY NOT NULL CHECK (id = 'initial')");
    expect(bootstrapMigration).toContain("claimed_at INTEGER NOT NULL");
  });

  it("blocks bootstrap claims after any account exists", () => {
    expect(bootstrapMigration).toContain("CREATE TRIGGER IF NOT EXISTS bootstrap_state_requires_empty_accounts");
    expect(bootstrapMigration).toContain("BEFORE INSERT ON bootstrap_state");
    expect(bootstrapMigration).toContain("WHEN EXISTS (SELECT 1 FROM accounts LIMIT 1)");
    expect(bootstrapMigration).toContain("RAISE(ABORT, 'initial account already exists')");
  });
});
