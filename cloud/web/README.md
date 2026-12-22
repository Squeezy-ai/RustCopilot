# Browser authentication helper

This folder contains the browser-side integration module for the planned RustCopilot web dashboard. It is not a complete dashboard or deployable site yet.

## Required configuration

On the isolated Cloud Worker, configure:

- `GOOGLE_CLIENT_ID`
- `GOOGLE_CLIENT_SECRET` as a Worker secret
- `GOOGLE_REDIRECT_URI` as the exact Google callback URL, for example `https://<cloud-api-host>/api/v1/auth/google/callback`
- `WEB_APP_REDIRECT_URI` as the exact HTTPS route that receives the browser after OAuth, for example `https://<web-app-host>/auth/callback`
- `ALLOWED_ORIGINS` with the web app's exact origin (scheme + host + optional port)
- `PAIRING_RATE_LIMIT_SECRET` with at least 32 characters

The web-app redirect must not contain a query string or fragment. It is accepted only when its origin is present in `ALLOWED_ORIGINS`. Do not use a user-supplied redirect URL.

## Login

Import `google-auth.ts` into the web application. Start login from a user gesture:

```ts
import {
  beginGoogleLogin,
  finishGoogleLogin,
  getGoogleAccessToken,
} from "./google-auth";

const CLOUD_API = "https://<cloud-api-host>";

// On the Login button:
await beginGoogleLogin(CLOUD_API);

// On the configured /auth/callback page, during app initialization:
const login = await finishGoogleLogin(CLOUD_API);
if (login) {
  const token = getGoogleAccessToken();
  // Keep the token in app memory and use it in Authorization headers.
}
```

The helper creates a random PKCE verifier, stores it only in tab-scoped `sessionStorage`, and sends its S256 challenge to the API. After Google verifies the user, the callback redirects to the fixed web-app URL with a two-minute, single-use handoff code in the URL fragment. The helper removes the fragment from browser history before exchanging it. The exchange request sends the code and verifier in a POST body; the access token is returned only in the no-store JSON response.

## API requests

Keep the bearer token in application memory. Do not copy it into `localStorage`, `sessionStorage`, cookies readable by JavaScript, URLs, analytics, or logs.

```ts
const token = getGoogleAccessToken();
const response = await fetch(CLOUD_API + "/api/v1/account", {
  headers: { Authorization: "Bearer " + token },
  cache: "no-store",
});
```

The module exposes `clearGoogleAccessToken()` for logout or when an API request returns `401`. Because the bearer token is intentionally memory-only, a full page reload requires signing in again unless the application later adopts a reviewed backend-for-frontend session design.

## Google account linking

For an already authenticated web session, call the popup helper from a user gesture:

```ts
import {
  beginGoogleAccountLink,
  finishGoogleAccountLink,
  getGoogleAccessToken,
} from "./google-auth";

const result = await beginGoogleAccountLink(CLOUD_API, getGoogleAccessToken()!);
if (result === "linked") {
  // Refresh account/profile state from the cloud API.
}

// In the popup's /auth/callback route during app initialization:
finishGoogleAccountLink();
```

The helper posts the bearer token in an HTTPS form body to the API from a popup; it is never put into the form action URL. The API requires the exact configured web-app Origin and returns a redirect that sets its host-only Lax state cookie as a first-party response before navigating to Google. The callback rechecks the exact initiating device session and sends a same-origin `postMessage` result to the opener; the opener retains its in-memory access token throughout the flow. When using a restrictive Cross-Origin-Opener-Policy, the web app must allow popups (for example `same-origin-allow-popups`) so the result message can reach the opener. A revoked or expired session cannot complete the link.

## Security properties

- No access token is placed in a URL or redirect fragment.
- Browser login handoff code is random, stored in D1 only as a SHA-256 hash, expires after two minutes, is single-use, and is bound to the browser's PKCE verifier.
- Google OIDC state and nonce remain one-time and are bound to an HttpOnly, Secure, SameSite=Lax `__Host-` cookie.
- Callback redirects only to the configured HTTPS web-app URL whose origin is allow-listed.
- The browser helper removes the one-time callback fragment before making the exchange request.
- Bearer token is held in JavaScript memory only; use a backend-for-frontend design before introducing persistent browser sessions.

The Cloud API still needs a separate production D1 database, secrets, Google OAuth client configuration, and deployment review. This PR does not deploy or merge anything.
