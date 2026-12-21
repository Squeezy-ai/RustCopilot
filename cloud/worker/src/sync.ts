import type { AuthPrincipal, D1Database } from "./auth";

export const DEFAULT_SYNC_DOCUMENT = {
  schemaVersion: 1,
  preferences: {
    ui: { theme: "PRO Dark", fontScale: 1.0 },
    notifications: {
      soundEnabled: true,
      popupEnabled: true,
      onRaid: true,
      onAlarm: true,
      onTracker: false,
    },
  },
} as const;

export interface SyncDocument {
  schemaVersion: 1;
  preferences: {
    ui: { theme: string; fontScale: number };
    notifications: {
      soundEnabled: boolean;
      popupEnabled: boolean;
      onRaid: boolean;
      onAlarm: boolean;
      onTracker: boolean;
    };
  };
}

interface SyncRow {
  schema_version: number;
  revision: number;
  payload_json: string;
  updated_at: number;
}

export type SyncReadResult =
  | { status: "ok"; document: SyncDocument; revision: number; updatedAt: number | null }
  | { status: "unsupported"; schemaVersion: number; revision: number };

export type SyncWriteResult =
  | { status: "saved"; revision: number; updatedAt: number }
  | { status: "conflict"; revision: number | null }
  | { status: "unsupported"; schemaVersion: number; revision: number };

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function hasExactKeys(value: Record<string, unknown>, expected: string[]): boolean {
  const keys = Object.keys(value);
  return keys.length === expected.length && expected.every((key) => Object.hasOwn(value, key));
}

/** Strict v1 allow-list. Unknown keys are rejected rather than silently discarded. */
export function validateSyncDocument(value: unknown): SyncDocument | null {
  if (!isRecord(value) || !hasExactKeys(value, ["schemaVersion", "preferences"])) return null;
  if (value.schemaVersion !== 1 || !isRecord(value.preferences)) return null;
  const preferences = value.preferences;
  if (!hasExactKeys(preferences, ["ui", "notifications"])) return null;
  const ui = preferences.ui;
  const notifications = preferences.notifications;
  if (!isRecord(ui) || !hasExactKeys(ui, ["theme", "fontScale"])) return null;
  if (!isRecord(notifications) || !hasExactKeys(notifications, [
    "soundEnabled", "popupEnabled", "onRaid", "onAlarm", "onTracker",
  ])) return null;

  if (typeof ui.theme !== "string") return null;
  const theme = ui.theme.trim();
  if (theme.length < 1 || theme.length > 40) return null;
  if (typeof ui.fontScale !== "number" || !Number.isFinite(ui.fontScale) ||
      ui.fontScale < 0.8 || ui.fontScale > 1.5) return null;

  const booleanKeys = ["soundEnabled", "popupEnabled", "onRaid", "onAlarm", "onTracker"] as const;
  for (const key of booleanKeys) {
    if (typeof notifications[key] !== "boolean") return null;
  }

  return {
    schemaVersion: 1,
    preferences: {
      ui: { theme, fontScale: ui.fontScale },
      notifications: {
        soundEnabled: notifications.soundEnabled as boolean,
        popupEnabled: notifications.popupEnabled as boolean,
        onRaid: notifications.onRaid as boolean,
        onAlarm: notifications.onAlarm as boolean,
        onTracker: notifications.onTracker as boolean,
      },
    },
  };
}

export async function readSyncDocument(db: D1Database, principal: AuthPrincipal): Promise<SyncReadResult> {
  const row = await db.prepare(
    "SELECT schema_version, revision, payload_json, updated_at FROM sync_documents WHERE account_id = ? LIMIT 1",
  ).bind(principal.accountId).first<SyncRow>();

  if (!row) return { status: "ok", document: DEFAULT_SYNC_DOCUMENT, revision: 0, updatedAt: null };
  if (row.schema_version !== 1) {
    return { status: "unsupported", schemaVersion: row.schema_version, revision: row.revision };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(row.payload_json);
  } catch {
    throw new Error("Stored sync document is invalid");
  }
  const document = validateSyncDocument(parsed);
  if (!document) throw new Error("Stored sync document failed schema validation");
  return { status: "ok", document, revision: row.revision, updatedAt: row.updated_at };
}

/** Atomic compare-and-swap; account ownership always comes from the authenticated principal. */
export async function writeSyncDocument(
  db: D1Database,
  principal: AuthPrincipal,
  document: SyncDocument,
  expectedRevision: number | null,
  nowSeconds = Math.floor(Date.now() / 1000),
): Promise<SyncWriteResult> {
  const payload = JSON.stringify(document);

  if (expectedRevision === null) {
    const inserted = await db.prepare(
      "INSERT INTO sync_documents (account_id, schema_version, revision, payload_json, updated_at) VALUES (?, 1, 1, ?, ?) ON CONFLICT(account_id) DO NOTHING RETURNING revision, updated_at",
    ).bind(principal.accountId, payload, nowSeconds).first<{ revision: number; updated_at: number }>();
    if (inserted) return { status: "saved", revision: inserted.revision, updatedAt: inserted.updated_at };
    return await currentConflict(db, principal);
  }

  const updated = await db.prepare(
    "UPDATE sync_documents SET schema_version = 1, revision = revision + 1, payload_json = ?, updated_at = ? WHERE account_id = ? AND schema_version = 1 AND revision = ? RETURNING revision, updated_at",
  ).bind(payload, nowSeconds, principal.accountId, expectedRevision).first<{ revision: number; updated_at: number }>();
  if (updated) return { status: "saved", revision: updated.revision, updatedAt: updated.updated_at };
  return await currentConflict(db, principal);
}

async function currentConflict(db: D1Database, principal: AuthPrincipal): Promise<SyncWriteResult> {
  const current = await db.prepare(
    "SELECT schema_version, revision FROM sync_documents WHERE account_id = ? LIMIT 1",
  ).bind(principal.accountId).first<{ schema_version: number; revision: number }>();
  if (current && current.schema_version !== 1) {
    return { status: "unsupported", schemaVersion: current.schema_version, revision: current.revision };
  }
  return { status: "conflict", revision: current?.revision ?? null };
}
