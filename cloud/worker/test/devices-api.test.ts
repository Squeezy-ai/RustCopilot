import { describe, expect, it } from "vitest";
import { hashAccessToken, type D1Database } from "../src/auth";
import worker from "../src/index";

const DEVICE_A1 = "11111111-1111-4111-8111-111111111111";
const DEVICE_A2 = "22222222-2222-4222-8222-222222222222";
const DEVICE_B1 = "33333333-3333-4333-8333-333333333333";
const UNKNOWN_DEVICE = "44444444-4444-4444-8444-444444444444";

const TOKEN_A = "A".repeat(43);
const TOKEN_B = "B".repeat(43);
const BASE = "https://cloud.example.test";

interface DeviceRecord {
  id: string;
  account_id: string;
  platform: string;
  display_name: string;
  app_version: string | null;
  created_at: number;
  last_seen_at: number | null;
  revoked_at: number | null;
}

interface SessionRecord {
  id: string;
  account_id: string;
  device_id: string;
  token_hash: string;
  expires_at: number;
  revoked_at: number | null;
}

interface FakeState {
  accounts: Map<string, string>;
  devices: DeviceRecord[];
  sessions: SessionRecord[];
}

function createFakeDb(state: FakeState): D1Database {
  const normalize = (sql: string) => sql.replace(/\s+/g, " ").trim();

  return {
    prepare: (rawSql: string) => {
      const sql = normalize(rawSql);
      return {
        bind: (...values: unknown[]) => ({
          first: async <T>() => {
            if (sql.includes("FROM sessions s") && sql.includes("JOIN accounts a")) {
              const [tokenHash, now] = values as [string, number];
              const session = state.sessions.find((item) =>
                item.token_hash === tokenHash &&
                item.revoked_at === null &&
                item.expires_at > now);
              if (!session) return null;
              if (state.accounts.get(session.account_id) !== "active") return null;
              const device = state.devices.find((item) =>
                item.id === session.device_id &&
                item.account_id === session.account_id &&
                item.revoked_at === null);
              if (!device) return null;
              return { account_id: session.account_id, device_id: session.device_id } as T;
            }

            if (sql.startsWith("UPDATE devices SET revoked_at = ?")) {
              const [now, deviceId, accountId] = values as [number, string, string];
              const device = state.devices.find((item) =>
                item.id === deviceId &&
                item.account_id === accountId &&
                item.revoked_at === null);
              if (!device) return null;
              device.revoked_at = now;
              return { ...device } as T;
            }

            if (sql.startsWith("SELECT") && sql.includes("FROM devices") && sql.includes("WHERE id = ? AND account_id = ?")) {
              const [deviceId, accountId] = values as [string, string];
              const device = state.devices.find((item) =>
                item.id === deviceId && item.account_id === accountId);
              return device ? ({ ...device } as T) : null;
            }

            throw new Error(`Unexpected first() query: ${sql}`);
          },
          all: async <T>() => {
            if (sql.includes("FROM devices") && sql.includes("WHERE account_id = ? AND revoked_at IS NULL")) {
              const [accountId] = values as [string];
              const rows = state.devices
                .filter((item) => item.account_id === accountId && item.revoked_at === null)
                .sort((left, right) => left.created_at - right.created_at || left.id.localeCompare(right.id));
              return { results: rows.map((item) => ({ ...item })) as T[] };
            }
            throw new Error(`Unexpected all() query: ${sql}`);
          },
          run: async () => {
            if (sql.startsWith("UPDATE sessions SET revoked_at = ? WHERE device_id = ?")) {
              const [now, deviceId] = values as [number, string];
              for (const session of state.sessions) {
                if (session.device_id === deviceId && session.revoked_at === null) {
                  session.revoked_at = now;
                }
              }
              return { success: true };
            }
            throw new Error(`Unexpected run() query: ${sql}`);
          },
        }),
      };
    },
  } as unknown as D1Database;
}

