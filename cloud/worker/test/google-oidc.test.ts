import { describe, expect, it } from "vitest";
import { verifyGoogleIdToken } from "../src/google-oidc";

function b64(value: unknown): string {
  return btoa(JSON.stringify(value)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

describe("Google OIDC token verification", () => {
  it("rejects malformed tokens before attempting network access", async () => {
    await expect(verifyGoogleIdToken("not-a-jwt", "client", "nonce", 1000, async () => {
      throw new Error("network must not be called");
    })).rejects.toThrow("Malformed ID token");
  });

  it("rejects unsupported signing algorithms", async () => {
    const token = [b64({ alg: "HS256", kid: "key" }), b64({}), "AA"].join(".");
    await expect(verifyGoogleIdToken(token, "client", "nonce", 1000, async () => {
      throw new Error("network must not be called");
    })).rejects.toThrow("Unsupported ID token signing key");
  });

  it("rejects tokens with malformed claim structure after parsing", async () => {
    const token = [b64({ alg: "RS256", kid: "key" }), b64({ iss: "https://accounts.google.com" }), "AA"].join(".");
    await expect(verifyGoogleIdToken(token, "client", "nonce", 1000, async () => new Response(
      JSON.stringify({ keys: [] }), { status: 200 },
    ))).rejects.toThrow("Unknown Google signing key");
  });
});
