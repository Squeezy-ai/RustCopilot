# RustCopilot Ecosystem — Cloud Foundation

Status: architecture draft. This document does not change the desktop runtime, Telegram relay, or existing release workflow.

## Goals

- Keep the Windows application fully useful when the cloud is unavailable.
- Keep Rust game connectivity and secrets inside the Windows agent.
- Give Windows, Android, and a future web dashboard one versioned API.
- Add account providers (including Google OIDC) and paid entitlements later without coupling them to device identity.
- Start with a small Cloudflare-based service that can be deployed independently of the Tauri desktop repository.

## System boundaries

```text
Windows app (Tauri + Rust agent) ----\
Android companion --------------------+--> Cloud API (/api/v1)
Future web dashboard ----------------/        |
                                               +--> D1 (accounts, devices, sync metadata)
                                               +--> Durable Objects (later: live device sessions)
                                               +--> R2 (later: user exports/backups)
Rust game / Facepunch Rust+ <--- Windows agent only

Telegram relay remains a separate service and is not replaced by this API.
```

The Windows agent remains the authority for live Rust+ connections and game/server credentials. The cloud must not proxy game traffic or require a cloud account for local use.

## First release scope (cloud foundation)

1. Health/version endpoint.
2. Device enrollment and revocation using one-time pairing codes.
3. Device heartbeat and last-seen status.
4. Versioned settings-sync envelope with explicit allow-list. Do not sync secrets in the first iteration.
5. API authentication middleware with opaque, short-lived access tokens.
6. Structured errors, request IDs, rate limits, and schema validation.

Not in the first release: Google login, billing, remote Rust commands, storing Telegram bot tokens, storing Steam/player tokens, or a public web dashboard.

## API sketch (v1)

- `GET /api/v1/health` — service status and API version.
- `POST /api/v1/devices/pair` — redeem a short-lived one-time pairing code.
- `GET /api/v1/devices` — list devices owned by the authenticated account.
- `POST /api/v1/devices/{deviceId}/heartbeat` — update device presence and app version.
- `DELETE /api/v1/devices/{deviceId}` — revoke a device.
- `GET /api/v1/sync` — fetch the account's latest allow-listed sync document.
- `PUT /api/v1/sync` — update the sync document using a revision/ETag to prevent overwrites.

All endpoints except health require authentication. Every device operation must verify account ownership on the server; a device ID is never an authorization credential.

## Data model (initial)

- `accounts`: internal account ID, created timestamp, status.
- `identity_links`: provider + provider subject, unique per provider; future Google OIDC identities map to the same internal account.
- `devices`: device ID, account ID, display name, platform, app version, created/last-seen timestamps, revoked timestamp.
- `pairing_codes`: hashed code, initiating device, expiry, consumed timestamp.
- `sync_documents`: account ID, schema version, revision, JSON payload, updated timestamp.

Do not store raw pairing codes. Store only a cryptographic hash. Pairing codes must expire quickly, be single-use, and be rate-limited.

## Security and privacy rules

- Never place Cloudflare secrets, OAuth client secrets, signing keys, or database credentials in frontend JavaScript or the repository.
- Never sync Rust+ `player_token`, Steam credentials, Telegram bot tokens, Discord webhook URLs, FCM credentials, or other connection secrets in the initial cloud sync.
- Prefer local-only storage for game credentials. If remote secret backup is introduced later, it requires explicit opt-in and authenticated encryption with a documented key-management design.
- Use TLS, strict CORS allow-lists, input size limits, schema validation, rate limiting, and short-lived scoped tokens.
- Keep logs free of credentials, pairing codes, and private sync payloads.
- Account deletion must eventually cascade to devices, identity links, and synced data.

## Suggested implementation stack

- Cloudflare Worker + TypeScript for the API.
- Cloudflare D1 for relational metadata and sync documents.
- Durable Objects only when live sessions/command delivery are actually needed.
- Wrangler config and deployment workflow live under `cloud/`; do not point Workers Builds at the Tauri repository root or run `wrangler preview` as a production deploy command.
- Separate Worker entrypoint and deployment from the existing Telegram relay.

## Worker foundation implemented

The isolated Worker project lives in `cloud/worker/`. The public HTTP surface remains health-only; authentication primitives are being added internally before any protected route is exposed.

- `GET /api/v1/health` returns the service name, API version, and health status.
- Browser CORS is disabled unless an exact origin is added to `ALLOWED_ORIGINS`.
- Unknown API routes return a structured 404 with a request ID.
- The initial D1 migration is in `cloud/worker/migrations/0001_initial.sql`.
- No account, pairing, heartbeat, or sync route is exposed yet. The schema is groundwork only. The internal auth module creates 256-bit opaque bearer tokens, stores only SHA-256 hashes, enforces a maximum 30-day session lifetime, and checks session, device, and account status when authenticating. These primitives are not yet wired to HTTP routes; pairing/bootstrap and rate limiting must be implemented before public account flows.

### Local development

From `cloud/worker/`:

```sh
npm install
npm run typecheck
npm test
npm run dev
```

Wrangler configuration is isolated from the repository root and names a new Worker, `rustcopilot-cloud-api`. It does not point at or overwrite the existing Telegram relay.

Before any deployment, create a separate D1 database and add its generated ID under a `[[d1_databases]]` binding in `wrangler.toml`. The current health-only endpoint does not need D1 yet. Set `ALLOWED_ORIGINS` to the exact future dashboard origin; do not use a wildcard. Do not deploy until the separate Worker name, account, and target environment have been confirmed.

## Compatibility plan

- Add cloud support behind an opt-in feature flag in the Windows app.
- Existing local configuration and offline workflows remain unchanged.
- Keep the API under `/api/v1`; make breaking changes only with a new API version.
- Mobile and web clients consume the same API contract; they do not talk directly to D1.

## Delivery sequence

1. Confirm this boundary and API contract.
2. Add the isolated Worker project, D1 migrations, and local tests.
3. Deploy a health-only preview without touching the Telegram relay.
4. Add device pairing and heartbeat.
5. Add a minimal account/device screen in the desktop app.
6. Connect Android, then build the web dashboard.
7. Add Google OIDC and billing only after device/account flows are stable.

## Open decisions

- Final public API hostname.
- Whether initial accounts are email-based or pairing-only until Google OIDC is added.
- Which non-secret settings are safe and useful to synchronize.
- Data retention and account deletion policy before public launch.
