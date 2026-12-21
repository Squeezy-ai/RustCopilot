import { authenticateRequest, createAccessSession, type D1Database } from "./auth";
import { issuePairingCode, consumePairingCode } from "./pairing";
import { allowPairingAttempt } from "./pairing-rate-limit";
import { isValidDeviceId, listDevices, revokeDevice } from "./devices";

export interface Env {
  ALLOWED_ORIGINS?: string;
  DB?: D1Database;
  PAIRING_RATE_LIMIT_SECRET?: string;
}

const SERVICE_NAME = "rustcopilot-cloud-api";
const API_VERSION = "v1";
const ALLOWED_METHODS = "GET, POST, DELETE, OPTIONS";
const ALLOWED_HEADERS = "Content-Type, Authorization, X-Request-Id";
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

function corsHeaders(origin: string): Headers {
  const headers = new Headers();
  headers.set("Access-Control-Allow-Origin", origin);
  headers.set("Vary", "Origin");
  headers.set("Access-Control-Allow-Methods", ALLOWED_METHODS);
  headers.set("Access-Control-Allow-Headers", ALLOWED_HEADERS);
  headers.set("Access-Control-Max-Age", "600");
  return headers;
}

function error(code: string, message: string): Record<string, unknown> {
  return { ok: false, error: { code, message } };
}

