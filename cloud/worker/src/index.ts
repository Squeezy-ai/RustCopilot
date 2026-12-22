import { authenticateRequest, hashAccessToken, prepareAccessSession, revokeAccessSession, type D1Database } from "./auth";
import { createInitialAccount } from "./bootstrap";
import { issuePairingCode, consumePairingCode } from "./pairing";
import { allowPairingAttempt, allowRateLimitedAttempt } from "./pairing-rate-limit";
import { isValidDeviceId, listDevices, revokeDevice } from "./devices";
import { readSyncDocument, validateSyncDocument, writeSyncDocument } from "./sync";
import { recordDeviceHeartbeat } from "./heartbeat";
import { getAccountOverview } from "./account";
import { verifyGoogleIdToken } from "./google-oidc";
import { createOidcTransaction, consumeOidcTransaction, isOidcLinkSessionActive } from "./oidc-transactions";
import { createGoogleAuthorizationUrl, createPkceVerifier, exchangeGoogleAuthorizationCode, linkGoogleIdentity, createGoogleLoginHandoff, consumeGoogleLoginHandoff, createGoogleLoginSessionForSubject } from "./google-auth";

export interface Env {
  ALLOWED_ORIGINS?: string;
  DB?: D1Database;
  PAIRING_RATE_LIMIT_SECRET?: string;
  BOOTSTRAP_SECRET?: string;
  GOOGLE_CLIENT_ID?: string;
  GOOGLE_CLIENT_SECRET?: string;
  GOOGLE_REDIRECT_URI?: string;
  WEB_APP_REDIRECT_URI?: string;
}

const SERVICE_NAME = "rustcopilot-cloud-api";
const API_VERSION = "v1";
const ALLOWED_METHODS = "GET, POST, PUT, DELETE, OPTIONS";
const ALLOWED_HEADERS = "Content-Type, Authorization, X-Request-Id, If-Match, If-None-Match";
const MAX_BODY_BYTES = 4096;

function jsonResponse(body: Record<string, unknown>, status: number, requestId: string, extraHeaders: HeadersInit = {}): Response {
  const headers = new Headers(extraHeaders);
  headers.set("Content-Type", "application/json; charset=utf-8");
  headers.set("Cache-Control", "no-store");
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("X-Request-Id", requestId);
  headers.set("Referrer-Policy", "no-referrer");
  return new Response(JSON.stringify(body), { status, headers });
}

function configuredOrigins(value?: string): Set<string> {
  return new Set((value ?? "").split(",").map((origin) => origin.trim()).filter(Boolean));
}

function webAppRedirectBase(env: Env): URL | null {
  if (!env.WEB_APP_REDIRECT_URI) return null;
  try {
    const target = new URL(env.WEB_APP_REDIRECT_URI);
    const localHttp = target.protocol === "http:" &&
      (target.hostname === "localhost" || target.hostname === "127.0.0.1");
    if ((!localHttp && target.protocol !== "https:") ||
        target.username || target.password || target.search || target.hash ||
        !configuredOrigins(env.ALLOWED_ORIGINS).has(target.origin)) return null;
    return target;
  } catch {
    return null;
  }
}

function oauthRedirectResponse(
  env: Env,
  fragment: Record<string, string>,
  clearCookie: string,
  requestId: string,
): Response {
  const target = webAppRedirectBase(env);
  if (!target) {
    return jsonResponse(error("SERVICE_UNAVAILABLE", "The web application redirect is not configured for an allowed origin."), 503, requestId, {
      "Set-Cookie": clearCookie,
    });
  }
  target.hash = new URLSearchParams(fragment).toString();
  return new Response(null, {
    status: 303,
    headers: {
      Location: target.toString(),
      "Set-Cookie": clearCookie,
      "Cache-Control": "no-store",
      "Referrer-Policy": "no-referrer",
      "X-Content-Type-Options": "nosniff",
      "X-Request-Id": requestId,
    },
  });
}

