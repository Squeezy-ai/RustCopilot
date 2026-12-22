import { describe, expect, it } from "vitest";
import { verifyGoogleIdToken } from "../src/google-oidc";

const CLIENT_ID = "rustcopilot-test.apps.googleusercontent.com";
const NONCE = "test-nonce-value";
const NOW = 1_800_000_000;

function b64(value: unknown): string {
  return Buffer.from(JSON.stringify(value)).toString("base64url");
}

async function makeSignedToken(overrides: Record<string, unknown> = {}) {
  const pair = await crypto.subtle.generateKey({
    name: "RSASSA-PKCS1-v1_5",
    modulusLength: 2048,
    publicExponent: new Uint8Array([1, 0, 1]),
    hash: "SHA-256",
  }, true, ["sign", "verify"]);
  const jwk = await crypto.subtle.exportKey("jwk", pair.publicKey) as JsonWebKey & {
    kid: string; use: string; alg: string;
  };
  Object.assign(jwk, { kid: "test-key", use: "sig", alg: "RS256" });
  const header = b64({ alg: "RS256", kid: "test-key", typ: "JWT" });
  const payload = b64({
    iss: "https://accounts.google.com",
    aud: CLIENT_ID,
    azp: CLIENT_ID,
    exp: NOW + 300,
    iat: NOW,
    nonce: NONCE,
    sub: "google-subject-123",
    email: "person@example.com",
    email_verified: true,
    name: "Test User",
    ...overrides,
  });
  const input = header + "." + payload;
  const signature = await crypto.subtle.sign(
    "RSASSA-PKCS1-v1_5",
    pair.privateKey,
    new TextEncoder().encode(input),
  );
  return {
    token: input + "." + Buffer.from(signature).toString("base64url"),
    jwks: { keys: [jwk] },
  };
}

async function nonceHash(nonce: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(nonce));
  return Buffer.from(digest).toString("base64url");
}

function keyFetcher(jwks: unknown): typeof fetch {
  return async () => new Response(JSON.stringify(jwks), {
    status: 200,
    headers: { "Content-Type": "application/json" },
  });
}

describe("Google OIDC token verification", () => {
  it("rejects malformed tokens before attempting network access", async () => {
    await expect(verifyGoogleIdToken("not-a-jwt", CLIENT_ID, NONCE, NOW, async () => {
      throw new Error("network must not be called");
    })).rejects.toThrow("Malformed ID token");
  });

  it("rejects unsupported signing algorithms", async () => {
    const token = [b64({ alg: "HS256", kid: "key" }), b64({}), "AA"].join(".");
    await expect(verifyGoogleIdToken(token, CLIENT_ID, NONCE, NOW, async () => {
      throw new Error("network must not be called");
    })).rejects.toThrow("Unsupported ID token signing key");
  });

  it("rejects unknown signing keys", async () => {
    const token = [b64({ alg: "RS256", kid: "missing" }), b64({}), "AA"].join(".");
    await expect(verifyGoogleIdToken(token, CLIENT_ID, NONCE, NOW, async () => new Response(
      JSON.stringify({ keys: [] }), { status: 200 },
    ))).rejects.toThrow("Unknown Google signing key");
  });

  it("accepts a correctly signed Google identity and normalizes its email", async () => {
    const { token, jwks } = await makeSignedToken({ email: "PERSON@EXAMPLE.COM" });
    await expect(verifyGoogleIdToken(token, CLIENT_ID, await nonceHash(NONCE), NOW, keyFetcher(jwks))).resolves.toEqual({
      subject: "google-subject-123",
      email: "person@example.com",
      name: "Test User",
    });
  });

  it("rejects a tampered signature", async () => {
    const { token, jwks } = await makeSignedToken();
    const parts = token.split(".");
    parts[2] = (parts[2][0] === "A" ? "B" : "A") + parts[2].slice(1);
    await expect(verifyGoogleIdToken(parts.join("."), CLIENT_ID, await nonceHash(NONCE), NOW, keyFetcher(jwks)))
      .rejects.toThrow("Invalid ID token signature");
  });

  it("rejects an ID token before its not-before time", async () => {
    const { token, jwks } = await makeSignedToken({ nbf: NOW + 120 });
    await expect(verifyGoogleIdToken(token, CLIENT_ID, await nonceHash(NONCE), NOW, keyFetcher(jwks)))
      .rejects.toThrow("ID token is not yet valid");
  });

  it("rejects a nonce mismatch and unverified email", async () => {
    const nonceToken = await makeSignedToken({ nonce: "different-nonce" });
    await expect(verifyGoogleIdToken(nonceToken.token, CLIENT_ID, await nonceHash(NONCE), NOW, keyFetcher(nonceToken.jwks)))
      .rejects.toThrow("Invalid OIDC nonce");

    const emailToken = await makeSignedToken({ email_verified: false });
    await expect(verifyGoogleIdToken(emailToken.token, CLIENT_ID, await nonceHash(NONCE), NOW, keyFetcher(emailToken.jwks)))
      .rejects.toThrow("Google email is not verified");
  });
});
