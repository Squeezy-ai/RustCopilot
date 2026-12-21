import { describe, expect, it } from "vitest";
import { hashAccessToken, type D1Database } from "../src/auth";
import { DEFAULT_SYNC_DOCUMENT, type SyncDocument } from "../src/sync";
import worker from "../src/index";

const BASE = "https://cloud.example.test";
const TOKEN_A = "A".repeat(43);
const TOKEN_B = "B".repeat(43);
const DEVICE_A = "11111111-1111-4111-8111-111111111111";
const DEVICE_B = "22222222-2222-4222-8222-222222222222";

const validDocument: SyncDocument = {
  schemaVersion: 1,
  preferences: {
    ui: { theme: "PRO Dark", fontScale: 1 },
    notifications: {
      soundEnabled: true,
      popupEnabled: true,
      onRaid: true,
      onAlarm: true,
      onTracker: false,
    },
  },
};

interface SyncRowRecord {
  schema_version: number;
  revision: number;
  payload_json: string;
  updated_at: number;
}

interface FakeState {
  accounts: Map<string, string>;
  devices: Array<{ id: string; account_id: string; revoked_at: number | null }>;
  sessions: Array<{
    account_id: string;
    device_id: string;
    token_hash: string;
    expires_at: number;
    revoked_at: number | null;
  }>;
  docs: Map<string, SyncRowRecord>;
  failOn: string | null;
  queries: string[];
}

function createFakeDb(state: FakeState): D1Database {
  const normalize = (sql: string) => sql.replace(/\s+/g, " ").trim();

  return {
    prepare: (rawSql: string) => {
      const sql = normalize(rawSql);
      return {
        bind: (...values: unknown[]) => ({
          first: async <T>() => {
            state.queries.push(sql);
            if (state.failOn && sql.includes(state.failOn)) {
              throw new Error("SQLITE_INTERNAL: table sync_documents secret=top-secret-value");
            }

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

            if (sql.startsWith("SELECT schema_version, revision, payload_json, updated_at FROM sync_documents")) {
              const [accountId] = values as [string];
              const row = state.docs.get(accountId);
              return row ? ({ ...row } as T) : null;
            }

            if (sql.startsWith("SELECT schema_version, revision FROM sync_documents")) {
              const [accountId] = values as [string];
              const row = state.docs.get(accountId);
              return row ? ({ schema_version: row.schema_version, revision: row.revision } as T) : null;
            }

            if (sql.startsWith("INSERT INTO sync_documents")) {
              const [accountId, payload, now] = values as [string, string, number];
              if (state.docs.has(accountId)) return null;
              state.docs.set(accountId, {
                schema_version: 1,
                revision: 1,
                payload_json: payload,
                updated_at: now,
              });
              return { revision: 1, updated_at: now } as T;
            }

            if (sql.startsWith("UPDATE sync_documents")) {
              const [payload, now, accountId, expected] = values as [string, number, string, number];
              const row = state.docs.get(accountId);
              if (!row || row.schema_version !== 1 || row.revision !== expected) return null;
              row.revision = expected + 1;
              row.payload_json = payload;
              row.updated_at = now;
              return { revision: row.revision, updated_at: now } as T;
            }

            throw new Error(`Unexpected query: ${sql}`);
          },
          run: async () => ({ success: true }),
          all: async () => ({ results: [] }),
        }),
      };
    },
  } as unknown as D1Database;
}

async function seed(options: { docs?: Record<string, SyncRowRecord> } = {}) {
  const state: FakeState = {
    accounts: new Map([
      ["account-a", "active"],
      ["account-b", "active"],
    ]),
    devices: [
      { id: DEVICE_A, account_id: "account-a", revoked_at: null },
      { id: DEVICE_B, account_id: "account-b", revoked_at: null },
    ],
    sessions: [
      {
        account_id: "account-a",
        device_id: DEVICE_A,
        token_hash: await hashAccessToken(TOKEN_A),
        expires_at: Math.floor(Date.now() / 1000) + 3600,
        revoked_at: null,
      },
      {
        account_id: "account-b",
        device_id: DEVICE_B,
        token_hash: await hashAccessToken(TOKEN_B),
        expires_at: Math.floor(Date.now() / 1000) + 3600,
        revoked_at: null,
      },
    ],
    docs: new Map(Object.entries(options.docs ?? {})),
    failOn: null,
    queries: [],
  };
  return { state, db: createFakeDb(state) };
}