function corsHeaders(origin: string): Headers {
  const headers = new Headers();
  headers.set("Access-Control-Allow-Origin", origin);
  headers.set("Access-Control-Allow-Credentials", "true");
  headers.set("Vary", "Origin");
  headers.set("Access-Control-Allow-Methods", ALLOWED_METHODS);
  headers.set("Access-Control-Allow-Headers", ALLOWED_HEADERS);
  headers.set("Access-Control-Max-Age", "600");
  return headers;
}

function error(code: string, message: string): Record<string, unknown> {
  return { ok: false, error: { code, message } };
}

function methodNotAllowedResponse(requestId: string, cors: Headers, allowed = ALLOWED_METHODS): Response {
  const headers = new Headers(cors);
  headers.set("Allow", allowed);
  return jsonResponse(error("METHOD_NOT_ALLOWED", "Method is not allowed for this route."), 405, requestId, headers);
}

async function readJson(request: Request, maxBytes = MAX_BODY_BYTES): Promise<Record<string, unknown> | null> {
  const contentType = request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase();
  if (contentType !== "application/json") return null;
  const lengthHeader = request.headers.get("Content-Length");
  if (lengthHeader !== null && !/^[0-9]+$/.test(lengthHeader.trim())) return null;
  const declaredLength = lengthHeader === null ? 0 : Number(lengthHeader.trim());
  if (!Number.isSafeInteger(declaredLength) || declaredLength > maxBytes) return null;
  if (!request.body) return null;

  let reader: ReadableStreamDefaultReader<Uint8Array>;
  try {
    reader = request.body.getReader();
  } catch {
    return null;
  }
  const chunks: Uint8Array[] = [];
  let totalBytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      totalBytes += value.byteLength;
      if (totalBytes > maxBytes) {
        await reader.cancel();
        return null;
      }
      chunks.push(value);
    }
  } catch {
    return null;
  } finally {
    reader.releaseLock();
  }

  const bytes = new Uint8Array(totalBytes);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  try {
    const value: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
    if (!value || typeof value !== "object" || Array.isArray(value)) return null;
    return value as Record<string, unknown>;
  } catch {
    return null;
  }
}


async function readForm(request: Request, maxBytes = 1024): Promise<URLSearchParams | null> {
  const contentType = request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase();
  if (contentType !== "application/x-www-form-urlencoded") return null;
  const lengthHeader = request.headers.get("Content-Length");
  if (lengthHeader !== null && (!/^[0-9]+$/.test(lengthHeader.trim()) || Number(lengthHeader) > maxBytes)) return null;
  if (!request.body) return null;

  let reader: ReadableStreamDefaultReader<Uint8Array>;
  try {
    reader = request.body.getReader();
  } catch {
    return null;
  }
  const chunks: Uint8Array[] = [];
  let totalBytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      totalBytes += value.byteLength;
      if (totalBytes > maxBytes) {
        await reader.cancel();
        return null;
      }
      chunks.push(value);
    }
  } catch {
    return null;
  } finally {
    reader.releaseLock();
  }

  const bytes = new Uint8Array(totalBytes);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  try {
    return new URLSearchParams(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
  } catch {
    return null;
  }
}

function constantTimeSecretEqual(candidate: string, expected: string): boolean {
  const left = new TextEncoder().encode(candidate);
  const right = new TextEncoder().encode(expected);
  let difference = left.length ^ right.length;
  const length = Math.max(left.length, right.length);
  for (let i = 0; i < length; i += 1) {
    difference |= (left[i] ?? 0) ^ (right[i] ?? 0);
  }
  return difference === 0;
}

