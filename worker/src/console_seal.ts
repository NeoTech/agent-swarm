// Seal of the GitHub grant of a console session with AES-GCM and a key from the console token (Web Crypto API, NIST SP 800-38D); NeoTech/agent-swarm#154.

import { record } from "./github_login.js";

/**
 * The broker keeps the GitHub OAuth token of a console session only in a
 * sealed form. The key comes from the console token, and the broker never
 * stores that token. Thus the stored seal is of no use without the console
 * credential: the broker can open it only while the console makes a request.
 */
const SEAL_PREFIX = "coor-console-seal-v1:";
const SEAL_RE = /^v1\.([A-Za-z0-9_-]{16})\.([A-Za-z0-9_-]{40,8192})$/;
export const SEAL_KEY_RE = /^[0-9a-f]{64}$/;

function hex(bytes: Uint8Array): string {
  let out = "";
  for (const byte of bytes) out += byte.toString(16).padStart(2, "0");
  return out;
}

function fromHex(text: string): Uint8Array {
  const out = new Uint8Array(text.length / 2);
  for (let i = 0; i < out.length; i++) out[i] = parseInt(text.slice(i * 2, i * 2 + 2), 16);
  return out;
}

function b64(bytes: Uint8Array): string {
  let binary = "";
  for (const byte of bytes) binary += String.fromCharCode(byte);
  return btoa(binary).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
}

function fromB64(text: string): Uint8Array {
  const binary = atob(text.replaceAll("-", "+").replaceAll("_", "/"));
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) out[i] = binary.charCodeAt(i);
  return out;
}

/** The seal key of a token, in hex. It is not the token hash: the prefix separates the two digests. */
export async function sealKey(token: string): Promise<string> {
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(SEAL_PREFIX + token));
  return hex(new Uint8Array(digest));
}

async function aesKey(keyHex: string): Promise<CryptoKey> {
  return crypto.subtle.importKey("raw", fromHex(keyHex), "AES-GCM", false, ["encrypt", "decrypt"]);
}

/**
 * Import the key now and seal later. The renewal does this before it asks
 * GitHub, so that little time passes between the answer and the save (#381).
 */
export async function sealer(keyHex: string, tokenId: string): Promise<(secret: string) => Promise<string>> {
  const key = await aesKey(keyHex);
  return async (secret) => {
    const iv = crypto.getRandomValues(new Uint8Array(12));
    const data = await crypto.subtle.encrypt(
      { name: "AES-GCM", iv, additionalData: new TextEncoder().encode(tokenId) },
      key,
      new TextEncoder().encode(secret),
    );
    return `v1.${b64(iv)}.${b64(new Uint8Array(data))}`;
  };
}

/** Seal `secret` for the token `tokenId`. The token id is the additional data, so a seal fits one session only. */
export async function seal(secret: string, keyHex: string, tokenId: string): Promise<string> {
  return (await sealer(keyHex, tokenId))(secret);
}

/** Open a seal, or give null for a bad seal, a bad key or a different token id. It never throws. */
export async function unseal(sealed: string, keyHex: string, tokenId: string): Promise<string | null> {
  const match = SEAL_RE.exec(sealed);
  if (match === null || !SEAL_KEY_RE.test(keyHex)) return null;
  try {
    const data = await crypto.subtle.decrypt(
      { name: "AES-GCM", iv: fromB64(match[1] ?? ""), additionalData: new TextEncoder().encode(tokenId) },
      await aesKey(keyHex),
      fromB64(match[2] ?? ""),
    );
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: false }).decode(data);
  } catch {
    return null;
  }
}

/** True for the form of a stored seal. */
export function isSeal(value: unknown): value is string {
  return typeof value === "string" && SEAL_RE.test(value);
}

/** The form of a GitHub user access token and of its refresh token (#381). */
export const ACCESS_TOKEN_RE = /^gh[ou]_[A-Za-z0-9_]{1,4092}$/i;
export const REFRESH_TOKEN_RE = /^ghr_[A-Za-z0-9_]{1,1020}$/;

/** What a seal holds: the access token, the refresh token if one is usable, and whether GitHub refused it. */
export interface Grant {
  access: string;
  refresh: string | null;
  refused: boolean;
}

/**
 * The plaintext of a seal (#381). With no refresh token it is the bare access
 * token, as before #381. `refused` keeps the reason of a refused renewal.
 */
export function grantText(access: string, refresh: string | null, refused = false): string {
  if (refresh !== null) return JSON.stringify({ a: access, r: refresh });
  return refused ? JSON.stringify({ a: access, x: true }) : access;
}

/** Read the plaintext of a seal, or give null for a text that is not a grant. */
export function parseGrant(text: string): Grant | null {
  if (!text.startsWith("{")) return ACCESS_TOKEN_RE.test(text) ? { access: text, refresh: null, refused: false } : null;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  const { a, r, x } = record(value);
  if (typeof a !== "string" || !ACCESS_TOKEN_RE.test(a)) return null;
  if (r !== undefined && (typeof r !== "string" || !REFRESH_TOKEN_RE.test(r))) return null;
  return { access: a, refresh: r ?? null, refused: x === true };
}