function storedRow(overrides: Partial<SyncRowRecord> = {}): SyncRowRecord {
  return {
    schema_version: 1,
    revision: 1,
    payload_json: JSON.stringify(validDocument),
    updated_at: 1000,
    ...overrides,
  };
}

interface RequestOptions {
  method?: string;
  token?: string;
  headers?: Record<string, string>;
  body?: string;
  streamBody?: string;
}

function request(path: string, options: RequestOptions = {}) {
  const headers = new Headers(options.headers);
  if (options.token) headers.set("Authorization", `Bearer ${options.token}`);
  if (options.body !== undefined && !headers.has("Content-Type")) {
    headers.set("Content-Type", "application/json");
  }
  const init: RequestInit & { duplex?: "half" } = {
    method: options.method ?? "GET",
    headers,
  };
  if (options.streamBody !== undefined) {
    headers.set("Content-Type", "application/json");
    init.body = new ReadableStream({
      start(controller) {
        controller.enqueue(new TextEncoder().encode(options.streamBody));
        controller.close();
      },
    });
    init.duplex = "half";
  } else if (options.body !== undefined) {
    init.body = options.body;
  }
  return new Request(`${BASE}${path}`, init);
}

function putSync(db: D1Database, token: string | undefined, body: string, extraHeaders: Record<string, string> = {}) {
  return worker.fetch(
    request("/api/v1/sync", {
      method: "PUT",
      token,
      headers: extraHeaders,
      body,
    }),
    { DB: db },
  );
}

