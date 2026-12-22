# RustCopilot Ecosystem — Cloud Foundation

Status: implementation in progress. This document does not change the desktop runtime, Telegram relay, or existing release workflow.

## Goals

- Keep the Windows application fully useful when the cloud is unavailable.
- Keep Rust game connectivity and secrets inside the Windows agent.
- Give Windows, Android, and a future web dashboard one versioned API.
- Add account providers (including Google OIDC) and paid entitlements later without coupling them to device identity.
- Run a small Cloudflare-based service independently of the Tauri desktop application.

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

## Current API surface

- `GET /api/v1/health` — public service status and API version.
- `POST /api/v1/bootstrap` — create the first account and its first device using a one-time operator-configured Worker secret (only while no account exists).
- `GET /api/v1/account` — read safe account metadata for the authenticated account.
- `POST /api/v1/auth/logout` — revoke the current authenticated device session.
- `GET /api/v1/auth/google/start?code_challenge=<S256 challenge>` — start Google OIDC login and redirect the browser to Google. The web client must create and retain its PKCE verifier before navigation.
- `POST /api/v1/auth/google/link/start` — start authenticated Google account linking. The browser helper uses a top-level popup form POST (bearer token in the HTTPS body, never the URL) so the API's Lax state cookie is set first-party; API clients may instead use the bearer Authorization header and credentialed CORS. Form submissions are accepted only from the configured web-app origin.
- `GET /api/v1/auth/google/callback` — validate the one-time OIDC transaction and Google ID token. Account linking redirects to the configured web app with a status fragment. Login redirects with a short-lived, one-time handoff code, never with an access token.
- `POST /api/v1/auth/google/exchange` — exchange the one-time handoff code plus the original PKCE verifier for a web-device session. The response returns the bearer token once in a no-store JSON body.
- `POST /api/v1/devices/pairing-codes` — authenticated device creates a short-lived code for another device on its account.
- `POST /api/v1/devices/enroll` — redeem a one-time code and create a device session.
- `POST /api/v1/devices/heartbeat` — update the authenticated device presence (server timestamp; writes throttled to once per 30 seconds).
- `GET /api/v1/devices` — list active devices of the authenticated account.
- `DELETE /api/v1/devices/{deviceId}` — revoke a device of the authenticated account and all its active sessions.
- `GET /api/v1/sync` — read the authenticated account's safe settings document and revision.
- `PUT /api/v1/sync` — create/update the complete allow-listed settings document with revision preconditions.

Initial account bootstrap requires `BOOTSTRAP_SECRET` (at least 32 characters), a configured D1 binding, and `PAIRING_RATE_LIMIT_SECRET` (at least 32 characters). The bootstrap secret is compared server-side, is never stored or returned, and the initial account/device/session plus a singleton bootstrap claim are written in one atomic D1 batch. Only one first-account request can succeed. The setup endpoint is rate-limited to five attempts per 15-minute window using the Cloudflare caller IP. After bootstrap, remove/rotate the `BOOTSTRAP_SECRET` Worker secret; the durable D1 claim still prevents reuse.

Enrollment requires a configured D1 binding and a `PAIRING_RATE_LIMIT_SECRET` of at least 32 characters. The secret is a Worker secret, never a frontend value or repository file. The endpoint hashes the Cloudflare-provided caller IP with HMAC-SHA-256 before storing a rate-limit key. The rate limiter allows five attempts per 15-minute window. Pairing codes expire after five minutes by default, are stored only as SHA-256 hashes, and can be consumed once. A code cannot be consumed when its account is not active or when the device that created it has been revoked.

The logout endpoint requires a valid active device bearer session and revokes only the presented session token hash. Other sessions belonging to the same device or account remain active. A repeated logout with the revoked token returns `401 UNAUTHORIZED` because the session is no longer active. The client should delete its local bearer token after a successful response.

The pairing-code endpoint requires a valid existing device bearer session. Enrollment returns a new opaque access token once; only its hash is stored in D1. Keep that token on the enrolled device and never log it. Browser CORS remains exact-origin allow-list only.

Google browser login requires `WEB_APP_REDIRECT_URI` to be an exact HTTPS URL whose origin is included in `ALLOWED_ORIGINS`. The configured URL must not contain a query string or fragment. Login uses a browser-generated PKCE verifier retained in tab-scoped session storage; the callback puts only a two-minute, single-use handoff code in the URL fragment. The web client immediately removes that fragment and POSTs the code plus verifier to `/api/v1/auth/google/exchange`. The exchange atomically consumes the code only when the PKCE challenge matches, then creates the web device/session. The bearer token is returned only in the exchange response body and should remain in application memory, not localStorage or URLs. A failed or expired handoff requires a new Google login. The web helper is in `cloud/web/google-auth.ts`; this repository does not yet contain a complete web dashboard. Account-link callbacks return a `google_link=success` fragment after the exact initiating device session is revalidated.

