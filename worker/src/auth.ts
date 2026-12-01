// Caller credential at the edge: reads the Bearer token of docs/protocol.md (sections 1 and 13), makes new tokens and checks the admin secret; HTTP Bearer scheme per RFC 6750, SHA-256 per FIPS 180-4 through the Web Crypto API. NeoTech/agent-swarm#6.

import { sealKey } from "./console_seal.js";
import { type Result, refuse } from "./protocol.js";
import { type Credential, MIN_ADMIN_SECRET_LEN, type Role, TOKEN_RE, isRole, isTokenAgent } from "./token_rules.js";

/** The value of the variable COOR_DEV_AUTH that permits the local test identity. */
export const DEV_AUTH_MODE = "insecure-local";
const DEV_PREFIX = "dev:";
/** The role of the local test identity `dev:<agent id>`. `dev:<agent id>:<role>` names a different role. */
const DEV_ROLE: Role = "worker";
/** The only request hosts that can use the local test identity. `URL.hostname` gives an IPv6 address in brackets. */
const LOCAL_HOSTS = new Set(["localhost", "127.0.0.1", "[::1]"]);

/** The variables of the Worker that the credential check reads. */
export interface AuthEnv {
  /** Only for local tests. */
  COOR_DEV_AUTH?: string;
  /** A Worker secret. Its holder can issue, list and revoke the tokens of each channel. */
  COOR_ADMIN_SECRET?: string;
}

/** Reject a configured admin secret in caller text before it reaches a log. */
export function containsAdminSecret(secret: string | undefined, ...values: (string | null | undefined)[]): boolean {
  return (
    secret !== undefined && secret.length >= MIN_ADMIN_SECRET_LEN && values.some((value) => value?.includes(secret))
  );
}

function hex(bytes: Uint8Array): string {
  let out = "";
  for (const byte of bytes) out += byte.toString(16).padStart(2, "0");
  return out;
}

async function sha256(text: string): Promise<Uint8Array> {
  return new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text)));
}

/** The form of a token in the token table: the SHA-256 hash of the token text, in hex. */
export async function hashToken(token: string): Promise<string> {
  return hex(await sha256(token));
}

/** A new token with its id and its hash. Only the answer of the issue request gets `token`. */
export async function mintToken(): Promise<{ id: string; token: string; hash: string }> {
  const id = hex(crypto.getRandomValues(new Uint8Array(8)));
  const secret = crypto.getRandomValues(new Uint8Array(32));
  let binary = "";
  for (const byte of secret) binary += String.fromCharCode(byte);
  const body = btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
  const token = `coor1.${id}.${body}`;
  return { id, token, hash: await hashToken(token) };
}

/**
 * True if `presented` is the admin secret. The two values are hashed and the
 * hashes are compared in full, so the time shows no length and no prefix.
 * A broker with no secret, or with a short one, has no admin secret.
 */
async function isAdminSecret(presented: string, secret: string | undefined): Promise<boolean> {
  if (secret === undefined || secret.length < MIN_ADMIN_SECRET_LEN) return false;
  const [a, b] = await Promise.all([sha256(presented), sha256(secret)]);
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= (a[i] ?? 0) ^ (b[i] ?? 0);
  return diff === 0;
}

/**
 * The local test identity: the token `dev:<agent id>` or `dev:<agent id>:<role>`.
 * It has no secret. The broker accepts it only when all of these are true:
 * COOR_DEV_AUTH is "insecure-local", the broker has no admin secret, and the
 * host of the request URL is a loopback name. A deployed broker has an admin
 * secret and never gets a request for a loopback host.
 */
function devCredential(token: string, env: AuthEnv, hostname: string): Credential | null {
  if (env.COOR_DEV_AUTH !== DEV_AUTH_MODE || env.COOR_ADMIN_SECRET !== undefined || !LOCAL_HOSTS.has(hostname))
    return null;
  if (!token.startsWith(DEV_PREFIX)) return null;
  const parts = token.slice(DEV_PREFIX.length).split(":");
  const agent = parts[0];
  const role = parts[1] ?? DEV_ROLE;
  if (parts.length > 2 || !isTokenAgent(agent) || !isRole(role)) return null;
  return { kind: "dev", agent, role };
}

/**
 * Find the credential of a request. The Worker checks only the form of a
 * token: the channel object has the token table and makes the decision.
 * `tokenRoute` is true for the token routes, the only ones that the admin
 * secret can use. The token text never goes into an answer or a log line,
 * and only its hash goes to the channel object.
 */
export async function readCredential(
  request: Request,
  env: AuthEnv,
  hostname: string,
  tokenRoute: boolean,
): Promise<Result<Credential>> {
  const header = request.headers.get("Authorization");
  if (header === null || !header.startsWith("Bearer ")) {
    return refuse(401, "unauthorized", "the request has no Bearer token");
  }
  const token = header.slice("Bearer ".length);
  const match = TOKEN_RE.exec(token);
  if (match !== null && match[1] !== undefined) {
    // The seal key goes only to the channel object. It opens the GitHub grant of a console session (#154).
    return {
      ok: true,
      value: { kind: "token", id: match[1], hash: await hashToken(token), seal: await sealKey(token) },
    };
  }
  const dev = devCredential(token, env, hostname);
  if (dev !== null) return { ok: true, value: dev };
  if (tokenRoute && (await isAdminSecret(token, env.COOR_ADMIN_SECRET))) {
    return { ok: true, value: { kind: "secret" } };
  }
  return refuse(401, "unauthorized", "bad token");
}
