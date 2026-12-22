/**
 * Minimal browser-side Google login/link helper for the future RustCopilot web app.
 *
 * Bearer access tokens stay in module memory. Do not copy them into localStorage,
 * URLs, logs, analytics, or persistent browser storage.
 */

export interface GoogleLoginResult {
  deviceId: string;
  expiresAt: number;
}

export interface GoogleApiError {
  error?: { code?: string; message?: string };
}

const LOGIN_VERIFIER_KEY = "rustcopilot.google.login.verifier";
const API_BASE = (value: string): string => value.replace(/\/+$/, "");

let currentAccessToken: string | null = null;

function base64Url(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function randomVerifier(): string {
  return base64Url(crypto.getRandomValues(new Uint8Array(32)));
}

async function makeChallenge(verifier: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(verifier));
  return base64Url(new Uint8Array(digest));
}

function clearCallbackFragment(): void {
  history.replaceState(null, document.title, window.location.pathname + window.location.search);
}

async function readError(response: Response): Promise<string> {
  try {
    const body = await response.json() as GoogleApiError;
    return body.error?.message ?? body.error?.code ?? "Google sign-in failed.";
  } catch {
    return "Google sign-in failed.";
  }
}

/** Starts top-level Google login; the verifier survives the redirect in tab-scoped sessionStorage. */
export async function beginGoogleLogin(apiBaseUrl: string): Promise<void> {
  const verifier = randomVerifier();
  const challenge = await makeChallenge(verifier);
  sessionStorage.setItem(LOGIN_VERIFIER_KEY, verifier);

  const startUrl = new URL(API_BASE(apiBaseUrl) + "/api/v1/auth/google/start");
  startUrl.searchParams.set("code_challenge", challenge);
  window.location.assign(startUrl.toString());
}

/** Handles the callback fragment, exchanges its one-time code, and keeps the token in memory. */
export async function finishGoogleLogin(apiBaseUrl: string): Promise<GoogleLoginResult | null> {
  const fragment = new URLSearchParams(window.location.hash.slice(1));
  const code = fragment.get("auth_code");
  const errorCode = fragment.get("google_error");
  if (!code && !errorCode) return null;

  // Remove the single-use code from browser history before making any network request.
  clearCallbackFragment();
  const verifier = sessionStorage.getItem(LOGIN_VERIFIER_KEY);
  sessionStorage.removeItem(LOGIN_VERIFIER_KEY);
  if (errorCode) throw new Error("Google sign-in could not be completed (" + errorCode + ").");
  if (!code || !verifier) throw new Error("The Google sign-in handoff is missing or expired.");

  const response = await fetch(API_BASE(apiBaseUrl) + "/api/v1/auth/google/exchange", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    credentials: "omit",
    cache: "no-store",
    body: JSON.stringify({ code, verifier }),
  });
  if (!response.ok) throw new Error(await readError(response));

  const result = await response.json() as {
    ok?: boolean;
    deviceId?: string;
    accessToken?: string;
    expiresAt?: number;
  };
  if (result.ok !== true ||
      typeof result.deviceId !== "string" ||
      typeof result.accessToken !== "string" ||
      !/^[A-Za-z0-9_-]{43}$/.test(result.accessToken) ||
      typeof result.expiresAt !== "number") {
    throw new Error("The cloud API returned an invalid login session.");
  }

  currentAccessToken = result.accessToken;
  return { deviceId: result.deviceId, expiresAt: result.expiresAt };
}

/** Starts account linking from an authenticated web session and navigates to Google's consent page. */
export async function beginGoogleAccountLink(apiBaseUrl: string, accessToken: string): Promise<void> {
  if (!accessToken) throw new Error("An active RustCopilot session is required.");
  const response = await fetch(API_BASE(apiBaseUrl) + "/api/v1/auth/google/link/start", {
    method: "POST",
    headers: { Authorization: "Bearer " + accessToken },
    credentials: "include",
    cache: "no-store",
  });
  if (!response.ok) throw new Error(await readError(response));
  const result = await response.json() as { authorizationUrl?: string };
  if (typeof result.authorizationUrl !== "string") {
    throw new Error("The cloud API did not return a Google authorization URL.");
  }
  window.location.assign(result.authorizationUrl);
}

/** Reads the account-link callback result and immediately removes its fragment. */
export function finishGoogleAccountLink(): "linked" | "error" | null {
  const fragment = new URLSearchParams(window.location.hash.slice(1));
  const linked = fragment.get("google_link") === "success";
  const errorCode = fragment.get("google_error");
  if (!linked && !errorCode) return null;
  clearCallbackFragment();
  return linked ? "linked" : "error";
}

/** Returns the current tab's in-memory bearer token for Authorization headers. */
export function getGoogleAccessToken(): string | null {
  return currentAccessToken;
}

/** Clears the in-memory token, for example after logout or a 401 response. */
export function clearGoogleAccessToken(): void {
  currentAccessToken = null;
}
