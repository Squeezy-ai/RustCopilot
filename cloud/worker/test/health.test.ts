import { describe, expect, it } from "vitest";
import worker from "../src/index";

const env = { ALLOWED_ORIGINS: "https://app.example.test, http://localhost:5173" };

describe("RustCopilot Cloud API foundation", () => {
  it("returns a versioned health response", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/health"),
      env,
    );

    expect(response.status).toBe(200);
    expect(response.headers.get("Cache-Control")).toBe("no-store");
    expect(response.headers.get("X-Request-Id")).toBeTruthy();
    expect(await response.json()).toMatchObject({
      ok: true,
      service: "rustcopilot-cloud-api",
      apiVersion: "v1",
      status: "healthy",
    });
  });

  it("allows an exact configured browser origin", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/health", {
        headers: { Origin: "https://app.example.test" },
      }),
      env,
    );

    expect(response.status).toBe(200);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
  });

  it("rejects an unconfigured browser origin", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/health", {
        headers: { Origin: "https://evil.example.test" },
      }),
      env,
    );

    expect(response.status).toBe(403);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBeNull();
  });

  it("does not expose unknown API routes", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/not-implemented"),
      env,
    );

    expect(response.status).toBe(404);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "NOT_FOUND" },
    });
  });

  it("rejects preflight methods outside the API allow-list with CORS headers", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/health", {
        method: "OPTIONS",
        headers: {
          Origin: "https://app.example.test",
          "Access-Control-Request-Method": "PATCH",
        },
      }),
      env,
    );

    expect(response.status).toBe(405);
    expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
    expect(response.headers.get("Allow")).toContain("OPTIONS");
  });

  it("returns 405 with Allow for unsupported methods on known routes", async () => {
    const cases = [
      ["PUT", "/api/v1/health", "GET"],
      ["GET", "/api/v1/bootstrap", "POST"],
      ["GET", "/api/v1/devices/pairing-codes", "POST"],
      ["DELETE", "/api/v1/devices/enroll", "POST"],
      ["GET", "/api/v1/devices/heartbeat", "POST"],
      ["POST", "/api/v1/devices", "GET"],
      ["GET", "/api/v1/devices/11111111-1111-4111-8111-111111111111", "DELETE"],
      ["DELETE", "/api/v1/sync", "GET, PUT"],
    ] as const;

    for (const [method, path, allowed] of cases) {
      const response = await worker.fetch(
        new Request(`https://cloud.example.test${path}`, {
          method,
          headers: { Origin: "https://app.example.test" },
        }),
        env,
      );

      expect(response.status).toBe(405);
      expect(response.headers.get("Allow")).toContain(allowed);
      expect(response.headers.get("Access-Control-Allow-Origin")).toBe("https://app.example.test");
      expect(await response.json()).toMatchObject({
        ok: false,
        error: { code: "METHOD_NOT_ALLOWED" },
      });
    }
  });
});
