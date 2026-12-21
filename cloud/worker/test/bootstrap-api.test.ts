import { describe, expect, it } from "vitest";
import worker from "../src/index";
import type { D1Database } from "../src/auth";

describe("first account bootstrap route", () => {
  it("fails closed when the bootstrap secret or database is not configured", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/bootstrap", { method: "POST" }),
      {},
    );
    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });
  });

  it("rate-limits before checking the one-time setup credential", async () => {
    let statement: {
      bind: () => typeof statement;
      run: () => Promise<unknown>;
      first: () => Promise<{ attempts: number }>;
      all: () => Promise<{ results: unknown[] }>;
    };
    statement = {
      bind: () => statement,
      run: async () => ({}),
      first: async () => ({ attempts: 1 }),
      all: async () => ({ results: [] }),
    };
    const db = {
      prepare: () => statement,
      batch: async () => [],
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/bootstrap", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "192.0.2.10",
        },
        body: JSON.stringify({
          secret: "incorrect-bootstrap-secret",
          platform: "windows",
          displayName: "Gaming PC",
        }),
      }),
      {
        DB: db,
        BOOTSTRAP_SECRET: "b".repeat(48),
        PAIRING_RATE_LIMIT_SECRET: "r".repeat(48),
      },
    );
    expect(response.status).toBe(401);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "BOOTSTRAP_SECRET_INVALID" },
    });
  });

  it("requires Cloudflare caller identity before reading the request body", async () => {
    const db = {
      prepare: () => {
        throw new Error("database should not be queried");
      },
      batch: async () => [],
    } as unknown as D1Database;
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/bootstrap", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ secret: "x".repeat(48) }),
      }),
      {
        DB: db,
        BOOTSTRAP_SECRET: "b".repeat(48),
        PAIRING_RATE_LIMIT_SECRET: "r".repeat(48),
      },
    );
    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "BAD_REQUEST" },
    });
  });
});