async function seed() {
  const state: FakeState = {
    accounts: new Map([
      ["account-a", "active"],
      ["account-b", "active"],
    ]),
    devices: [
      {
        id: DEVICE_A1,
        account_id: "account-a",
        platform: "windows",
        display_name: "Gaming PC",
        app_version: "2.0.0",
        created_at: 100,
        last_seen_at: 500,
        revoked_at: null,
      },
      {
        id: DEVICE_A2,
        account_id: "account-a",
        platform: "android",
        display_name: "Phone",
        app_version: "1.2.0",
        created_at: 200,
        last_seen_at: 450,
        revoked_at: null,
      },
      {
        id: DEVICE_B1,
        account_id: "account-b",
        platform: "windows",
        display_name: "Other PC",
        app_version: null,
        created_at: 300,
        last_seen_at: 400,
        revoked_at: null,
      },
    ],
    sessions: [
      {
        id: "session-a1",
        account_id: "account-a",
        device_id: DEVICE_A1,
        token_hash: await hashAccessToken(TOKEN_A),
        expires_at: Math.floor(Date.now() / 1000) + 3600,
        revoked_at: null,
      },
      {
        id: "session-a2",
        account_id: "account-a",
        device_id: DEVICE_A2,
        token_hash: "unused-a2",
        expires_at: Math.floor(Date.now() / 1000) + 3600,
        revoked_at: null,
      },
      {
        id: "session-b1",
        account_id: "account-b",
        device_id: DEVICE_B1,
        token_hash: await hashAccessToken(TOKEN_B),
        expires_at: Math.floor(Date.now() / 1000) + 3600,
        revoked_at: null,
      },
    ],
  };
  return { state, db: createFakeDb(state) };
}

function request(path: string, options: { method?: string; token?: string; headers?: Record<string, string> } = {}) {
  const headers = new Headers(options.headers);
  if (options.token) headers.set("Authorization", `Bearer ${options.token}`);
  return new Request(`${BASE}${path}`, { method: options.method ?? "GET", headers });
}

