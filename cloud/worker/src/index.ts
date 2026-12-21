export interface Env {
  ALLOWED_ORIGINS?: string;
}

const SERVICE_NAME = "rustcopilot-cloud-api";
const API_VERSION = "v1";
const ALLOWED_METHODS = "GET, OPTIONS";
const ALLOWED_HEADERS = "Content-Type, Authorization, If-Match, X-Request-Id";

function jsonResponse(
  body: Record<string, unknown>,
  status: number,
  requestId: string,
  extraHeaders: HeadersInit = {},
): Response {
  const headers = new Headers(extraHeaders);
  headers.set("Content-Type", "application/json; charset=utf-8");
  headers.set("Cache-Control", "no-store");
  headers.set("X-Content-Type-Options", "nosniff");
  headers.set("X-Request-Id", requestId);
  headers.set("Referrer-Policy", "no-referrer");
  return new Response(JSON.stringify(body), { status, headers });
}

function configuredOrigins(value?: string): Set<string> {
  return new Set(
    (value ?? "")
      .split(",")
      .map((origin) => origin.trim())
      .filter(Boolean),
  );
}

function withCors(headers: Headers, origin: string): void {
  headers.set("Access-Control-Allow-Origin", origin);
  headers.set("Vary", "Origin");
  headers.set("Access-Control-Allow-Methods", ALLOWED_METHODS);
  headers.set("Access-Control-Allow-Headers", ALLOWED_HEADERS);
  headers.set("Access-Control-Max-Age", "600");
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const requestId = crypto.randomUUID();
    const url = new URL(request.url);
    const origin = request.headers.get("Origin");
    const origins = configuredOrigins(env.ALLOWED_ORIGINS);

    if (origin && !origins.has(origin)) {
      return jsonResponse(
        { ok: false, error: { code: "ORIGIN_NOT_ALLOWED", message: "Origin is not allowed." } },
        403,
        requestId,
      );
    }

    if (request.method === "OPTIONS") {
      if (!origin) {
        return new Response(null, {
          status: 204,
          headers: {
            "Cache-Control": "no-store",
            "X-Request-Id": requestId,
          },
        });
      }
      const requestedMethod = request.headers.get("Access-Control-Request-Method");
      if (requestedMethod && requestedMethod !== "GET") {
        return jsonResponse(
          { ok: false, error: { code: "METHOD_NOT_ALLOWED", message: "Requested method is not allowed." } },
          405,
          requestId,
        );
      }
      const headers = new Headers();
      withCors(headers, origin);
      headers.set("X-Request-Id", requestId);
      headers.set("Cache-Control", "no-store");
      return new Response(null, { status: 204, headers });
    }

    if (url.pathname === "/api/v1/health" && request.method === "GET") {
      const headers = new Headers();
      if (origin) withCors(headers, origin);
      return jsonResponse(
        { ok: true, service: SERVICE_NAME, apiVersion: API_VERSION, status: "healthy" },
        200,
        requestId,
        headers,
      );
    }

    if (url.pathname.startsWith("/api/")) {
      return jsonResponse(
        { ok: false, error: { code: "NOT_FOUND", message: "API route not found." } },
        404,
        requestId,
        origin ? corsHeaders(origin) : {},
      );
    }

    return jsonResponse(
      { ok: false, error: { code: "NOT_FOUND", message: "Route not found." } },
      404,
      requestId,
      origin ? corsHeaders(origin) : {},
    );
  },
};

function corsHeaders(origin: string): Headers {
  const headers = new Headers();
  withCors(headers, origin);
  return headers;
}
