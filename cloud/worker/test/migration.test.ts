import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const initialMigration = readFileSync(new URL("../migrations/0001_initial.sql", import.meta.url), "utf8");
const sessionMigration = readFileSync(new URL("../migrations/0002_sessions.sql", import.meta.url), "utf8");
const rateLimitMigration = readFileSync(new URL("../migrations/0003_pairing_rate_limits.sql", import.meta.url), "utf8");

describe("initial D1 migration contract", () => {
  it("creates the account, identity, device, pairing, and sync tables", () => {
    for (const table of ["accounts", "identity_links", "devices", "pairing_codes", "sync_documents"]) {
      expect(initialMigration).toMatch(new RegExp(`CREATE TABLE IF NOT EXISTS ${table}\\s*\\(`, "i"));
    }
  });

  it("enforces unique provider identities and one-time pairing hashes", () => {
    expect(initialMigration).toContain("UNIQUE (provider, provider_subject)");
    expect(initialMigration).toContain("code_hash TEXT NOT NULL UNIQUE");
    expect(initialMigration).toContain("consumed_at INTEGER");
    expect(initialMigration).toContain("CHECK (expires_at > created_at)");
  });

  it("constrains device platforms and sync payload size/JSON validity", () => {
    expect(initialMigration).toContain("CHECK (platform IN ('windows', 'android', 'web'))");
    expect(initialMigration).toContain("length(payload_json) <= 65536 AND json_valid(payload_json)");
  });

  it("stores only hashed, expiring, revocable device sessions", () => {
    expect(sessionMigration).toContain("token_hash TEXT NOT NULL UNIQUE");
    expect(sessionMigration).toContain("revoked_at INTEGER");
    expect(sessionMigration).toContain("CREATE TABLE IF NOT EXISTS sessions");
    expect(sessionMigration).toContain("CHECK (expires_at > created_at)");
    expect(sessionMigration).toContain("REFERENCES devices(id) ON DELETE CASCADE");
  });

  it("creates storage for atomic pairing attempt limits", () => {
    expect(rateLimitMigration).toContain("CREATE TABLE IF NOT EXISTS pairing_rate_limits");
    expect(rateLimitMigration).toContain("key_hash TEXT PRIMARY KEY NOT NULL");
    expect(rateLimitMigration).toContain("attempts INTEGER NOT NULL CHECK (attempts > 0)");
  });

  it("records the device that initiated a pairing code without making it an authority", () => {
    expect(initialMigration).toContain("created_by_device_id TEXT REFERENCES devices(id) ON DELETE SET NULL");
  });
});
