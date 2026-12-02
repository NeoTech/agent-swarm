// Leak check at the edge (NeoTech/agent-swarm#154, second part): a live broker token in the body or the URL of a request is out of its holder's control, so the broker revokes it and names the place; Fetch standard (Request.clone), WHATWG URL and Encoding standards (percent-decode, UTF-8 decode), docs/protocol.md (section 13).

import { hashToken } from "./auth.js";
import { readBounded } from "./body.js";
import { MAX_REQUEST_BYTES } from "./protocol.js";
import { OBJECT_ORIGIN } from "./forward.js";
import { parseChannelName } from "./channel.js";
import { HASH_RE, TOKEN_ID_RE, TOKEN_RE } from "./token_rules.js";

/** The actor of a revoke that the leak check makes. The token list and the audit history show it. */
export const LEAK_ACTOR = "broker (leak check)";
/**
 * The most token texts in one report. A request with more texts sends more
 * reports, so no count of fake texts hides a live token. A body of 16 KiB and
 * its decoded form hold at most 496 texts of 66 characters, so a usual
 * request fits in one report, and its sender is checked before any revoke.
 */
export const MAX_SEEN = 512;
/** The internal path of the channel object. Only the Worker can call it. */
export const SEEN_PATH = "/tokens/seen";

/** One token text that a request held: its id and its hash. The text itself never leaves this module. */
export interface SeenToken {
  id: string;
  hash: string;
}

/** The token texts of one part of a request. */
export interface SeenPart {
  /** Where the tokens were, for example `the body of POST /messages`. It holds no client text. */
  place: string;
  found: SeenToken[];
}

/** What the Worker sends to the channel object. */
export interface SeenReport {
  channel: string;
  /** The hash of the Bearer token of the request, so that the object can name the sender. */
  sender: SeenToken | null;
  /** One entry for each part of the request with a token text: the URL, the body or both. */
  parts: SeenPart[];
}

/** The only place texts: the part of the request, the method and a route word. */
const PLACE_RE = /^the (URL|body) of [A-Z]{3,7} (\/[a-z]{1,16}|a channel route)$/;

function seenToken(value: unknown): SeenToken | null {
  if (typeof value !== "object" || value === null) return null;
  const { id, hash } = value as Record<string, unknown>;
  return typeof id === "string" && TOKEN_ID_RE.test(id) && typeof hash === "string" && HASH_RE.test(hash)
    ? { id, hash }
    : null;
}

function seenPart(value: unknown): SeenPart | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const { place, found } = value as Record<string, unknown>;
  if (typeof place !== "string" || !PLACE_RE.test(place)) return null;
  if (!Array.isArray(found) || found.length === 0) return null;
  const tokens = found.map(seenToken);
  return tokens.every((token) => token !== null) ? { place, found: tokens } : null;
}

/** Read the report of the Worker again in the channel object. Returns null for a bad value. */
export function parseSeenReport(value: unknown): SeenReport | null {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return null;
  const { channel, sender, parts } = value as Record<string, unknown>;
  if (typeof channel !== "string" || !parseChannelName(channel).ok) return null;
  const from = sender === null ? null : seenToken(sender);
  if (sender !== null && from === null) return null;
  if (!Array.isArray(parts) || parts.length === 0 || parts.length > 2) return null;
  const checked = parts.map(seenPart);
  if (!checked.every((part) => part !== null)) return null;
  if (checked.reduce((sum, part) => sum + part.found.length, 0) > MAX_SEEN) return null;
  return { channel, sender: from, parts: checked };
}

const TOKEN_IN_TEXT = /coor1\.[0-9a-f]{16}\.[A-Za-z0-9_-]{43}/g;

/** Each distinct text of the broker token form in `texts`. There is no cap: the text length bounds the count. */
export function tokenTexts(...texts: string[]): string[] {
  const out = new Set<string>();
  for (const text of texts) for (const match of text.matchAll(TOKEN_IN_TEXT)) out.add(match[0]);
  return [...out];
}

/** The text and, if it has a JSON escape, its parsed form again: an escape such as `\u0063oor1` cannot hide a token. */
export function bodyForms(text: string): string[] {
  if (!text.includes("\\u")) return [text];
  try {
    return [text, JSON.stringify(JSON.parse(text))];
  } catch {
    return [text];
  }
}

/** UTF-8 decode as URLSearchParams does: a bad byte becomes U+FFFD and does not stop the decode of its neighbours. */
const URL_DECODER = new TextDecoder("utf-8", { fatal: false, ignoreBOM: true });

/**
 * The URL path and query, also percent-decoded as the routes decode it
 * (WHATWG URL, `application/x-www-form-urlencoded` parser). Each run of
 * escapes is decoded byte by byte, so a bad byte such as `%ff` next to an
 * encoded token character does not hide the token.
 */
