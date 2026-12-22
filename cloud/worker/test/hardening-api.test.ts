import { describe, expect, it } from "vitest";
import worker from "../src/index";
import { hashAccessToken, type D1Database } from "../src/auth";

const DEVICE_TOKEN = "a".repeat(43);

describe("cloud API hardening", () => {
  it("returns structured 503 when pairing-code authentication cannot reach D1", async () => {
    const db = {
      prepare: () => {
        throw new Error("D1 unavailable");
      },
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/pairing-codes", {
        method: "POST",
        headers: { Authorization: `Bearer ${DEVICE_TOKEN}` },
      }),
      { DB: db },
    );

    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });
  });

  it("accepts only the exact application/json media type", async () => {
    const statement = {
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
          "Content-Type": "application/jsonp",
          "CF-Connecting-IP": "192.0.2.20",
        },
        body: JSON.stringify({
          secret: "b".repeat(48),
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

    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });
  });

  it("rejects non-string platform values during bootstrap", async () => {
    let batchCalls = 0;
    const statement = {
      bind: () => statement,
      run: async () => ({}),
      first: async () => ({ attempts: 1 }),
      all: async () => ({ results: [] }),
    };
    const db = {
      prepare: () => statement,
      batch: async () => {
        batchCalls += 1;
        return [];
      },
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/bootstrap", {
        method: "POST",
        headers: {
          "Content-Type": "application/json; charset=utf-8",
          "CF-Connecting-IP": "192.0.2.21",
        },
        body: JSON.stringify({
          secret: "b".repeat(48),
          platform: ["windows"],
          displayName: "Gaming PC",
        }),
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
      error: { code: "INVALID_REQUEST" },
    });
    expect(batchCalls).toBe(0);
  });

  it("rejects non-string platform values during enrollment without consuming a code", async () => {
    const queries: string[] = [];
    const statement = {
      bind: (..._values: unknown[]) => statement,
      run: async () => ({}),
      first: async () => ({ attempts: 1 }),
      all: async () => ({ results: [] }),
    };
    const db = {
      prepare: (sql: string) => {
        queries.push(sql);
        return statement;
      },
      batch: async () => [],
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/enroll", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "192.0.2.22",
        },
        body: JSON.stringify({
          code: "ABCDEFG234",
          platform: ["windows"],
          displayName: "Desktop",
        }),
      }),
      { DB: db, PAIRING_RATE_LIMIT_SECRET: "r".repeat(48) },
    );

    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });
    expect(queries).toHaveLength(1);
    expect(queries[0]).toContain("pairing_rate_limits");
  });

  it("creates the enrolled device and hashed session in one atomic D1 batch", async () => {
    const prepared: Array<{ sql: string; values: unknown[] }> = [];
    let batchStatements: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => {
          const statement = {
            sql,
            values,
            first: async () => {
              if (sql.includes("pairing_rate_limits")) return { attempts: 1 };
              if (sql.includes("UPDATE pairing_codes")) return { account_id: "account-a" };
              return null;
            },
            run: async () => ({}),
            all: async () => ({ results: [] }),
          };
          prepared.push(statement);
          return statement;
        },
      }),
      batch: async (statements: Array<{ sql: string; values: unknown[] }>) => {
        batchStatements = statements;
        return [];
      },
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/enroll", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "192.0.2.23",
        },
        body: JSON.stringify({
          code: "ABCDEFG234",
          platform: "windows",
          displayName: "Desktop",
          appVersion: "1.0.0",
        }),
      }),
      { DB: db, PAIRING_RATE_LIMIT_SECRET: "r".repeat(48) },
    );

    expect(response.status).toBe(201);
    const body = await response.json() as {
      ok: boolean;
      device: { id: string; platform: string; displayName: string };
      accessToken: string;
      expiresAt: number;
    };
    expect(body.ok).toBe(true);
    expect(body.device.platform).toBe("windows");
    expect(body.device.displayName).toBe("Desktop");
    expect(body.accessToken).toMatch(/^[A-Za-z0-9_-]{43}$/);

    expect(batchStatements).toHaveLength(2);
    expect(batchStatements[0].sql).toContain("INSERT INTO devices");
    expect(batchStatements[0].values[1]).toBe("account-a");
    expect(batchStatements[0].values[2]).toBe("windows");
    expect(batchStatements[1].sql).toContain("INSERT INTO sessions");
    expect(batchStatements[1].values[1]).toBe("account-a");
    expect(batchStatements[1].values[2]).toBe(body.device.id);
    expect(batchStatements[1].values[3]).toBe(await hashAccessToken(body.accessToken));
    expect(batchStatements[1].values[3]).not.toBe(body.accessToken);
    expect(prepared).toHaveLength(4);
  });

  it("returns structured 400 when reading the request body fails", async () => {
    const statement = {
      bind: () => statement,
      run: async () => ({}),
      first: async () => ({ attempts: 1 }),
      all: async () => ({ results: [] }),
    };
    const db = {
      prepare: () => statement,
      batch: async () => [],
    } as unknown as D1Database;
    const failingRequest = {
      url: "https://cloud.example.test/api/v1/bootstrap",
      method: "POST",
      headers: new Headers({
        "Content-Type": "application/json",
        "CF-Connecting-IP": "192.0.2.30",
      }),
      body: {
        getReader: () => ({
          read: async () => {
            throw new Error("body stream failed");
          },
          cancel: async () => {},
          releaseLock: () => {},
        }),
      },
    } as unknown as Request;

    const response = await worker.fetch(failingRequest, {
      DB: db,
      BOOTSTRAP_SECRET: "b".repeat(48),
      PAIRING_RATE_LIMIT_SECRET: "r".repeat(48),
    });

    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });
  });

  it("rejects malformed or negative Content-Length values", async () => {
    const statement = {
      bind: () => statement,
      run: async () => ({}),
      first: async () => ({ attempts: 1 }),
      all: async () => ({ results: [] }),
    };
    const db = {
      prepare: () => statement,
      batch: async () => [],
    } as unknown as D1Database;

    for (const length of ["-1", "1.5", "abc"]) {
      const request = {
        url: "https://cloud.example.test/api/v1/bootstrap",
        method: "POST",
        headers: new Headers({
          "Content-Type": "application/json",
          "Content-Length": length,
          "CF-Connecting-IP": "192.0.2.31",
        }),
        body: {
          getReader: () => ({
            read: async () => ({ done: true, value: undefined }),
            cancel: async () => {},
            releaseLock: () => {},
          }),
        },
      } as unknown as Request;
      const response = await worker.fetch(request, {
        DB: db,
        BOOTSTRAP_SECRET: "b".repeat(48),
        PAIRING_RATE_LIMIT_SECRET: "r".repeat(48),
      });
      expect(response.status).toBe(400);
      expect(await response.json()).toMatchObject({
        ok: false,
        error: { code: "INVALID_REQUEST" },
      });
    }
  });

  it("normalizes an empty appVersion to null during enrollment", async () => {
    let batchStatements: Array<{ sql: string; values: unknown[] }> = [];
    const db = {
      prepare: (sql: string) => ({
        bind: (...values: unknown[]) => {
          const statement = {
            sql,
            values,
            first: async () => {
              if (sql.includes("pairing_rate_limits")) return { attempts: 1 };
              if (sql.includes("UPDATE pairing_codes")) return { account_id: "account-a" };
              return null;
            },
            run: async () => ({}),
            all: async () => ({ results: [] }),
          };
          return statement;
        },
      }),
      batch: async (statements: Array<{ sql: string; values: unknown[] }>) => {
        batchStatements = statements;
        return [];
      },
    } as unknown as D1Database;

    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/enroll", {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "CF-Connecting-IP": "192.0.2.32",
        },
        body: JSON.stringify({
          code: "ABCDEFG234",
          platform: "android",
          displayName: "Phone",
          appVersion: "   ",
        }),
      }),
      { DB: db, PAIRING_RATE_LIMIT_SECRET: "r".repeat(48) },
    );

    expect(response.status).toBe(201);
    expect(batchStatements).toHaveLength(2);
    expect(batchStatements[0].sql).toContain("INSERT INTO devices");
    expect(batchStatements[0].values[4]).toBeNull();
  });
});
