const GOOGLE_ISSUER = "https://accounts.google.com";
const GOOGLE_JWKS_URL = "https://www.googleapis.com/oauth2/v3/certs";
const MAX_CLOCK_SKEW_SECONDS = 60;
const MAX_ID_TOKEN_AGE_SECONDS = 10 * 60;

export interface GoogleIdentity {
  subject: string;
  email: string;
  name: string | null;
}

interface GoogleIdTokenClaims {
  iss?: unknown;
  aud?: unknown;
  azp?: unknown;
  exp?: unknown;
  iat?: unknown;
  nbf?: unknown;
  nonce?: unknown;
  sub?: unknown;
  email?: unknown;
  email_verified?: unknown;
  name?: unknown;
}

interface GoogleJwk extends JsonWebKey {
  kid?: string;
  use?: string;
  alg?: string;
}

interface JwkSet {
  keys?: GoogleJwk[];
}

function decodeBase64Url(value: string): Uint8Array {
  if (!/^[A-Za-z0-9_-]+$/.test(value)) throw new Error("Invalid JWT encoding");
  const base64 = value.replaceAll("-", "+").replaceAll("_", "/");
  const padded = base64 + "=".repeat((4 - base64.length % 4) % 4);
  const binary = atob(padded);
  return Uint8Array.from(binary, (char) => char.charCodeAt(0));
}

function decodeJsonPart<T>(value: string): T {
  return JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(decodeBase64Url(value))) as T;
}

async function sha256Base64Url(value: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  let binary = "";
  for (const byte of new Uint8Array(digest)) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function constantTimeEqual(left: string, right: string): boolean {
  const a = new TextEncoder().encode(left);
  const b = new TextEncoder().encode(right);
  let diff = a.length ^ b.length;
  for (let i = 0; i < Math.max(a.length, b.length); i += 1) diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return diff === 0;
}

/** Verifies Google's RS256 signature and all security-critical OIDC claims. */
export async function verifyGoogleIdToken(
  token: string,
  clientId: string,
  expectedNonceHash: string,
  nowSeconds = Math.floor(Date.now() / 1000),
  fetcher: typeof fetch = fetch,
): Promise<GoogleIdentity> {
  if (!clientId || !expectedNonceHash || token.length > 16_384) throw new Error("Invalid OIDC input");
  const parts = token.split(".");
  if (parts.length !== 3) throw new Error("Malformed ID token");

  const header = decodeJsonPart<{ alg?: unknown; kid?: unknown }>(parts[0]);
  if (header.alg !== "RS256" || typeof header.kid !== "string" || header.kid.length > 128) {
    throw new Error("Unsupported ID token signing key");
  }
  const claims = decodeJsonPart<GoogleIdTokenClaims>(parts[1]);

  const response = await fetcher(GOOGLE_JWKS_URL, {
    headers: { Accept: "application/json" },
    cf: { cacheTtl: 300, cacheEverything: true },
  } as RequestInit);
  if (!response.ok) throw new Error("Google signing keys unavailable");
  const jwks = await response.json() as JwkSet;
  const jwk = jwks.keys?.find((key) => key.kid === header.kid && key.kty === "RSA" && key.use === "sig" && key.alg === "RS256");
  if (!jwk) throw new Error("Unknown Google signing key");

  const key = await crypto.subtle.importKey("jwk", jwk, { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" }, false, ["verify"]);
  const signed = new TextEncoder().encode(parts[0] + "." + parts[1]);
  const signature = decodeBase64Url(parts[2]);
  // Copy into an ArrayBuffer-backed view: WebCrypto rejects SharedArrayBuffer-capable views.
  const signatureBuffer = new ArrayBuffer(signature.byteLength);
  new Uint8Array(signatureBuffer).set(signature);
  if (!await crypto.subtle.verify("RSASSA-PKCS1-v1_5", key, signatureBuffer, signed)) {
    throw new Error("Invalid ID token signature");
  }

  const audienceOk = claims.aud === clientId ||
    (Array.isArray(claims.aud) && claims.aud.length === 1 && claims.aud[0] === clientId);
  const issuedAt = typeof claims.iat === "number" ? claims.iat : NaN;
  const expiresAt = typeof claims.exp === "number" ? claims.exp : NaN;
  const notBefore = claims.nbf === undefined ? null : typeof claims.nbf === "number" ? claims.nbf : NaN;
  if (claims.iss !== GOOGLE_ISSUER && claims.iss !== "accounts.google.com") throw new Error("Invalid token issuer");
  if (!audienceOk) throw new Error("Invalid token audience");
  if (claims.azp !== undefined && claims.azp !== clientId) throw new Error("Invalid authorized party");
  if (!Number.isFinite(expiresAt) || expiresAt <= nowSeconds - MAX_CLOCK_SKEW_SECONDS) throw new Error("Expired ID token");
  if (notBefore !== null && (!Number.isFinite(notBefore) || notBefore > nowSeconds + MAX_CLOCK_SKEW_SECONDS)) {
    throw new Error("ID token is not yet valid");
  }
  if (!Number.isFinite(issuedAt) || issuedAt > nowSeconds + MAX_CLOCK_SKEW_SECONDS || nowSeconds - issuedAt > MAX_ID_TOKEN_AGE_SECONDS) {
    throw new Error("Invalid ID token issue time");
  }
  if (typeof claims.nonce !== "string" || !constantTimeEqual(await sha256Base64Url(claims.nonce), expectedNonceHash)) throw new Error("Invalid OIDC nonce");
  if (typeof claims.sub !== "string" || claims.sub.length < 1 || claims.sub.length > 255) throw new Error("Invalid Google subject");
  if (claims.email_verified !== true || typeof claims.email !== "string" || claims.email.length > 320 || !claims.email.includes("@")) {
    throw new Error("Google email is not verified");
  }

  return {
    subject: claims.sub,
    email: claims.email.toLowerCase(),
    name: typeof claims.name === "string" && claims.name.length <= 200 ? claims.name : null,
  };
}