export function urlForms(url: URL): string[] {
  const raw = `${url.pathname}${url.search}`;
  const decoded = raw
    .replaceAll("+", " ")
    .replace(/(?:%[0-9A-Fa-f]{2})+/g, (run) =>
      URL_DECODER.decode(Uint8Array.from(run.slice(1).split("%"), (pair) => parseInt(pair, 16))),
    );
  return [raw, decoded];
}

/**
 * The body of a request as text, read from a copy, or "" when it has none or
 * is longer than 16 KiB. This read is before authentication, so it never
 * holds more: the only longer body (a backup restore, admin only) is checked
 * by `checkBodyLeaks` after authentication, from the text that its route reads.
 */
async function bodyText(request: Request): Promise<string> {
  if (request.body === null || request.method === "GET" || request.method === "HEAD") return "";
  const bytes = await readBounded(request.clone(), MAX_REQUEST_BYTES);
  return bytes.ok ? new TextDecoder("utf-8").decode(bytes.value) : "";
}

/** The route name for the place text: a fixed word of the path, never a client value. */
function routeName(resource: string): string {
  return /^[a-z]{1,16}$/.test(resource) ? `/${resource}` : "a channel route";
}

/** The method for the place text: a known method, else `OTHER`. */
function methodName(method: string): string {
  return /^(GET|HEAD|POST|PUT|PATCH|DELETE|OPTIONS)$/.test(method) ? method : "OTHER";
}

async function seen(token: string): Promise<SeenToken | null> {
  const match = TOKEN_RE.exec(token);
  return match?.[1] === undefined ? null : { id: match[1], hash: await hashToken(token) };
}

/** Split the parts into reports of at most `MAX_SEEN` tokens. The first report holds the first part in full when it fits. Exported for its tests. */
export function reports(channel: string, sender: SeenToken | null, parts: SeenPart[]): SeenReport[] {
  const out: SeenReport[] = [];
  let current: SeenPart[] = [];
  let size = 0;
  for (const part of parts) {
    for (let at = 0; at < part.found.length;) {
      if (size === MAX_SEEN) {
        out.push({ channel, sender, parts: current });
        current = [];
        size = 0;
      }
      const slice = part.found.slice(at, at + MAX_SEEN - size);
      current.push({ place: part.place, found: slice });
      size += slice.length;
      at += slice.length;
    }
  }
  if (current.length > 0) out.push({ channel, sender, parts: current });
  return out;
}

/** Send the token texts of the request parts to the channel object. One report holds each part, so the sender check sees the state before any revoke. */
async function report(
  request: Request,
  stub: DurableObjectStub,
  channel: string,
  resource: string,
  where: [string, string[]][],
): Promise<void> {
  const parts: SeenPart[] = [];
  for (const [part, texts] of where) {
    const found = (await Promise.all(tokenTexts(...texts).map(seen))).filter((token) => token !== null);
    if (found.length > 0)
      parts.push({ place: `${part} of ${methodName(request.method)} ${routeName(resource)}`, found });
  }
  if (parts.length === 0) return;
  const header = request.headers.get("Authorization") ?? "";
  const sender = header.startsWith("Bearer ") ? await seen(header.slice("Bearer ".length)) : null;
  for (const body of reports(channel, sender, parts)) {
    // No credential header: the hash of each found token proves that the request held it, and the object admits nobody on this path.
    const answer = await stub.fetch(`${OBJECT_ORIGIN}${SEEN_PATH}`, {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(body),
    });
    if (!answer.ok) console.error("coor: the leak check got HTTP", answer.status);
  }
}

/**
 * Find the broker tokens in the body and the URL of a channel request and
 * send them to the channel object, which revokes each live one. It runs
 * before the route, so it covers each route, also one that refuses the
 * request. The Authorization header and the refresh header carry a token
 * on purpose and are not read. It never throws: a failure is logged by name.
 */
export async function checkLeaks(
  request: Request,
  url: URL,
  stub: DurableObjectStub,
  channel: string,
  resource: string,
): Promise<void> {
  try {
    await report(request, stub, channel, resource, [
      ["the URL", urlForms(url)],
      ["the body", bodyForms(await bodyText(request))],
    ]);
  } catch (error) {
    // Fail open for the revoke only: the route still refuses a text with a token form.
    console.error("coor: the leak check failed:", error instanceof Error ? error.name : "unknown error");
  }
}

/**
 * The leak check of a body over 16 KiB (a backup restore), after the caller
 * is authenticated, from the text that the route read. It never throws.
 */
export async function checkBodyLeaks(
  request: Request,
  stub: DurableObjectStub,
  channel: string,
  resource: string,
  text: string,
): Promise<void> {
  try {
    await report(request, stub, channel, resource, [["the body", bodyForms(text)]]);
  } catch (error) {
    console.error("coor: the leak check failed:", error instanceof Error ? error.name : "unknown error");
  }
}