### Device management

Both device management routes require `Authorization: Bearer <access token>` for an active account, device, and unexpired session. Missing or invalid tokens return `401 UNAUTHORIZED`.

`GET /api/v1/devices` returns only active (non-revoked) devices owned by the authenticated account:

```json
{
  "ok": true,
  "devices": [
    {
      "id": "11111111-1111-4111-8111-111111111111",
      "platform": "windows",
      "displayName": "Gaming PC",
      "appVersion": "2.0.0",
      "createdAt": 1766323200,
      "lastSeenAt": 1766326800,
      "revokedAt": null
    }
  ]
}
```

Responses never include access tokens, token hashes, pairing codes, or other secrets.

`DELETE /api/v1/devices/{deviceId}` validates the device ID as a case-insensitive UUID, revokes the device owned by the authenticated account, and revokes all of its active sessions in D1. A device owned by another account is reported as `404 DEVICE_NOT_FOUND`; device IDs are never an authorization credential.

- First revocation returns `200` with `alreadyRevoked: false`.
- A repeated revocation is idempotent: it returns `200` with `alreadyRevoked: true` and the original `revokedAt`.
- Malformed device IDs return `400 INVALID_REQUEST`.
- Unknown device IDs return `404 DEVICE_NOT_FOUND`.
- A device may revoke itself. The response sets `currentSessionRevoked: true`, and every session of that device, including the calling session, becomes invalid immediately. The client must delete its stored token after this response.
- Database failures return `503` with a structured error code.

