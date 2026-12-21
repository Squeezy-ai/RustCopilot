import { describe, expect, it } from "vitest";
import {
  DEFAULT_SYNC_DOCUMENT,
  readSyncDocument,
  validateSyncDocument,
  writeSyncDocument,
} from "../src/sync";
import type { AuthPrincipal, D1Database } from "../src/auth";
import type { SyncDocument } from "../src/sync";

const principal: AuthPrincipal = { accountId: "account-a", deviceId: "device-a" };
const valid: SyncDocument = {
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

interface State {
  row: { schema_version: number; revision: number; payload_json: string; updated_at: number } | null;
  account: string | null;
}

function fakeDb(state: State): D1Database {
  return {
    prepare(sql: string) {
      return {
        bind(...values: unknown[]) {
          return {
            first: async <T>() => {
              if (sql.startsWith("SELECT schema_version, revision, payload_json")) {
                const [account] = values as [string];
                return state.account === account && state.row ? { ...state.row } as T : null;
              }
              if (sql.startsWith("SELECT schema_version, revision FROM sync_documents")) {
                const [account] = values as [string];
                return state.account === account && state.row
                  ? { schema_version: state.row.schema_version, revision: state.row.revision } as T
                  : null;
              }
              if (sql.startsWith("INSERT INTO sync_documents")) {
                const [account, payload, now] = values as [string, string, number];
                if (state.row) return null;
                state.account = account;
                state.row = { schema_version: 1, revision: 1, payload_json: payload, updated_at: now };
                return { revision: 1, updated_at: now } as T;
              }
              if (sql.startsWith("UPDATE sync_documents")) {
                const [payload, now, account, expected] = values as [string, number, string, number];
                if (state.account !== account || !state.row ||
                    state.row.schema_version !== 1 || state.row.revision !== expected) return null;
                state.row = { schema_version: 1, revision: expected + 1, payload_json: payload, updated_at: now };
                return { revision: expected + 1, updated_at: now } as T;
              }
              throw new Error("Unexpected query: " + sql);
            },
            run: async () => ({ success: true }),
          };
        },
      };
    },
  } as unknown as D1Database;
}

describe("settings sync v1", () => {
  it("accepts the documented payload and trims theme", () => {
    const result = validateSyncDocument({ ...valid, preferences: { ...valid.preferences, ui: { theme: "  PRO Dark  ", fontScale: 1 } } });
    expect(result?.preferences.ui.theme).toBe("PRO Dark");
  });

  it.each([
    { ...valid, extra: true },
    { ...valid, schemaVersion: 2 },
    { ...valid, preferences: { ...valid.preferences, extra: true } },
    { ...valid, preferences: { ...valid.preferences, ui: { ...valid.preferences.ui, theme: "x".repeat(41) } } },
    { ...valid, preferences: { ...valid.preferences, ui: { ...valid.preferences.ui, fontScale: 2 } } },
    { ...valid, preferences: { ...valid.preferences, notifications: { ...valid.preferences.notifications, onRaid: "yes" } } },
  ])("rejects malformed or unknown fields", (payload) => {
    expect(validateSyncDocument(payload)).toBeNull();
  });

  it("returns defaults without creating a row for a new account", async () => {
    const state: State = { row: null, account: null };
    const result = await readSyncDocument(fakeDb(state), principal);
    expect(result).toEqual({ status: "ok", document: DEFAULT_SYNC_DOCUMENT, revision: 0, updatedAt: null });
    expect(state.row).toBeNull();
  });

  it("creates revision 1 only when the account has no document", async () => {
    const state: State = { row: null, account: null };
    const result = await writeSyncDocument(fakeDb(state), principal, valid, null, 1234);
    expect(result).toEqual({ status: "saved", revision: 1, updatedAt: 1234 });
    expect(state.account).toBe("account-a");
  });

  it("increments only the matching revision and reports stale writes as conflicts", async () => {
    const state: State = {
      account: "account-a",
      row: { schema_version: 1, revision: 1, payload_json: JSON.stringify(valid), updated_at: 100 },
    };
    const db = fakeDb(state);
    expect(await writeSyncDocument(db, principal, valid, 1, 200)).toEqual({ status: "saved", revision: 2, updatedAt: 200 });
    expect(await writeSyncDocument(db, principal, valid, 1, 300)).toEqual({ status: "conflict", revision: 2 });
  });

  it("never overwrites a document with a newer schema", async () => {
    const state: State = {
      account: "account-a",
      row: { schema_version: 2, revision: 7, payload_json: "{}", updated_at: 100 },
    };
    expect(await readSyncDocument(fakeDb(state), principal)).toEqual({ status: "unsupported", schemaVersion: 2, revision: 7 });
    expect(await writeSyncDocument(fakeDb(state), principal, valid, 7, 200)).toEqual({ status: "unsupported", schemaVersion: 2, revision: 7 });
    expect(state.row?.revision).toBe(7);
  });

  it("does not read another account's document", async () => {
    const state: State = {
      account: "account-b",
      row: { schema_version: 1, revision: 9, payload_json: JSON.stringify(valid), updated_at: 100 },
    };
    const result = await readSyncDocument(fakeDb(state), principal);
    expect(result).toMatchObject({ status: "ok", revision: 0 });
  });
});
