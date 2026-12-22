import { describe, expect, it } from "vitest";
import { consumeGoogleLoginHandoff, createGoogleLoginHandoff } from "../src/google-auth";
import type { D1Database } from "../src/auth";

function base64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

async function challengeFor(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return base64Url(new Uint8Array(digest));
}

describe("Google browser login handoff", () => {
  it("stores only a code hash with a short expiry and browser PKCE challenge", async () => {
    const prepared: Array<{ sql: string; values: unknown[] }> = [];
    let batchSize = 0;
    const db = {
      prepare: (sql: string) => {
        const statement = { sql, values: [] as unknown[] };
        prepared.push(statement);
        return { bind: (...values: unknown[]) => { statement.values = values; return statement; } };
      },
      batch: async (statements: unknown[]) => { batchSize = statements.length; return []; },
    } as unknown as D1Database;
    const challenge = "C".repeat(43);

    const code = await createGoogleLoginHandoff(db, "google-subject", challenge, 1_000);

    expect(code).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(batchSize).toBe(3);
    expect(prepared[0].sql).toContain("DELETE FROM google_login_handoffs WHERE expires_at <= ?");
    expect(prepared[1].sql).toContain("DELETE FROM google_login_handoffs WHERE consumed_at IS NOT NULL");
    expect(prepared[2].sql).toContain("INSERT INTO google_login_handoffs");
    expect(prepared[2].values[0]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(prepared[2].values[0]).not.toBe(code);
    expect(prepared[2].values.slice(1)).toEqual(["google-subject", challenge, 1_000, 1_120]);
  });

  it("consumes a handoff only with the matching PKCE verifier", async () => {
    const code = "H".repeat(43);
    const verifier = "v".repeat(43);
    let query = "";
    let values: unknown[] = [];
    const db = {
      prepare: (sql: string) => {
        query = sql;
        return { bind: (...args: unknown[]) => {
          values = args;
          return { first: async () => ({ provider_subject: "google-subject" }) };
        } };
      },
    } as unknown as D1Database;

    await expect(consumeGoogleLoginHandoff(db, code, verifier, 1_234)).resolves.toBe("google-subject");
    expect(query).toContain("consumed_at IS NULL AND expires_at > ?");
    expect(query).toContain("code_challenge = ?");
    expect(values[0]).toBe(1_234);
    expect(values[1]).toMatch(/^[A-Za-z0-9_-]{43}$/);
    expect(values[1]).not.toBe(code);
    expect(values[2]).toBe(await challengeFor(verifier));
    expect(values[3]).toBe(1_234);
  });

  it("rejects malformed or wrong-verifier handoffs before they can be consumed", async () => {
    let calls = 0;
    const db = {
      prepare: () => { calls += 1; throw new Error("database must not be queried"); },
    } as unknown as D1Database;
    await expect(consumeGoogleLoginHandoff(db, "bad", "v".repeat(43))).resolves.toBeNull();
    await expect(consumeGoogleLoginHandoff(db, "H".repeat(43), "short")).resolves.toBeNull();
    expect(calls).toBe(0);
  });
});
