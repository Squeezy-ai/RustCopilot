import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const migration = readFileSync(new URL("../migrations/0005_oidc_transactions.sql", import.meta.url), "utf8");

describe("OIDC transaction migration", () => {
  it("stores hashed one-time state and nonce with expiry and optional account binding", () => {
    expect(migration).toContain("state_hash TEXT PRIMARY KEY NOT NULL");
    expect(migration).toContain("nonce_hash TEXT NOT NULL");
    expect(migration).toContain("account_id TEXT REFERENCES accounts(id)");
    expect(migration).toContain("consumed_at INTEGER");
    expect(migration).toContain("CHECK (expires_at > created_at)");
  });
});