async function readJson(request: Request): Promise<Record<string, unknown> | null> {
  if (!request.headers.get("Content-Type")?.toLowerCase().startsWith("application/json")) return null;
  const declaredLength = Number(request.headers.get("Content-Length") ?? "0");
  if (!Number.isFinite(declaredLength) || declaredLength > MAX_BODY_BYTES) return null;
  if (!request.body) return null;

  const reader = request.body.getReader();
  const chunks: Uint8Array[] = [];
  let totalBytes = 0;
  try {
    while (true) {
      const { done, value } = await reader.read();
      if (done) break;
      totalBytes += value.byteLength;
      if (totalBytes > MAX_BODY_BYTES) {
        await reader.cancel();
        return null;
      }
      chunks.push(value);
    }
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
    const value: unknown = JSON.parse(new TextDecoder().decode(bytes));
    if (!value || typeof value !== "object" || Array.isArray(value)) return null;
    return value as Record<string, unknown>;
  } catch {
    return null;
  }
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
      if (requestedMethod && !["GET", "POST", "DELETE"].includes(requestedMethod)) {
        return jsonResponse(error("METHOD_NOT_ALLOWED", "Requested method is not allowed."), 405, requestId);
      }
      cors.set("X-Request-Id", requestId);
      cors.set("Cache-Control", "no-store");
      return new Response(null, { status: 204, headers: cors });
    }

    if (url.pathname === "/api/v1/health" && request.method === "GET") {
      return jsonResponse({ ok: true, service: SERVICE_NAME, apiVersion: API_VERSION, status: "healthy" }, 200, requestId, cors);
    }

    if (url.pathname === "/api/v1/devices/pairing-codes" && request.method === "POST") {
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      const principal = await authenticateRequest(request, env.DB);
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      try {
        const issued = await issuePairingCode(env.DB, principal);
        return jsonResponse({ ok: true, code: issued.code, expiresAt: issued.expiresAt }, 201, requestId, cors);
      } catch {
        return jsonResponse(error("PAIRING_UNAVAILABLE", "A pairing code could not be created."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices/enroll" && request.method === "POST") {
      if (!env.DB || !env.PAIRING_RATE_LIMIT_SECRET || env.PAIRING_RATE_LIMIT_SECRET.length < 32) {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Device enrollment is not configured."), 503, requestId, cors);
      }
      const ip = request.headers.get("CF-Connecting-IP");
      if (!ip) return jsonResponse(error("BAD_REQUEST", "Caller network identity is unavailable."), 400, requestId, cors);
      const callerKeyHash = await hashCaller(ip, env.PAIRING_RATE_LIMIT_SECRET);
      try {
        if (!await allowPairingAttempt(env.DB, callerKeyHash)) {
          return jsonResponse(error("RATE_LIMITED", "Too many pairing attempts. Try again later."), 429, requestId, cors);
        }
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Enrollment rate limiting is unavailable."), 503, requestId, cors);
      }

      const body = await readJson(request);
      if (!body) return jsonResponse(error("INVALID_REQUEST", "A small JSON request body is required."), 400, requestId, cors);
      const code = typeof body.code === "string" ? body.code : "";
      const platform = body.platform;
      const displayName = typeof body.displayName === "string" ? body.displayName.trim() : "";
      const appVersion = typeof body.appVersion === "string" ? body.appVersion.trim() : null;
      if (!/^[A-HJ-NP-Z2-9]{10}$/i.test(code) ||
          !["windows", "android", "web"].includes(String(platform)) ||
          displayName.length < 1 || displayName.length > 80 ||
          (appVersion !== null && appVersion.length > 40)) {
        return jsonResponse(error("INVALID_REQUEST", "Pairing code, platform, display name, or app version is invalid."), 400, requestId, cors);
      }

      try {
        const accountId = await consumePairingCode(env.DB, code);
        if (!accountId) return jsonResponse(error("PAIRING_CODE_INVALID", "Pairing code is invalid, expired, or already used."), 400, requestId, cors);
        const deviceId = crypto.randomUUID();
        const now = Math.floor(Date.now() / 1000);
        await env.DB.prepare(
          "INSERT INTO devices (id, account_id, platform, display_name, app_version, created_at, last_seen_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
        ).bind(deviceId, accountId, platform, displayName, appVersion, now, now).run();
        const session = await createAccessSession(env.DB, accountId, deviceId, now);
        return jsonResponse({ ok: true, device: { id: deviceId, platform, displayName }, accessToken: session.token, expiresAt: session.expiresAt }, 201, requestId, cors);
      } catch {
        return jsonResponse(error("ENROLLMENT_FAILED", "Device enrollment could not be completed. Request a new pairing code and try again."), 503, requestId, cors);
      }
    }

    if (url.pathname === "/api/v1/devices" && request.method === "GET") {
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
    if (url.pathname.startsWith(devicePathPrefix) && request.method === "DELETE") {
      if (!env.DB) return jsonResponse(error("SERVICE_UNAVAILABLE", "Cloud database is not configured."), 503, requestId, cors);
      const deviceId = url.pathname.slice(devicePathPrefix.length);
      let principal;
      try {
        principal = await authenticateRequest(request, env.DB);
      } catch {
        return jsonResponse(error("SERVICE_UNAVAILABLE", "Authentication is unavailable."), 503, requestId, cors);
      }
      if (!principal) return jsonResponse(error("UNAUTHORIZED", "A valid device session is required."), 401, requestId, cors);
      if (!deviceId || deviceId.includes("/") || !isValidDeviceId(deviceId)) {
        return jsonResponse(error("INVALID_REQUEST", "Device ID is invalid."), 400, requestId, cors);
      }
      try {
        const result = await revokeDevice(env.DB, principal.accountId, deviceId);
        if (result.status === "not_found") {
          return jsonResponse(error("DEVICE_NOT_FOUND", "Device not found."), 404, requestId, cors);
        }
        return jsonResponse(
          {
            ok: true,
            device: result.device,
            alreadyRevoked: result.status === "already_revoked",
            currentSessionRevoked: principal.deviceId === deviceId,
          },
          200,
          requestId,
          cors,
        );
      } catch {
        return jsonResponse(error("DEVICES_UNAVAILABLE", "Device could not be revoked."), 503, requestId, cors);
      }
    }

    if (url.pathname.startsWith("/api/")) return jsonResponse(error("NOT_FOUND", "API route not found."), 404, requestId, cors);
    return jsonResponse(error("NOT_FOUND", "Route not found."), 404, requestId, cors);
  },
};