describe("settings sync routes", () => {
  it("requires authorization for GET and PUT", async () => {
    const { db, state } = await seed();
    const responses = await Promise.all([
      worker.fetch(request("/api/v1/sync"), { DB: db }),
      worker.fetch(request("/api/v1/sync", { headers: { Authorization: "Basic abc" } }), { DB: db }),
      worker.fetch(request("/api/v1/sync", { token: "C".repeat(43) }), { DB: db }),
      worker.fetch(request("/api/v1/sync", {
        method: "PUT",
        headers: { "If-None-Match": "*", "Content-Type": "application/json" },
        body: JSON.stringify(validDocument),
      }), { DB: db }),
    ]);
    for (const response of responses) {
      expect(response.status).toBe(401);
      expect(await response.json()).toMatchObject({ ok: false, error: { code: "UNAUTHORIZED" } });
      expect(response.headers.get("Cache-Control")).toBe("no-store");
    }
    expect(state.docs.size).toBe(0);
  });

  it("returns defaults at revision 0 for GET without creating a row", async () => {
    const { db, state } = await seed();
    const response = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });

    expect(response.status).toBe(200);
    expect(response.headers.get("Cache-Control")).toBe("no-store");
    expect(await response.json()).toEqual({
      ok: true,
      document: DEFAULT_SYNC_DOCUMENT,
      revision: 0,
      updatedAt: null,
    });
    expect(state.docs.size).toBe(0);
  });

  it("returns the stored document only to its owner account", async () => {
    const otherDoc: SyncDocument = {
      ...validDocument,
      preferences: {
        ...validDocument.preferences,
        ui: { theme: "Other Theme", fontScale: 1.2 },
      },
    };
    const { db } = await seed({
      docs: {
        "account-a": storedRow({
          revision: 4,
          updated_at: 2000,
          payload_json: JSON.stringify(validDocument),
        }),
        "account-b": storedRow({
          revision: 9,
          updated_at: 3000,
          payload_json: JSON.stringify(otherDoc),
        }),
      },
    });

    const responseA = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });
    expect(responseA.status).toBe(200);
    expect(await responseA.json()).toMatchObject({
      ok: true,
      document: validDocument,
      revision: 4,
      updatedAt: 2000,
    });

    const responseB = await worker.fetch(request("/api/v1/sync", { token: TOKEN_B }), { DB: db });
    expect(responseB.status).toBe(200);
    const bodyB = await responseB.json() as { document: SyncDocument };
    expect(bodyB.document.preferences.ui.theme).toBe("Other Theme");
    expect(bodyB.document.preferences.ui.fontScale).toBe(1.2);
  });

  it("creates revision 1 only with If-None-Match: *", async () => {
    const { db, state } = await seed();
    const payload = JSON.stringify({
      ...validDocument,
      preferences: {
        ...validDocument.preferences,
        ui: { theme: "  Night  ", fontScale: 1.1 },
      },
    });
    const response = await putSync(db, TOKEN_A, payload, { "If-None-Match": "*" });

    expect(response.status).toBe(200);
    expect(response.headers.get("Cache-Control")).toBe("no-store");
    const body = await response.json() as { ok: boolean; revision: number; updatedAt: number };
    expect(body.ok).toBe(true);
    expect(body.revision).toBe(1);
    expect(body.updatedAt).toEqual(expect.any(Number));

    const saved = state.docs.get("account-a");
    expect(saved?.revision).toBe(1);
    expect(JSON.parse(saved!.payload_json).preferences.ui.theme).toBe("Night");
    expect(state.docs.has("account-b")).toBe(false);

    const repeated = await putSync(db, TOKEN_A, JSON.stringify(validDocument), { "If-None-Match": "*" });
    expect(repeated.status).toBe(409);
    expect(await repeated.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_CONFLICT" },
      revision: 1,
    });
    expect(JSON.parse(state.docs.get("account-a")!.payload_json).preferences.ui.theme).toBe("Night");
  });

  it("updates with a matching If-Match revision and increments once", async () => {
    const { db, state } = await seed({ docs: { "account-a": storedRow({ revision: 2, updated_at: 1000 }) } });
    const updated: SyncDocument = {
      ...validDocument,
      preferences: {
        ...validDocument.preferences,
        notifications: { ...validDocument.preferences.notifications, onTracker: true },
      },
    };
    const response = await putSync(db, TOKEN_A, JSON.stringify(updated), { "If-Match": "\"2\"" });

    expect(response.status).toBe(200);
    expect(await response.json()).toMatchObject({ ok: true, revision: 3 });
    expect(state.docs.get("account-a")?.revision).toBe(3);
    expect(JSON.parse(state.docs.get("account-a")!.payload_json).preferences.notifications.onTracker).toBe(true);
    expect(state.docs.has("account-b")).toBe(false);
  });

  it("returns 409 without overwriting data on a stale If-Match", async () => {
    const { db, state } = await seed({
      docs: { "account-a": storedRow({ revision: 3, updated_at: 1000 }) },
    });
    const stale: SyncDocument = {
      ...validDocument,
      preferences: {
        ...validDocument.preferences,
        ui: { theme: "Stale Theme", fontScale: 1.4 },
      },
    };
    const response = await putSync(db, TOKEN_A, JSON.stringify(stale), { "If-Match": "\"2\"" });

    expect(response.status).toBe(409);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_CONFLICT" },
      revision: 3,
    });
    const row = state.docs.get("account-a")!;
    expect(row.revision).toBe(3);
    expect(JSON.parse(row.payload_json).preferences.ui.theme).toBe("PRO Dark");
  });

  it("returns 409 when If-Match targets a missing document", async () => {
    const { db, state } = await seed();
    const response = await putSync(db, TOKEN_A, JSON.stringify(validDocument), { "If-Match": "\"1\"" });

    expect(response.status).toBe(409);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_CONFLICT" },
      revision: null,
    });
    expect(state.docs.size).toBe(0);
  });

  it("returns 428 when no precondition is sent", async () => {
    const { db, state } = await seed();
    const response = await putSync(db, TOKEN_A, JSON.stringify(validDocument));

    expect(response.status).toBe(428);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "PRECONDITION_REQUIRED" },
    });
    expect(state.docs.size).toBe(0);
  });

  it.each([
    ["both headers", { "If-Match": "\"1\"", "If-None-Match": "*" }],
    ["unquoted If-Match", { "If-Match": "1" }],
    ["zero If-Match", { "If-Match": "\"0\"" }],
    ["leading-zero If-Match", { "If-Match": "\"01\"" }],
    ["negative If-Match", { "If-Match": "\"-1\"" }],
    ["weak If-Match", { "If-Match": "W/\"1\"" }],
    ["multiple If-Match values", { "If-Match": "\"1\", \"2\"" }],
    ["unsafe If-Match integer", { "If-Match": "\"99999999999999999999\"" }],
    ["quoted If-None-Match", { "If-None-Match": "\"1\"" }],
    ["weak wildcard", { "If-None-Match": "W/*" }],
  ])("rejects a malformed precondition: %s", async (_name, headers) => {
    const { db, state } = await seed();
    const response = await putSync(db, TOKEN_A, JSON.stringify(validDocument), headers);

    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_PRECONDITION" },
    });
    expect(state.docs.size).toBe(0);
  });

  it("rejects unknown fields, wrong types, and unsupported schema versions", async () => {
    const { db, state } = await seed();
    const invalidPayloads: unknown[] = [
      { ...validDocument, accountId: "account-b" },
      { ...validDocument, schemaVersion: 2 },
      { ...validDocument, schemaVersion: "1" },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { ...validDocument.preferences.ui, extra: 1 } },
      },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { theme: "x".repeat(41), fontScale: 1 } },
      },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { theme: "   ", fontScale: 1 } },
      },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { theme: "PRO Dark", fontScale: 0.79 } },
      },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { theme: "PRO Dark", fontScale: 1.51 } },
      },
      {
        ...validDocument,
        preferences: { ...validDocument.preferences, ui: { theme: "PRO Dark", fontScale: "1" } },
      },
      {
        ...validDocument,
        preferences: {
          ...validDocument.preferences,
          notifications: { ...validDocument.preferences.notifications, onRaid: 1 },
        },
      },
      {
        ...validDocument,
        preferences: {
          ui: validDocument.preferences.ui,
          notifications: { soundEnabled: true },
        },
      },
    ];

    for (const payload of invalidPayloads) {
      const response = await putSync(db, TOKEN_A, JSON.stringify(payload), { "If-None-Match": "*" });
      expect(response.status).toBe(400);
      expect(await response.json()).toMatchObject({
        ok: false,
        error: { code: "INVALID_SYNC_DOCUMENT" },
      });
    }

    const malformed = await putSync(db, TOKEN_A, "{not json", { "If-None-Match": "*" });
    expect(malformed.status).toBe(400);
    expect(await malformed.json()).toMatchObject({ ok: false, error: { code: "INVALID_REQUEST" } });

    const arrayBody = await putSync(db, TOKEN_A, JSON.stringify([validDocument]), {
      "If-None-Match": "*",
    });
    expect(arrayBody.status).toBe(400);
    expect(await arrayBody.json()).toMatchObject({ ok: false, error: { code: "INVALID_REQUEST" } });

    const wrongType = await putSync(db, TOKEN_A, JSON.stringify(validDocument), {
      "If-None-Match": "*",
      "Content-Type": "text/plain",
    });
    expect(wrongType.status).toBe(400);
    expect(await wrongType.json()).toMatchObject({ ok: false, error: { code: "INVALID_REQUEST" } });

    const empty = await putSync(db, TOKEN_A, "", { "If-None-Match": "*" });
    expect(empty.status).toBe(400);
    expect(state.docs.size).toBe(0);
  });

  it("enforces the 8 KiB body limit by Content-Length and by streamed bytes", async () => {
    const { db, state } = await seed();
    const base = JSON.stringify(validDocument);
    const exact = base + " ".repeat(8192 - base.length);
    const over = base + " ".repeat(8193 - base.length);

    const exactResponse = await putSync(db, TOKEN_A, exact, { "If-None-Match": "*" });
    expect(exactResponse.status).toBe(200);
    expect(state.docs.get("account-a")?.revision).toBe(1);

    const declaredOver = await putSync(db, TOKEN_B, over, { "If-None-Match": "*" });
    expect(declaredOver.status).toBe(400);
    expect(await declaredOver.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });

    // No Content-Length: body arrives as a stream.
    const streamedOver = await worker.fetch(
      request("/api/v1/sync", {
        method: "PUT",
        token: TOKEN_B,
        headers: { "If-None-Match": "*" },
        streamBody: over,
      }),
      { DB: db },
    );
    expect(streamedOver.status).toBe(400);
    expect(await streamedOver.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });

    // Declared Content-Length lies about the real streamed size.
    const lyingLength = await worker.fetch(
      request("/api/v1/sync", {
        method: "PUT",
        token: TOKEN_B,
        headers: { "If-None-Match": "*", "Content-Length": "10" },
        streamBody: over,
      }),
      { DB: db },
    );
    expect(lyingLength.status).toBe(400);
    expect(await lyingLength.json()).toMatchObject({
      ok: false,
      error: { code: "INVALID_REQUEST" },
    });

    expect(state.docs.has("account-b")).toBe(false);
    expect(state.docs.get("account-a")?.revision).toBe(1);
  });

  it("keeps unsupported stored schema versions read-only", async () => {
    const { db, state } = await seed({
      docs: {
        "account-a": storedRow({
          schema_version: 2,
          revision: 7,
          payload_json: JSON.stringify({ schemaVersion: 2 }),
          updated_at: 500,
        }),
      },
    });

    const getResponse = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });
    expect(getResponse.status).toBe(409);
    expect(await getResponse.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_SCHEMA_UNSUPPORTED" },
      schemaVersion: 2,
      revision: 7,
    });

    const putMatch = await putSync(db, TOKEN_A, JSON.stringify(validDocument), { "If-Match": "\"7\"" });
    expect(putMatch.status).toBe(409);
    expect(await putMatch.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_SCHEMA_UNSUPPORTED" },
      schemaVersion: 2,
      revision: 7,
    });

    const putCreate = await putSync(db, TOKEN_A, JSON.stringify(validDocument), { "If-None-Match": "*" });
    expect(putCreate.status).toBe(409);
    expect(await putCreate.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_SCHEMA_UNSUPPORTED" },
      schemaVersion: 2,
      revision: 7,
    });

    const row = state.docs.get("account-a")!;
    expect(row.schema_version).toBe(2);
    expect(row.revision).toBe(7);
    expect(row.payload_json).toBe(JSON.stringify({ schemaVersion: 2 }));
  });

  it("does not allow another account's token to read or modify the document", async () => {
    const { db, state } = await seed({
      docs: { "account-a": storedRow({ revision: 5, updated_at: 1000 }) },
    });
    const otherDocument: SyncDocument = {
      ...validDocument,
      preferences: {
        ...validDocument.preferences,
        ui: { theme: "Account B", fontScale: 1 },
      },
    };

    const read = await worker.fetch(request("/api/v1/sync", { token: TOKEN_B }), { DB: db });
    expect(read.status).toBe(200);
    expect(await read.json()).toMatchObject({
      ok: true,
      document: DEFAULT_SYNC_DOCUMENT,
      revision: 0,
      updatedAt: null,
    });

    const writeB = await putSync(db, TOKEN_B, JSON.stringify(otherDocument), {
      "If-Match": "\"5\"",
    });
    expect(writeB.status).toBe(409);
    expect(await writeB.json()).toMatchObject({
      ok: false,
      error: { code: "SYNC_CONFLICT" },
      revision: null,
    });
    expect(state.docs.get("account-a")?.revision).toBe(5);
    expect(JSON.parse(state.docs.get("account-a")!.payload_json).preferences.ui.theme).toBe("PRO Dark");

    // A first write by B creates only B's row.
    const createB = await putSync(db, TOKEN_B, JSON.stringify(otherDocument), { "If-None-Match": "*" });
    expect(createB.status).toBe(200);
    expect(state.docs.get("account-a")?.revision).toBe(5);
    expect(state.docs.get("account-b")?.revision).toBe(1);
  });

  it("hides D1 failures and never leaks internal details or tokens", async () => {
    const { db, state } = await seed({
      docs: { "account-a": storedRow({ revision: 2, updated_at: 1000 }) },
    });

    state.failOn = "sync_documents";
    const readFailed = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });
    expect(readFailed.status).toBe(503);
    const readText = await readFailed.text();
    expect(JSON.parse(readText)).toMatchObject({
      ok: false,
      error: { code: "SYNC_UNAVAILABLE" },
    });
    expect(readText).not.toContain("SQLITE_INTERNAL");
    expect(readText).not.toContain("top-secret-value");
    expect(readText).not.toContain(TOKEN_A);
    expect(readFailed.headers.get("Cache-Control")).toBe("no-store");

    const writeFailed = await putSync(db, TOKEN_A, JSON.stringify(validDocument), { "If-Match": "\"2\"" });
    expect(writeFailed.status).toBe(503);
    const writeText = await writeFailed.text();
    expect(JSON.parse(writeText)).toMatchObject({
      ok: false,
      error: { code: "SYNC_UNAVAILABLE" },
    });
    expect(writeText).not.toContain("SQLITE_INTERNAL");
    expect(writeText).not.toContain("top-secret-value");

    state.failOn = "FROM sessions s";
    const authFailed = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });
    expect(authFailed.status).toBe(503);
    const authText = await authFailed.text();
    expect(JSON.parse(authText)).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });
    expect(authText).not.toContain("SQLITE_INTERNAL");
    expect(authText).not.toContain("top-secret-value");

    const noDb = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), {});
    expect(noDb.status).toBe(503);
    expect(await noDb.json()).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });

    const brokenDb = {
      prepare: () => {
        throw new Error("D1 unavailable: hidden connection string");
      },
    } as unknown as D1Database;
    const broken = await putSync(brokenDb, TOKEN_A, JSON.stringify(validDocument), { "If-Match": "\"2\"" });
    expect(broken.status).toBe(503);
    const brokenText = await broken.text();
    expect(brokenText).not.toContain("hidden connection string");
  });

  it("fails with 503 when a stored payload is corrupted, without exposing it", async () => {
    const { db } = await seed({
      docs: {
        "account-a": storedRow({
          schema_version: 1,
          revision: 2,
          payload_json: "{\"schemaVersion\":1,\"secret\":\"corrupted-secret\"}",
        }),
      },
    });
    const response = await worker.fetch(request("/api/v1/sync", { token: TOKEN_A }), { DB: db });
    expect(response.status).toBe(503);
    const text = await response.text();
    expect(JSON.parse(text)).toMatchObject({
      ok: false,
      error: { code: "SYNC_UNAVAILABLE" },
    });
    expect(text).not.toContain("corrupted-secret");
  });

  it("allows PUT and conditional headers in CORS preflight for exact origins only", async () => {
    const env = { ALLOWED_ORIGINS: "https://app.example.test" };
    const preflight = await worker.fetch(
      new Request(`${BASE}/api/v1/sync`, {
        method: "OPTIONS",
        headers: {
          Origin: "https://app.example.test",
          "Access-Control-Request-Method": "PUT",
          "Access-Control-Request-Headers": "content-type, if-match, if-none-match",
        },
      }),
      env,
    );
    expect(preflight.status).toBe(204);
    expect(preflight.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(preflight.headers.get("Access-Control-Allow-Methods")).toContain("PUT");
    const allowedHeaders = preflight.headers.get("Access-Control-Allow-Headers") ?? "";
    expect(allowedHeaders).toContain("If-Match");
    expect(allowedHeaders).toContain("If-None-Match");
    expect(allowedHeaders).toContain("Authorization");

    const otherAllowedMethod = await worker.fetch(
      new Request(`${BASE}/api/v1/sync`, {
        method: "OPTIONS",
        headers: {
          Origin: "https://app.example.test",
          "Access-Control-Request-Method": "DELETE",
        },
      }),
      env,
    );
    expect(otherAllowedMethod.status).toBe(204);

    const rejectedOrigin = await worker.fetch(
      new Request(`${BASE}/api/v1/sync`, {
        method: "PUT",
        headers: { Origin: "https://evil.example.test" },
      }),
      env,
    );
    expect(rejectedOrigin.status).toBe(403);

    const { db } = await seed();
    const actual = await worker.fetch(
      new Request(`${BASE}/api/v1/sync`, {
        method: "GET",
        headers: { Origin: "https://app.example.test", Authorization: `Bearer ${TOKEN_A}` },
      }),
      { DB: db, ALLOWED_ORIGINS: "https://app.example.test" },
    );
    expect(actual.status).toBe(200);
    expect(actual.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(actual.headers.get("Cache-Control")).toBe("no-store");
  });
});
