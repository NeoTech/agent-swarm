// Web console Basic authentication per RFC 7617; SHA-256 per FIPS 180-4 through Web Crypto.
import { hashToken } from "./auth.js";
import { errorResponse } from "./protocol.js";
import type { Credential } from "./token_rules.js";
import { webConsolePage } from "./web_console_page.js";

export interface WebConsoleEnv {
  COOR_WEB_CONSOLE_AUTH?: string;
  COOR_WEB_CONSOLE_VIEW?: string;
}

export const WEB_USER = /^[a-z0-9][a-z0-9._-]{0,31}$/;

/** Compare every hash character without a prefix-dependent return. */
function sameHash(a: string, b: string): boolean {
  let diff = a.length ^ b.length;
  for (let i = 0; i < 64; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

export async function webCredential(request: Request, env: WebConsoleEnv): Promise<Credential | Response> {
  if (!env.COOR_WEB_CONSOLE_AUTH && !env.COOR_WEB_CONSOLE_VIEW) return errorResponse(404, "not_found", "unknown route");
  if (new URL(request.url).protocol !== "https:") return errorResponse(403, "forbidden", "web console needs HTTPS");
  let user = "",
    password = "";
  try {
    const header = request.headers.get("Authorization") ?? "";
    if (/^Basic /i.test(header) && header.length <= 4096) {
      const decoded = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(
        Uint8Array.from(atob(header.slice(6)), (c) => c.charCodeAt(0)),
      );
      const colon = decoded.indexOf(":");
      if (colon >= 0) {
        user = decoded.slice(0, colon);
        password = decoded.slice(colon + 1);
      }
    }
  } catch {
    /* Invalid Basic input gets the same challenge as a wrong password. */
  }
  const hash = await hashToken(password);
  let full = false,
    view = false,
    viewUser = false;
  for (const [secret, writable] of [
    [env.COOR_WEB_CONSOLE_AUTH, true],
    [env.COOR_WEB_CONSOLE_VIEW, false],
  ] as const) {
    for (const line of secret?.split(/\r?\n/) ?? []) {
      const parts = line.split(":");
      // The digits of a hash tool can be upper case (#652).
      const stored = (parts[1] ?? "").toLowerCase();
      const validHash = parts.length === 2 && /^[0-9a-f]{64}$/.test(stored);
      const match = sameHash(hash, validHash ? stored : "0".repeat(64));
      if (WEB_USER.test(user) && parts[0] === user && validHash) {
        if (!writable) viewUser = true;
        if (password.length > 0 && match) {
          if (writable) full = true;
          else view = true;
        }
      }
    }
  }
  // Read-only wins by user name, even when the two passwords differ.
  if (full || view) return { kind: "web", user, writable: full && !viewUser };
  const response = errorResponse(401, "unauthorized", "web console login required");
  response.headers.set("WWW-Authenticate", 'Basic realm="coor console", charset="UTF-8"');
  response.headers.set("Cache-Control", "no-store");
  return response;
}

export async function webPage(request: Request, env: WebConsoleEnv): Promise<Response> {
  const credential = await webCredential(request, env);
  if (credential instanceof Response) return credential;
  if (request.method !== "GET") return errorResponse(405, "method_not_allowed", "console needs GET");
  return new Response(webConsolePage(credential.kind === "web" && credential.writable), {
    headers: {
      "Content-Type": "text/html; charset=utf-8",
      "Cache-Control": "no-store",
      "Content-Security-Policy":
        "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
      "X-Content-Type-Options": "nosniff",
      "Referrer-Policy": "no-referrer",
    },
  });
}

/** Keep configured credentials and the current Basic password out of message fields. */
export function containsWebSecret(request: Request, env: WebConsoleEnv, ...values: string[]): boolean {
  const secrets = [env.COOR_WEB_CONSOLE_AUTH, env.COOR_WEB_CONSOLE_VIEW].flatMap((secret) =>
    secret ? [secret, ...secret.split(/\r?\n/)] : [],
  );
  const header = request.headers.get("Authorization") ?? "";
  if (/^Basic /i.test(header)) {
    try {
      const decoded = new TextDecoder().decode(Uint8Array.from(atob(header.slice(6)), (c) => c.charCodeAt(0)));
      secrets.push(decoded.slice(decoded.indexOf(":") + 1));
    } catch {
      return true;
    }
  }
  return secrets.some((secret) => secret && values.some((value) => value.includes(secret)));
}
