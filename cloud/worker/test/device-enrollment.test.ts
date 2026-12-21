import { describe, expect, it } from "vitest";
import worker from "../src/index";

describe("device enrollment routes", () => {
  it("does not issue pairing codes without a configured database", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/pairing-codes", { method: "POST" }),
      {},
    );

    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });
  });

  it("fails closed when enrollment rate-limit configuration is missing", async () => {
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/enroll", {
        method: "POST",
        headers: { "Content-Type": "application/json", "CF-Connecting-IP": "192.0.2.1" },
        body: JSON.stringify({ code: "ABCDEFG234", platform: "windows", displayName: "Desktop" }),
      }),
      {},
    );

    expect(response.status).toBe(503);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "SERVICE_UNAVAILABLE" },
    });
  });

  it("does not allow unauthenticated callers to issue pairing codes", async () => {
    const db = {
      prepare: () => { throw new Error("database should not be queried"); },
      batch: async () => [],
    };
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/pairing-codes", { method: "POST" }),
      { DB: db },
    );

    expect(response.status).toBe(401);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "UNAUTHORIZED" },
    });
  });

  it("does not accept an enrollment request without a caller network identity", async () => {
    const db = {
      prepare: () => { throw new Error("database should not be queried"); },
      batch: async () => [],
    };
    const response = await worker.fetch(
      new Request("https://cloud.example.test/api/v1/devices/enroll", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code: "ABCDEFG234", platform: "windows", displayName: "Desktop" }),
      }),
      { DB: db, PAIRING_RATE_LIMIT_SECRET: "x".repeat(32) },
    );

    expect(response.status).toBe(400);
    expect(await response.json()).toMatchObject({
      ok: false,
      error: { code: "BAD_REQUEST" },
    });
  });
});
