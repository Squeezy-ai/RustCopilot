import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const migration = readFileSync(new URL("../migrations/0001_initial.sql", import.meta.url), "utf8");

describe("initial D1 migration contract", () => {
  it("creates the account, identity, device, pairing, and sync tables", () => {
    for (const table of ["accounts", "identity_links", "devices", "pairing_codes", "sync_documents", "sessions"]) {
      expect(migration).toMatch(new RegExp(`CREATE TABLE IF NOT EXISTS ${table}\\s*\\(`, "i"));
    }
  });

  it("enforces unique provider identities and one-time pairing hashes", () => {
    expect(migration).toContain("UNIQUE (provider, provider_subject)");
    expect(migration).toContain("code_hash TEXT NOT NULL UNIQUE");
    expect(migration).toContain("consumed_at INTEGER");
    expect(migration).toContain("CHECK (expires_at > created_at)");
  });

  it("constrains device platforms and sync payload size/JSON validity", () => {
    expect(migration).toContain("CHECK (platform IN ('windows', 'android', 'web'))");
    expect(migration).toContain("length(payload_json) <= 65536 AND json_valid(payload_json)");
  });

  it("stores only hashed, expiring, revocable device sessions", () => {
    expect(migration).toContain("token_hash TEXT NOT NULL UNIQUE");
    expect(migration).toContain("revoked_at INTEGER");
    expect(migration).toContain("CHECK (expires_at > created_at)");
    expect(migration).toContain("REFERENCES devices(id) ON DELETE CASCADE");
  });

  it("records the device that initiated a pairing code without making it an authority", () => {
    expect(migration).toContain("created_by_device_id TEXT REFERENCES devices(id) ON DELETE SET NULL");
  });
});
