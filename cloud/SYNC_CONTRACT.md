# RustCopilot Cloud Settings Sync Contract

Status: proposed v1 contract; documentation only. No sync HTTP route or client behavior is enabled by this document.

## Goals and boundaries

Sync only low-risk preferences that should follow an account between Windows, Android, and the future web dashboard. Local operation must continue when Cloud is unavailable. The Windows agent remains the only authority for Rust+ connectivity and game credentials.

The payload is an account-level document. It is not a backup of the local application configuration.

## Version 1 payload

The server accepts exactly this top-level shape:

```json
{
  "schemaVersion": 1,
  "preferences": {
    "ui": {
      "theme": "PRO Dark",
      "fontScale": 1.0
    },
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

### Allow-list and validation

| JSON path | Type | Validation |
| --- | --- | --- |
| `schemaVersion` | integer | Must equal `1` |
| `preferences.ui.theme` | string | 1–40 characters; trim whitespace; clients should use a known theme name |
| `preferences.ui.fontScale` | number | Finite; range 0.8–1.5 inclusive |
| `preferences.notifications.soundEnabled` | boolean | Required |
| `preferences.notifications.popupEnabled` | boolean | Required |
| `preferences.notifications.onRaid` | boolean | Required |
| `preferences.notifications.onAlarm` | boolean | Required |
| `preferences.notifications.onTracker` | boolean | Required |

Reject malformed JSON, arrays where objects are expected, missing required fields, wrong types, non-finite numbers, oversized payloads, and unknown keys. Do not silently strip unknown fields: explicit rejection prevents a newer client from believing unsupported settings were saved. The existing D1 payload limit is 65,536 bytes; the v1 validator should additionally enforce a much smaller 8 KiB request limit.

No server profiles, server identifiers, IP addresses, ports, account identifiers, or device identifiers belong in this document.

## Explicitly forbidden data

Never accept or return these values through settings sync:

- Rust+ `player_token`, `server_id`, SteamID or Steam credentials.
- FCM credentials, including `gcm_android_id`, `gcm_security_token`, and `auth_token`.
- Telegram bot token or chat ID.
- Discord webhook URL.
- Access tokens, pairing codes, OAuth tokens, API keys, or any other credentials.
- Live server state, player tracking data, remote commands, or private message contents.

These remain local-only or belong to separate, explicitly designed services. A future encrypted secret-backup feature would require a separate threat model and explicit opt-in; it must not be added to v1.

## Proposed HTTP contract (not implemented)

Both routes require a valid device bearer session and derive the account exclusively from the authenticated principal. The client must never supply an account ID.

- `GET /api/v1/sync`: return the current document and its revision. If none exists, return the v1 defaults with revision `0` without creating a row.
- `PUT /api/v1/sync`: validate the complete v1 document and atomically create/update it using optimistic concurrency.
  - Existing document: require `If-Match: "<revision>"`.
  - First write: require `If-None-Match: *`.
  - Missing precondition: `428 PRECONDITION_REQUIRED`.
  - Stale revision or failed create-if-absent: `409 SYNC_CONFLICT` with the current revision, never an automatic last-write-wins overwrite.
  - Successful write: increment revision exactly once and return the new revision and update timestamp.
- All SQL reads/writes must scope by the authenticated `account_id`. Never trust a client-provided account ID or document owner.
- Do not expose raw payloads, tokens, or secrets in logs. Apply request size limits before parsing and use `Cache-Control: no-store`.

## Conflict behavior

Clients retain their local copy until a write succeeds. On `409 SYNC_CONFLICT`, fetch the latest document and let the client resolve the conflict; do not retry the old payload blindly. The initial implementation should not attempt field-level merges. A client must treat an unsupported `schemaVersion` as read-only and must not overwrite it.

## Compatibility and rollout

1. Land this contract before implementing sync routes.
2. Implement server-side strict validation and revision checks with tests.
3. Add opt-in clients only after the API tests pass.
4. Keep sync disabled by default until account bootstrap, device management, and deployment configuration are reviewed.

This contract does not authorize a Cloudflare deployment, production D1 creation, release, or merge.