The heartbeat route requires the same active device bearer session. It updates only the calling device, derives the timestamp on the server, and limits database writes to once every 30 seconds. It returns the stored `lastSeenAt`; revoked or inactive devices cannot refresh presence. Google OIDC uses `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, `GOOGLE_REDIRECT_URI`, and `WEB_APP_REDIRECT_URI` configured as Worker vars/secrets (never in source control). The Google callback URI must exactly match the Google OAuth client configuration. The web-app redirect must be HTTPS and its origin must be present in the exact `ALLOWED_ORIGINS` list. The login start route requires a browser PKCE challenge and redirects to Google. The account-link start route is a POST so browser clients can supply their bearer token. The included browser helper opens a popup and submits a form directly to the API; the API validates the exact web-app Origin, sets its host-only Lax cookie as a first-party response, and redirects the popup to Google. Non-browser API clients can use an Authorization header and receive an `authorizationUrl` JSON response. Both start routes and the handoff exchange require `PAIRING_RATE_LIMIT_SECRET` (at least 32 characters) and are limited to five attempts per 15-minute window per Cloudflare caller IP. The limiter stores only an HMAC-SHA-256 of a route-scoped caller key. OIDC transaction creation atomically removes expired and consumed rows before inserting the new hashed state/nonce transaction; cleanup uses dedicated indexes. The routes store only hashes of state and nonce in D1, use a short-lived HttpOnly/Secure/SameSite=Lax `__Host-` cookie (Path=/, no Domain attribute) to bind state and Google's PKCE verifier to the initiating browser, and consume state exactly once. After a successful login callback, a separate two-minute handoff stores only a hash of the code and the web client's PKCE challenge. The token exchange is one-time and returns the bearer token only in a no-store JSON response, never in the callback URL. The browser helper keeps the bearer token in memory. Login is allowed only when the Google subject is already linked to an active account; matching email addresses never merge accounts. Linking requires an existing authenticated device session and does not replace other identities. Do not expose the service publicly until a separate D1 database, Worker secrets, allowed origins, and deployment target have been reviewed.


### Settings synchronization

Both sync routes require an active device bearer session. The account ID is derived only from that authenticated session; clients cannot choose an account ID.

The v1 document contains only UI theme/font scale and notification preferences. The server rejects unknown keys, missing fields, wrong types, unsupported schema versions, and request bodies larger than 8 KiB. Reads of a new account return defaults at revision `0` without creating a database row. Successful first writes create revision `1`; later writes increment the revision exactly once.

- `GET /api/v1/sync` returns `{ ok, document, revision, updatedAt }`.
- `PUT /api/v1/sync` requires `If-None-Match: *` for the first write or `If-Match: "<revision>"` for an existing document.
- Missing preconditions return `428 PRECONDITION_REQUIRED`; stale writes return `409 SYNC_CONFLICT` with the current revision.
- Unsupported stored schema versions return `409 SYNC_SCHEMA_UNSUPPORTED` and are never overwritten by v1.
- Responses use `Cache-Control: no-store`; CORS permits the conditional headers only for exact configured origins.

The sync allow-list explicitly excludes Rust+/Steam credentials, server profiles and identifiers, FCM credentials, Telegram bot/chat credentials, Discord webhooks, OAuth/API tokens, pairing codes, live server state, and private messages. Sync is account-level preferences only, not a backup of local application configuration.

## Data model

- `accounts`: internal account ID, created timestamp, status.
- `identity_links`: provider + provider subject, unique per provider.
- `devices`: device ID, account ID, display name, platform, app version, created/last-seen timestamps, revoked timestamp.
- `pairing_codes`: hashed code, initiating device, expiry, consumed timestamp.
- `sessions`: hashed opaque bearer token, account/device ownership, expiry, revoked timestamp.
- `pairing_rate_limits`: HMAC-hashed, route-scoped caller key and bounded attempt window (bootstrap, enrollment, and Google OAuth starts).
- `oidc_transactions`: short-lived, single-use OIDC state/nonce hashes, web PKCE challenge, and optional account-link session binding.
- `google_login_handoffs`: two-minute, single-use Google browser handoff code hash, provider subject, and PKCE challenge.
- `bootstrap_state`: singleton marker proving that initial account creation has already happened.
- `sync_documents`: account ID, schema version, revision, JSON payload, updated timestamp.

## Security and privacy rules

- Never place Cloudflare secrets, OAuth client secrets, signing keys, or database credentials in frontend JavaScript or the repository.
- Never sync Rust+ `player_token`, Steam credentials, Telegram bot tokens, Discord webhook URLs, FCM credentials, or other connection secrets in the initial cloud sync.
- Prefer local-only storage for game credentials. Remote secret backup, if ever introduced, requires explicit opt-in and authenticated encryption with a documented key-management design.
- Use TLS, strict CORS allow-lists, input size limits, schema validation, rate limiting, and short-lived scoped tokens.
- Keep logs free of credentials, pairing codes, access tokens, and private sync payloads.
- Every future device operation must verify account ownership server-side; a device ID is never an authorization credential.

## Worker project and local checks

The isolated Worker project lives in `cloud/worker/`. It uses its own Wrangler configuration and Worker name, `rustcopilot-cloud-api`; it does not point at or overwrite the existing Telegram relay.

From `cloud/worker/`:

```sh
npm install
npm run typecheck
npm test
npm run dev
```

Before any deployment, create a separate D1 database and add its generated ID under a `[[d1_databases]]` binding in `wrangler.toml`. Apply migrations in order. Configure `ALLOWED_ORIGINS` with exact browser origins and add `PAIRING_RATE_LIMIT_SECRET` and a randomly generated `BOOTSTRAP_SECRET` (at least 32 characters) using the Cloudflare secret mechanism. Configure `GOOGLE_CLIENT_ID`, `GOOGLE_CLIENT_SECRET`, and `GOOGLE_REDIRECT_URI` for the Google OAuth web client; register the exact callback URI with Google. Set `WEB_APP_REDIRECT_URI` to the exact HTTPS callback path in the future web app and include that app's origin in `ALLOWED_ORIGINS`. The web app can use `cloud/web/google-auth.ts` to start login, exchange the one-time code, and initiate account linking. Store the client secret as a Worker secret, not a plaintext variable. Use the bootstrap secret only once from a trusted local setup client, then remove/rotate it. Never place either secret in source control or frontend code. Do not use wildcard origins or put the secret in source control. Do not deploy until the separate Worker name, Cloudflare account, database, and target environment have been confirmed.

## Compatibility and roadmap

- Cloud support will be opt-in; existing local and offline workflows remain unchanged.
- Windows remains the primary Rust+ agent. Android and web are companion clients.
- Next: identity provider, then opt-in client integration after the API and security review. Device management and the first versioned settings-sync API are implemented in draft branches and require review before deployment.
- Google OIDC and billing come only after device/account flows are stable.
- Durable Objects and R2 are deferred until live sessions or exports require them.

Telegram relay remains separate. No Cloudflare deployment, production D1 creation, release, or merge is part of this change.