async function hashCaller(ip: string, secret: string): Promise<string> {
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode(secret), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const digest = await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(ip));
  let binary = "";
  for (const byte of new Uint8Array(digest)) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const requestId = crypto.randomUUID();
    const url = new URL(request.url);
    const origin = request.headers.get("Origin");
    const origins = configuredOrigins(env.ALLOWED_ORIGINS);
    const cors = origin && origins.has(origin) ? corsHeaders(origin) : new Headers();

    if (origin && !origins.has(origin)) return jsonResponse(error("ORIGIN_NOT_ALLOWED", "Origin is not allowed."), 403, requestId);

    if (request.method === "OPTIONS") {
      if (!origin) return new Response(null, { status: 204, headers: { "Cache-Control": "no-store", "X-Request-Id": requestId } });
      const requestedMethod = request.headers.get("Access-Control-Request-Method");
      if (requestedMethod && !["GET", "POST", "PUT", "DELETE"].includes(requestedMethod)) {
        return methodNotAllowedResponse(requestId, cors);
      }
      cors.set("X-Request-Id", requestId);
      cors.set("Cache-Control", "no-store");
      return new Response(null, { status: 204, headers: cors });
    }

    if (url.pathname === "/api/v1/health") {
      if (request.method !== "GET") return methodNotAllowedResponse(requestId, cors, "GET, OPTIONS");
      return jsonResponse({ ok: true, service: SERVICE_NAME, apiVersion: API_VERSION, status: "healthy" }, 200, requestId, cors);
    }


    if (url.pathname === "/api/v1/bootstrap") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB || !env.BOOTSTRAP_SECRET || env.BOOTSTRAP_SECRET.length < 32 ||
          !env.PAIRING_RATE_LIMIT_SECRET || env.PAIRING_RATE_LIMIT_SECRET.length < 32) {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Initial account setup is not configured."), 503, requestId, cors);
      }
      const ip = request.headers.get("CF-Connecting-IP");
      if (!ip) return jsonResponse(error("BAD_REQUEST", "Caller network identity is unavailable."), 400, requestId, cors);
      try {
        const callerKeyHash = await hashCaller(ip, env.PAIRING_RATE_LIMIT_SECRET);
        if (!await allowPairingAttempt(env.DB, callerKeyHash)) {
          return jsonResponse(error("RATE_LIMITED", "Too many setup attempts. Try again later."), 429, requestId, cors);
        }
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Setup rate limiting is unavailable."), 503, requestId, cors);
      }

      const body = await readJson(request);
      if (!body) return jsonResponse(error("INVALID_REQUEST", "A small JSON request body is required."), 400, requestId, cors);
      const secret = typeof body.secret === "string" ? body.secret : "";
      const platform = typeof body.platform === "string" && ["windows", "android", "web"].includes(body.platform)
        ? body.platform as "windows" | "android" | "web"
        : null;
      const displayName = typeof body.displayName === "string" ? body.displayName.trim() : "";
      const appVersion = typeof body.appVersion === "string" ? body.appVersion.trim() : null;
      if (!constantTimeSecretEqual(secret, env.BOOTSTRAP_SECRET)) {
        return jsonResponse(error("BOOTSTRAP_SECRET_INVALID", "Initial setup credential is invalid."), 401, requestId, cors);
      }
      if (!platform ||
          displayName.length < 1 || displayName.length > 80 ||
          (appVersion !== null && appVersion.length > 40)) {
        return jsonResponse(error("INVALID_REQUEST", "Platform, device name, or app version is invalid."), 400, requestId, cors);
      }

      try {
        const result = await createInitialAccount(env.DB, {
          platform,
          displayName,
          appVersion,
        });
        if (result.status === "already_claimed") {
          return jsonResponse(error("BOOTSTRAP_ALREADY_CLAIMED", "The initial account has already been created."), 409, requestId, cors);
        }
        return jsonResponse({
          ok: true,
          device: { id: result.deviceId, platform, displayName },
          accessToken: result.accessToken,
          expiresAt: result.expiresAt,
        }, 201, requestId, cors);
      } catch {
        return jsonResponse(error("BOOTSTRAP_UNAVAILABLE", "Initial account setup could not be completed."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/account") {
      if (request.method !== "GET") return methodNotAllowedResponse(requestId, cors, "GET, OPTIONS");
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        const account = await getAccountOverview(env.DB, principal);
        if (!account) return jsonResponse(error("ACCOUNT_NOT_FOUND", "Active account not found."), 404, requestId, cors);
        return jsonResponse({ ok: true, account }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("ACCOUNT_UNAVAILABLE", "Account details could not be loaded."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/auth/google/start" || url.pathname === "/api/v1/auth/google/link/start") {
      const isLink = url.pathname === "/api/v1/auth/google/link/start";
      if (request.method !== (isLink ? "POST" : "GET")) return methodNotAllowedResponse(requestId, cors, isLink ? "POST, OPTIONS" : "GET, OPTIONS");
      if (!env.DB || !env.GOOGLE_CLIENT_ID || !env.GOOGLE_CLIENT_SECRET || !env.GOOGLE_REDIRECT_URI) return jsonResponse(error("SERVICE_UNAVAILABLE", "Google sign-in is not configured."), 503, requestId, cors);
      if (!webAppRedirectBase(env)) return jsonResponse(error("SERVICE_UNAVAILABLE", "The web application redirect must use HTTPS and an origin listed in ALLOWED_ORIGINS."), 503, requestId, cors);
      let redirectUri: URL;
      try { redirectUri = new URL(env.GOOGLE_REDIRECT_URI); } catch { return jsonResponse(error("SERVICE_UNAVAILABLE", "Google sign-in is not configured."), 503, requestId, cors); }
      if (redirectUri.protocol !== "https:" && redirectUri.hostname !== "localhost" && redirectUri.hostname !== "127.0.0.1") return jsonResponse(error("SERVICE_UNAVAILABLE", "Google redirect URI must use HTTPS."), 503, requestId, cors);

      const webCodeChallenge = isLink ? null : url.searchParams.get("code_challenge");
      if (!isLink && (!webCodeChallenge || !/^[A-Za-z0-9_-]{43}$/.test(webCodeChallenge))) {
        return jsonResponse(error("INVALID_REQUEST", "A valid web client PKCE code_challenge is required."), 400, requestId, cors);
      }

      let accountId: string | null = null;
      let deviceId: string | null = null;
      let sessionTokenHash: string | null = null;
      const isFormNavigation = isLink &&
        request.headers.get("Content-Type")?.split(";")[0]?.trim().toLowerCase() === "application/x-www-form-urlencoded";
      if (isFormNavigation && origin !== webAppRedirectBase(env)?.origin) {
        return jsonResponse(error("ORIGIN_NOT_ALLOWED", "Account linking form submissions must originate from the configured web app."), 403, requestId, cors);
      }
      if (isLink) {
        let token = request.headers.get("Authorization")?.match(/^Bearer ([A-Za-z0-9_-]{43})$/)?.[1] ?? null;
        if (isFormNavigation) {
          const form = await readForm(request);
          const tokens = form?.getAll("access_token") ?? [];
          token = tokens.length === 1 && [...(form?.keys() ?? [])].length === 1 ? tokens[0] : null;
        }
        if (!token || !/^[A-Za-z0-9_-]{43}$/.test(token)) {
          return jsonResponse(error("UNAUTHORIZED", "A valid device session is required to link Google."), 401, requestId, cors);
        }
        const authRequest = isFormNavigation
          ? new Request(request.url, { headers: { Authorization: "Bearer " + token } })
          : request;
        let principal;
        try { principal = await authenticateRequest(authRequest, env.DB); } catch { return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors); }
        if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required to link Google."), 401, requestId, cors);
        accountId = principal.accountId;
        deviceId = principal.deviceId;
        sessionTokenHash = await hashAccessToken(token);
      }
      if (!env.PAIRING_RATE_LIMIT_SECRET || env.PAIRING_RATE_LIMIT_SECRET.length < 32) {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Google sign-in rate limiting is not configured."), 503, requestId, cors);
      }
      const callerIp = request.headers.get("CF-Connecting-IP");
      if (!callerIp) return jsonResponse(error("BAD_REQUEST", "Caller network identity is unavailable."), 400, requestId, cors);
      try {
        const callerKeyHash = await hashCaller("google-oauth-start:" + callerIp, env.PAIRING_RATE_LIMIT_SECRET);
        if (!await allowRateLimitedAttempt(env.DB, callerKeyHash)) {
          return jsonResponse(error("RATE_LIMITED", "Too many Google sign-in attempts. Try again later."), 429, requestId, cors);
        }
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Google sign-in rate limiting is unavailable."), 503, requestId, cors);
      }
      try {
        const transaction = await createOidcTransaction(env.DB, accountId, deviceId, sessionTokenHash, undefined, webCodeChallenge);
        const verifier = createPkceVerifier();
        const authorizationUrl = await createGoogleAuthorizationUrl({ clientId: env.GOOGLE_CLIENT_ID, clientSecret: env.GOOGLE_CLIENT_SECRET, redirectUri: env.GOOGLE_REDIRECT_URI }, transaction.state, transaction.nonce, verifier);
        const headers = new Headers(cors);
        headers.append("Set-Cookie", "__Host-rc_google_oidc=" + transaction.state + "." + verifier + "; Path=/; Max-Age=600; HttpOnly; Secure; SameSite=Lax");
        headers.set("Cache-Control", "no-store");
        if (isLink && isFormNavigation) {
          headers.set("Location", authorizationUrl);
          headers.set("Referrer-Policy", "no-referrer");
          return new Response(null, { status: 303, headers });
        }
        if (isLink) return jsonResponse({ ok: true, authorizationUrl }, 200, requestId, headers);
        headers.set("Location", authorizationUrl);
        return new Response(null, { status: 302, headers });
      } catch { return jsonResponse(error("GOOGLE_SIGN_IN_UNAVAILABLE", "Google sign-in could not be started."), 503, requestId, cors); }
    }

    if (url.pathname === "/api/v1/auth/google/callback") {
      if (request.method !== "GET") return methodNotAllowedResponse(requestId, cors, "GET, OPTIONS");
      const clearCookie = "__Host-rc_google_oidc=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Lax";
      const finish = (fragment: Record<string, string>, status: number): Response => {
        if (!env.WEB_APP_REDIRECT_URI || !webAppRedirectBase(env)) {
          const headers = new Headers(cors);
          headers.append("Set-Cookie", clearCookie);
          return jsonResponse(error("SERVICE_UNAVAILABLE", "The web application redirect is not configured for an allowed origin."), 503, requestId, headers);
        }
        const response = oauthRedirectResponse(env, fragment, clearCookie, requestId);
        if (status >= 400 && response.status === 503) return response;
        return response;
      };
      if (!env.DB || !env.GOOGLE_CLIENT_ID || !env.GOOGLE_CLIENT_SECRET || !env.GOOGLE_REDIRECT_URI) {
        return finish({ google_error: "GOOGLE_SIGN_IN_UNAVAILABLE" }, 503);
      }
      const state = url.searchParams.get("state") ?? "";
      const code = url.searchParams.get("code") ?? "";
      if (url.searchParams.has("error") || !code || !/^[A-Za-z0-9_-]{43}$/.test(state) || code.length > 4096) {
        return finish({ google_error: "GOOGLE_AUTHORIZATION_FAILED" }, 400);
      }
      const cookie = request.headers.get("Cookie")?.split(";").map((part) => part.trim()).find((part) => part.startsWith("__Host-rc_google_oidc="))?.slice("__Host-rc_google_oidc=".length) ?? "";
      const cookieParts = cookie.split(".");
      if (cookieParts.length !== 2 || !constantTimeSecretEqual(cookieParts[0], state) || !/^[A-Za-z0-9_-]{43}$/.test(cookieParts[1])) {
        return finish({ google_error: "OIDC_STATE_INVALID" }, 400);
      }
      try {
        const transaction = await consumeOidcTransaction(env.DB, state);
        if (!transaction) return finish({ google_error: "OIDC_STATE_INVALID" }, 400);
        const config = { clientId: env.GOOGLE_CLIENT_ID, clientSecret: env.GOOGLE_CLIENT_SECRET, redirectUri: env.GOOGLE_REDIRECT_URI };
        const idToken = await exchangeGoogleAuthorizationCode(code, cookieParts[1], config);
        const identity = await verifyGoogleIdToken(idToken, config.clientId, transaction.nonceHash);
        if (transaction.accountId) {
          if (!await isOidcLinkSessionActive(env.DB, transaction)) {
            return finish({ google_error: "OIDC_LINK_SESSION_REVOKED" }, 401);
          }
          await linkGoogleIdentity(env.DB, transaction.accountId, identity);
          return finish({ google_link: "success" }, 200);
        }
        if (!transaction.webCodeChallenge) {
          return finish({ google_error: "WEB_LOGIN_CHALLENGE_MISSING" }, 400);
        }
        const handoffCode = await createGoogleLoginHandoff(env.DB, identity.subject, transaction.webCodeChallenge);
        return finish({ auth_code: handoffCode }, 200);
      } catch {
        return finish({ google_error: "GOOGLE_SIGN_IN_FAILED" }, 401);
      }
    }

    if (url.pathname === "/api/v1/auth/google/exchange") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB || !env.PAIRING_RATE_LIMIT_SECRET || env.PAIRING_RATE_LIMIT_SECRET.length < 32) {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Google login exchange is not configured."), 503, requestId, cors);
      }
      const callerIp = request.headers.get("CF-Connecting-IP");
      if (!callerIp) return jsonResponse(error("BAD_REQUEST", "Caller network identity is unavailable."), 400, requestId, cors);
      try {
        const callerKeyHash = await hashCaller("google-oauth-exchange:" + callerIp, env.PAIRING_RATE_LIMIT_SECRET);
        if (!await allowRateLimitedAttempt(env.DB, callerKeyHash)) {
          return jsonResponse(error("RATE_LIMITED", "Too many Google login exchange attempts. Try again later."), 429, requestId, cors);
        }
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Google login exchange rate limiting is unavailable."), 503, requestId, cors);
      }
      const body = await readJson(request, 1024);
      if (!body) return jsonResponse(error("INVALID_REQUEST", "A JSON handoff code and PKCE verifier are required."), 400, requestId, cors);
      const handoffCode = typeof body.code === "string" ? body.code : "";
      const verifier = typeof body.verifier === "string" ? body.verifier : "";
      if (!/^[A-Za-z0-9_-]{43}$/.test(handoffCode) || !/^[A-Za-z0-9._~-]{43,128}$/.test(verifier)) {
        return jsonResponse(error("INVALID_REQUEST", "The Google login handoff is invalid."), 400, requestId, cors);
      }
      try {
        const subject = await consumeGoogleLoginHandoff(env.DB, handoffCode, verifier);
        if (!subject) return jsonResponse(error("GOOGLE_HANDOFF_INVALID", "The Google login handoff is invalid, expired, or already used."), 401, requestId, cors);
        const session = await createGoogleLoginSessionForSubject(env.DB, subject);
        if (!session) return jsonResponse(error("GOOGLE_ACCOUNT_NOT_LINKED", "This Google account is not linked to an active RustCopilot account."), 403, requestId, cors);
        return jsonResponse({ ok: true, deviceId: session.deviceId, accessToken: session.token, expiresAt: session.expiresAt }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("GOOGLE_LOGIN_UNAVAILABLE", "A web session could not be created."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/auth/logout") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      const token = request.headers.get("Authorization")?.match(/^Bearer ([A-Za-z0-9_-]{43})$/)?.[1];
      if (!token) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        await revokeAccessSession(env.DB, token);
        return jsonResponse({ ok: true, sessionRevoked: true }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("LOGOUT_UNAVAILABLE", "The device session could not be revoked."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices/pairing-codes") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        const issued = await issuePairingCode(env.DB, principal);
        return jsonResponse({ ok: true, code: issued.code, expiresAt: issued.expiresAt }, 201, requestId, cors);
      } catch {
        return jsonResponse(error("PAIRING_UNAVAILABLE", "A pairing code could not be created."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices/enroll") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB || !env.PAIRING_RATE_LIMIT_SECRET || env.PAIRING_RATE_LIMIT_SECRET.length < 32) {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Device enrollment is not configured."), 503, requestId, cors);
      }
      const ip = request.headers.get("CF-Connecting-IP");
      if (!ip) return jsonResponse(error("BAD_REQUEST", "Caller network identity is unavailable."), 400, requestId, cors);
      try {
        const callerKeyHash = await hashCaller(ip, env.PAIRING_RATE_LIMIT_SECRET);
        if (!await allowPairingAttempt(env.DB, callerKeyHash)) {
          return jsonResponse(error("RATE_LIMITED", "Too many pairing attempts. Try again later."), 429, requestId, cors);
        }
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Enrollment rate limiting is unavailable."), 503, requestId, cors);
      }

      const body = await readJson(request);
      if (!body) return jsonResponse(error("INVALID_REQUEST", "A small JSON request body is required."), 400, requestId, cors);
      const code = typeof body.code === "string" ? body.code : "";
      const platform = typeof body.platform === "string" && ["windows", "android", "web"].includes(body.platform)
        ? body.platform as "windows" | "android" | "web"
        : null;
      const displayName = typeof body.displayName === "string" ? body.displayName.trim() : "";
      const trimmedAppVersion = typeof body.appVersion === "string" ? body.appVersion.trim() : "";
      const appVersion = trimmedAppVersion.length > 0 ? trimmedAppVersion : null;
      if (!/^[A-HJ-NP-Z2-9]{10}$/i.test(code) ||
          !platform ||
          displayName.length < 1 || displayName.length > 80 ||
          (appVersion !== null && appVersion.length > 40)) {
        return jsonResponse(error("INVALID_REQUEST", "Pairing code, platform, display name, or app version is invalid."), 400, requestId, cors);
      }

      try {
        const accountId = await consumePairingCode(env.DB, code);
        if (!accountId) return jsonResponse(error("PAIRING_CODE_INVALID", "Pairing code is invalid, expired, or already used."), 400, requestId, cors);
        const deviceId = crypto.randomUUID();
        const now = Math.floor(Date.now() / 1000);
        const session = await prepareAccessSession(env.DB, accountId, deviceId, now);
        await env.DB.batch([
          env.DB.prepare(
            "INSERT INTO devices (id, account_id, platform, display_name, app_version, created_at, last_seen_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
          ).bind(deviceId, accountId, platform, displayName, appVersion, now, now),
          session.statement,
        ]);
        return jsonResponse({ ok: true, device: { id: deviceId, platform, displayName }, accessToken: session.token, expiresAt: session.expiresAt }, 201, requestId, cors);
      } catch {
        return jsonResponse(error("ENROLLMENT_FAILED", "Device enrollment could not be completed. Request a new pairing code and try again."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices/heartbeat") {
      if (request.method !== "POST") return methodNotAllowedResponse(requestId, cors, "POST, OPTIONS");
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        const presence = await recordDeviceHeartbeat(env.DB, principal);
        if (!presence) return jsonResponse(error("DEVICE_NOT_FOUND", "Active device not found."), 404, requestId, cors);
        return jsonResponse({ ok: true, deviceId: principal.deviceId, lastSeenAt: presence.lastSeenAt }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("HEARTBEAT_UNAVAILABLE", "Device presence could not be updated."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices") {
      if (request.method !== "GET") return methodNotAllowedResponse(requestId, cors, "GET, OPTIONS");
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        const devices = await listDevices(env.DB, principal);
        return jsonResponse({ ok: true, devices }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("DEVICES_UNAVAILABLE", "Devices could not be loaded."), 503, requestId, cors);
      }
    }

    const devicePathPrefix = "/api/v1/devices/";
    if (url.pathname.startsWith(devicePathPrefix)) {
      const deviceId = url.pathname.slice(devicePathPrefix.length);
      if (!deviceId.includes("/")) {
        if (request.method !== "DELETE") return methodNotAllowedResponse(requestId, cors, "DELETE, OPTIONS");
        if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
        let principal;
        try {
          principal = await authenticateRequest(request, env.DB);
        } catch {
          return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
        }
        if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
        if (!deviceId || !isValidDeviceId(deviceId)) {
          return jsonResponse(error("INVALID_REQUEST", "Device ID is invalid."), 400, requestId, cors);
        }
        const canonicalDeviceId = deviceId.toLowerCase();
        try {
          const result = await revokeDevice(env.DB, principal.accountId, canonicalDeviceId);
          if (result.status === "not_found") {
            return jsonResponse(error("DEVICE_NOT_FOUND", "Device not found."), 404, requestId, cors);
          }
          return jsonResponse(
            {
              ok: true,
              device: result.device,
              alreadyRevoked: result.status === "already_revoked",
              currentSessionRevoked: principal.deviceId.toLowerCase() === canonicalDeviceId,
            },
            200,
            requestId,
            cors,
          );
        } catch {
          return jsonResponse(error("DEVICES_UNAVAILABLE", "Device could not be revoked."), 503, requestId, cors);
        }
      }
    }


    if (url.pathname === "/api/v1/sync") {
      if (request.method !== "GET" && request.method !== "PUT") {
        return methodNotAllowedResponse(requestId, cors, "GET, PUT, OPTIONS");
      }
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);

      if (request.method === "GET") {
        try {
          const result = await readSyncDocument(env.DB, principal);
          if (result.status === "unsupported") {
            return jsonResponse({ ok: false, error: { code: "SYNC_SCHEMA_UNSUPPORTED", message: "This settings document uses an unsupported schema version." }, schemaVersion: result.schemaVersion, revision: result.revision }, 409, requestId, cors);
          }
          return jsonResponse({ ok: true, document: result.document, revision: result.revision, updatedAt: result.updatedAt }, 200, requestId, cors);
        } catch {
          return jsonResponse(error("SYNC_UNAVAILABLE", "Settings could not be loaded."), 503, requestId, cors);
        }
      }

      const ifMatch = request.headers.get("If-Match");
      const ifNoneMatch = request.headers.get("If-None-Match");
      if (ifMatch !== null && ifNoneMatch !== null) {
        return jsonResponse(error("INVALID_PRECONDITION", "Use If-Match or If-None-Match, not both."), 400, requestId, cors);
      }
      if (ifMatch === null && ifNoneMatch === null) {
        return jsonResponse(error("PRECONDITION_REQUIRED", "A revision precondition is required."), 428, requestId, cors);
      }
      let expectedRevision: number | null;
      if (ifNoneMatch !== null) {
        if (ifNoneMatch.trim() !== "*") return jsonResponse(error("INVALID_PRECONDITION", "If-None-Match must be * for the first write."), 400, requestId, cors);
        expectedRevision = null;
      } else {
        const match = ifMatch!.trim().match(/^"([1-9][0-9]*)"$/);
        if (!match || !Number.isSafeInteger(Number(match[1]))) {
          return jsonResponse(error("INVALID_PRECONDITION", "If-Match must contain a quoted positive revision."), 400, requestId, cors);
        }
        expectedRevision = Number(match[1]);
      }

      const body = await readJson(request, 8 * 1024);
      if (!body) return jsonResponse(error("INVALID_REQUEST", "A valid JSON document up to 8 KiB is required."), 400, requestId, cors);
      const document = validateSyncDocument(body);
      if (!document) return jsonResponse(error("INVALID_SYNC_DOCUMENT", "Settings document does not match the strict v1 allow-list."), 400, requestId, cors);

      try {
        const result = await writeSyncDocument(env.DB, principal, document, expectedRevision);
        if (result.status === "unsupported") {
          return jsonResponse({ ok: false, error: { code: "SYNC_SCHEMA_UNSUPPORTED", message: "This settings document uses an unsupported schema version." }, schemaVersion: result.schemaVersion, revision: result.revision }, 409, requestId, cors);
        }
        if (result.status === "conflict") {
          return jsonResponse({ ok: false, error: { code: "SYNC_CONFLICT", message: "Settings changed on another device. Fetch the latest revision before retrying." }, revision: result.revision }, 409, requestId, cors);
        }
        return jsonResponse({ ok: true, revision: result.revision, updatedAt: result.updatedAt }, 200, requestId, cors);
      } catch {
        return jsonResponse(error("SYNC_UNAVAILABLE", "Settings could not be saved."), 503, requestId, cors);
      }
    }

    if (url.pathname.startsWith("/api/")) return jsonResponse(error("NOT_FOUND", "API route not found."), 404, requestId, cors);
    return jsonResponse(error("NOT_FOUND", "Route not found."), 404, requestId, cors);
  },
};
