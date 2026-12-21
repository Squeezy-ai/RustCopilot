# RustCopilot Cloud Settings Sync Contract

Status: v1 server implementation in draft PR; client integration and deployment remain disabled.

## Scope

Sync only low-risk account preferences between Windows, Android, and the future web dashboard. Local operation must continue when Cloud is unavailable. The Windows agent remains the only authority for Rust+ connectivity and game/server credentials. This document is not a backup of local application configuration.

## Version 1 payload

```json
{
  "schemaVersion": 1,
  "preferences": {
    "ui": { "theme": "PRO Dark", "fontScale": 1.0 },
    "notifications": {
      "soundEnabled": true,
      "popupEnabled": true,
      "onRaid": true,
      "onAlarm": true,
      "onTracker": false
    }
  }
}
```

The server accepts exactly these keys. Theme is trimmed and must contain 1–40 characters. Font scale must be finite and between 0.8 and 1.5 inclusive. Notification fields are required booleans. Unknown keys, missing fields, wrong types, arrays, malformed JSON, and payloads larger than 8 KiB are rejected.

## HTTP contract

Both routes require an active device bearer session. Account ownership is derived only from the authenticated principal; no account or device ID is accepted from the request body.

- `GET /api/v1/sync`: returns the current document and revision. If no row exists, returns documented defaults at revision `0` without creating a row.
- `PUT /api/v1/sync`: accepts a complete v1 document and requires optimistic concurrency.
  - First write: `If-None-Match: *`.
  - Existing document: `If-Match: "<revision>"`.
  - Missing precondition: `428 PRECONDITION_REQUIRED`.
  - Malformed or conflicting preconditions: `400 INVALID_PRECONDITION`.
  - Stale revision or failed create-if-absent: `409 SYNC_CONFLICT` with current revision.
  - Successful first write creates revision 1; each successful update increments revision exactly once.
- A stored schema version other than 1 is read-only to this implementation and returns `409 SYNC_SCHEMA_UNSUPPORTED`. It must never be overwritten by v1.
- Every SQL operation is scoped by the authenticated `account_id`.
- Responses use `Cache-Control: no-store`. CORS uses exact configured origins and allows the conditional request headers.

## Explicitly forbidden

Never accept or return Rust+ `player_token` or `server_id`, SteamID/credentials, server profiles/IPs/ports, FCM credentials, Telegram bot token/chat ID, Discord webhook URL, access/OAuth/API tokens, pairing codes, live server state, remote commands, or private messages. Do not log request payloads or credentials.

## Conflict handling

Clients keep their local copy until a write succeeds. On `409 SYNC_CONFLICT`, fetch the latest document and resolve the conflict; do not blindly retry the old payload. No automatic last-write-wins or field-level merge is implemented.

## Rollout

The API is implemented but remains behind draft review. Client integration is opt-in and separate. This contract does not authorize merge, production D1 creation, Cloudflare deployment, or release.