describe("device management routes", () => {
  it("lists devices of the authenticated account without secrets", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(request("/api/v1/devices", { token: TOKEN_A }), { DB: db });

    expect(response.status).toBe(200);
    expect(response.headers.get("Cache-Control")).toBe("no-store");
    const body = await response.json() as {
      ok: boolean;
      devices: Array<Record<string, unknown>>;
    };
    expect(body.ok).toBe(true);
    expect(body.devices.map((device) => device.id)).toEqual([DEVICE_A1, DEVICE_A2]);
    expect(body.devices[0]).toEqual({
      id: DEVICE_A1,
      platform: "windows",
      displayName: "Gaming PC",
      appVersion: "2.0.0",
      createdAt: 100,
      lastSeenAt: 500,
      revokedAt: null,
    });

    const serialized = JSON.stringify(body);
    expect(serialized).not.toContain(TOKEN_A);
    expect(serialized).not.toContain(TOKEN_B);
    for (const session of state.sessions) {
      expect(serialized).not.toContain(session.token_hash);
    }
    for (const device of body.devices) {
      expect(Object.keys(device)).not.toContain("token");
      expect(Object.keys(device)).not.toContain("accessToken");
      expect(Object.keys(device)).not.toContain("tokenHash");
    }
  });

  it("rejects listing devices without authorization", async () => {
    let queried = false;
    const db = {
      prepare: () => {
        queried = true;
        throw new Error("database should not be queried");
      },
    } as unknown as D1Database;
    const [withoutHeader, badScheme] = await Promise.all([
      worker.fetch(request("/api/v1/devices"), { DB: db }),
      worker.fetch(request("/api/v1/devices", { headers: { Authorization: "Basic abc" } }), { DB: db }),
    ]);

    for (const response of [withoutHeader, badScheme]) {
      expect(response.status).toBe(401);
      expect(await response.json()).toMatchObject({ ok: false, error: { code: "UNAUTHORIZED" } });
    }
    expect(queried).toBe(false);
  });

  it("does not let an account revoke another account's device", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_B1}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );

    expect(response.status).toBe(404);
    expect(await response.json()).toMatchObject({ ok: false, error: { code: "DEVICE_NOT_FOUND" } });
    expect(state.devices.find((device) => device.id === DEVICE_B1)?.revoked_at).toBeNull();
    expect(state.sessions.find((session) => session.id === "session-b1")?.revoked_at).toBeNull();
  });

  it("revokes a device and all of its active sessions", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A2}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );

    expect(response.status).toBe(200);
    const body = await response.json() as { ok: boolean; device: Record<string, unknown>; alreadyRevoked: boolean; currentSessionRevoked: boolean };
    expect(body.ok).toBe(true);
    expect(body.alreadyRevoked).toBe(false);
    expect(body.currentSessionRevoked).toBe(false);
    expect(body.device).toMatchObject({ id: DEVICE_A2, displayName: "Phone" });
    expect(body.device.revokedAt).toEqual(expect.any(Number));
    expect(state.sessions.find((session) => session.device_id === DEVICE_A2)?.revoked_at).toEqual(expect.any(Number));
    expect(state.sessions.find((session) => session.id === "session-a1")?.revoked_at).toBeNull();

    const list = await worker.fetch(request("/api/v1/devices", { token: TOKEN_A }), { DB: db });
    const listBody = await list.json() as { devices: Array<{ id: string }> };
    expect(listBody.devices.map((device) => device.id)).toEqual([DEVICE_A1]);
  });

  it("treats a repeated revocation as idempotent", async () => {
    const { db, state } = await seed();
    const first = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A2}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );
    expect(first.status).toBe(200);
    const firstBody = await first.json() as { device: { revokedAt: number } };

    const second = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A2}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );
    expect(second.status).toBe(200);
    const secondBody = await second.json() as { ok: boolean; alreadyRevoked: boolean; device: { revokedAt: number } };
    expect(secondBody.ok).toBe(true);
    expect(secondBody.alreadyRevoked).toBe(true);
    expect(secondBody.device.revokedAt).toBe(firstBody.device.revokedAt);
    expect(state.sessions.find((session) => session.device_id === DEVICE_A2)?.revoked_at).not.toBeNull();
  });

  it("allows a device to revoke itself and invalidates its own sessions", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A1}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );

    expect(response.status).toBe(200);
    expect(await response.json()).toMatchObject({
      ok: true,
      alreadyRevoked: false,
      currentSessionRevoked: true,
    });
    expect(state.devices.find((device) => device.id === DEVICE_A1)?.revoked_at).not.toBeNull();
    expect(state.sessions.find((session) => session.id === "session-a1")?.revoked_at).not.toBeNull();

    const after = await worker.fetch(request("/api/v1/devices", { token: TOKEN_A }), { DB: db });
    expect(after.status).toBe(401);
  });

  it("revokes a device addressed by an uppercase UUID", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A1.toUpperCase()}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );

    expect(response.status).toBe(200);
    expect(await response.json()).toMatchObject({
      ok: true,
      alreadyRevoked: false,
      currentSessionRevoked: true,
      device: { id: DEVICE_A1 },
    });
    expect(state.devices.find((device) => device.id === DEVICE_A1)?.revoked_at).not.toBeNull();
  });

  it("rejects malformed and unknown device identifiers", async () => {
    const { db } = await seed();
    const malformed = await worker.fetch(
      request("/api/v1/devices/not-a-uuid", { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );
    expect(malformed.status).toBe(400);
    expect(await malformed.json()).toMatchObject({ ok: false, error: { code: "INVALID_REQUEST" } });

    const unknown = await worker.fetch(
      request(`/api/v1/devices/${UNKNOWN_DEVICE}`, { method: "DELETE", token: TOKEN_A }),
      { DB: db },
    );
    expect(unknown.status).toBe(404);
    expect(await unknown.json()).toMatchObject({ ok: false, error: { code: "DEVICE_NOT_FOUND" } });
  });

  it("rejects revocation without authorization", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(
      request(`/api/v1/devices/${DEVICE_A2}`, { method: "DELETE" }),
      { DB: db },
    );

    expect(response.status).toBe(401);
    expect(state.devices.find((device) => device.id === DEVICE_A2)?.revoked_at).toBeNull();
  });

  it("allows supported DELETE and PUT preflight methods and rejects unsupported methods", async () => {
    const env = { ALLOWED_ORIGINS: "https://app.example.test" };
    const allowed = await worker.fetch(
      new Request(`${BASE}/api/v1/devices/${DEVICE_A2}`, {
        method: "OPTIONS",
        headers: {
          Origin: "https://app.example.test",
          "Access-Control-Request-Method": "DELETE",
        },
      }),
      env,
    );
    expect(allowed.status).toBe(204);
    expect(allowed.headers.get("Access-Control-Allow-Methods")).toContain("DELETE");

    const rejected = await worker.fetch(
      new Request(`${BASE}/api/v1/devices/${DEVICE_A2}`, {
        method: "OPTIONS",
        headers: {
          Origin: "https://app.example.test",
          "Access-Control-Request-Method": "PATCH",
        },
      }),
      env,
    );
    expect(rejected.status).toBe(405);
  });

  it("fails with 503 when the database is not configured or unavailable", async () => {
    const noDb = await worker.fetch(request("/api/v1/devices", { token: TOKEN_A }), {});
    expect(noDb.status).toBe(503);

    const brokenDb = {
      prepare: () => {
        throw new Error("D1 unavailable");
      },
    } as unknown as D1Database;
    const failed = await worker.fetch(request("/api/v1/devices", { token: TOKEN_A }), { DB: brokenDb });
    expect(failed.status).toBe(503);
    expect(await failed.json()).toMatchObject({ ok: false, error: { code: "SERVICE_UNAVAILABLE" } });
  });
});
