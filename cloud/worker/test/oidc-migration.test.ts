import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const migration = readFileSync(new URL("../migrations/0005_oidc_transactions.sql", import.meta.url), "utf8");
const bindingMigration = readFileSync(new URL("../migrations/0006_oidc_link_session_binding.sql", import.meta.url), "utf8");
const cleanupMigration = readFileSync(new URL("../migrations/0007_oidc_transaction_cleanup_index.sql", import.meta.url), "utf8");

describe("OIDC transaction migrations", () => {
  it("stores hashed one-time state and nonce with expiry and optional account binding", () => {
    expect(migration).toContain("state_hash TEXT PRIMARY KEY NOT NULL");
    expect(migration).toContain("nonce_hash TEXT NOT NULL");
    expect(migration).toContain("account_id TEXT REFERENCES accounts(id)");
    expect(migration).toContain("consumed_at INTEGER");
    expect(migration).toContain("CHECK (expires_at > created_at)");
  });

  it("indexes consumed transactions so opportunistic cleanup avoids a full-table scan", () => {
    expect(cleanupMigration).toContain("idx_oidc_transactions_consumed");
    expect(cleanupMigration).toContain("WHERE consumed_at IS NOT NULL");
  });

  it("binds account-linking transactions to the initiating device session", () => {
    expect(bindingMigration).toContain("ADD COLUMN device_id TEXT REFERENCES devices(id)");
    expect(bindingMigration).toContain("ADD COLUMN session_token_hash TEXT");
    expect(bindingMigration).toContain("idx_oidc_transactions_session");
  });
});
