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

/** Starts account linking in a popup, keeping the main tab's in-memory session alive. */
export async function beginGoogleAccountLink(apiBaseUrl: string, accessToken: string): Promise<"linked"> {
  if (!accessToken) throw new Error("An active RustCopilot session is required.");
  const popup = window.open("about:blank", "rustcopilot-google-link", "popup,width=520,height=680");
  if (!popup) throw new Error("The browser blocked the Google account-link popup.");

  return new Promise<"linked">((resolve, reject) => {
    let settled = false;
    const finish = (error?: Error): void => {
      if (settled) return;
      settled = true;
      window.clearTimeout(timeoutId);
      window.removeEventListener("message", onMessage);
      if (error) {
        popup.close();
        reject(error);
      } else {
        resolve("linked");
      }
    };
    const onMessage = (event: MessageEvent): void => {
      if (event.origin !== window.location.origin || event.source !== popup) return;
      const data = event.data as { type?: unknown; result?: unknown } | null;
      if (!data || data.type !== "rustcopilot-google-link-result") return;
      if (data.result === "linked") finish();
      else if (data.result === "error") finish(new Error("Google account linking was not completed."));
    };
    const timeoutId = window.setTimeout(
      () => finish(new Error("Google account linking timed out.")),
      5 * 60 * 1000,
    );
    window.addEventListener("message", onMessage);

    try {
      // A top-level form POST makes the API host first-party while setting its Lax state cookie.
      // The token is sent in the HTTPS request body, never in the URL or a third-party fetch.
      const form = popup.document.createElement("form");
      form.method = "POST";
      form.action = API_BASE(apiBaseUrl) + "/api/v1/auth/google/link/start";
      form.enctype = "application/x-www-form-urlencoded";
      const tokenInput = popup.document.createElement("input");
      tokenInput.type = "hidden";
      tokenInput.name = "access_token";
      tokenInput.value = accessToken;
      form.appendChild(tokenInput);
      popup.document.body.replaceChildren(form);
      form.submit();
    } catch (error) {
      finish(error instanceof Error ? error : new Error("Google account linking failed."));
    }
  });
}

/** Completes the link in the popup and reports the result only to its same-origin opener. */
export function finishGoogleAccountLink(): "linked" | "error" | null {
  const fragment = new URLSearchParams(window.location.hash.slice(1));
  const linked = fragment.get("google_link") === "success";
  const errorCode = fragment.get("google_error");
  if (!linked && !errorCode) return null;
  clearCallbackFragment();
  const result = linked ? "linked" : "error";
  if (window.opener && !window.opener.closed) {
    window.opener.postMessage(
      { type: "rustcopilot-google-link-result", result },
      window.location.origin,
    );
    window.close();
  }
  return result;
}

/** Returns the current tab's in-memory bearer token for Authorization headers. */
export function getGoogleAccessToken(): string | null {
  return currentAccessToken;
}

/** Clears the in-memory token, for example after logout or a 401 response. */
export function clearGoogleAccessToken(): void {
  currentAccessToken = null;
}
