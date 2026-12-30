// Input validation for send, replay and stream frames by docs/protocol.md (sections 3 to 6, 10); JSON per RFC 8259, UTF-8 per RFC 3629.

import {
  DEFAULT_REPLAY_LIMIT,
  MAX_BODY_BYTES,
  MAX_REPLAY_LIMIT,
  MAX_REQUEST_BYTES,
  type Result,
  refuse,
} from "./protocol.js";

const AGENT_ID_RE = /^[a-z0-9][a-z0-9._-]{0,63}$/;
const TO_RE = /^(all|group:[a-z][a-z0-9-]{0,31}|[a-z0-9][a-z0-9._-]{0,63})$/;
const NONCE_RE = /^[A-Za-z0-9_-]{8,64}$/;
const SEQ_RE = /^(0|[1-9][0-9]{0,15})$/;

/** The fields that only the broker sets. A client value for one of them is refused. */
const BROKER_FIELDS = new Set([
  "v",
  "seq",
  "ts",
  "channel",
  "from",
  "lease",
  "event",
  "operator",
  "kind_v",
  "may_freeze",
]);
const CLIENT_FIELDS = new Set(["to", "kind", "body", "nonce", "command", "human", "notify", "reply_to"]);

/** A validated send request of a client. */
export interface SendInput {
  to: string;
  body: string;
  nonce: string;
  kind?: "command" | "ack";
  command?: { cmd: string; args: string[] };
  human?: boolean;
  /** Ask the console bell to count this text message (NeoTech/agent-swarm#228). Only `true` is kept. */
  notify?: true;
  reply_to?: number;
}

export interface ReplayQuery {
  after: number;
  limit: number;
}

export type ClientFrame = { op: "subscribe"; after: number } | { op: "heartbeat" };

export function isAgentId(value: string): boolean {
  return value !== "all" && AGENT_ID_RE.test(value);
}

/** Read compatibility for stored messages and backups from older brokers. */
export function isSenderId(value: string): boolean {
  return isAgentId(value) || /^web-console:[a-z0-9][a-z0-9._-]{0,31}$/.test(value);
}

/** True if the string has no lone surrogate, so that it has a UTF-8 form. */
export function isWellFormed(text: string): boolean {
  for (let i = 0; i < text.length; i++) {
    const unit = text.charCodeAt(i);
    if (unit >= 0xd800 && unit <= 0xdbff) {
      const next = i + 1 < text.length ? text.charCodeAt(i + 1) : 0;
      if (next < 0xdc00 || next > 0xdfff) return false;
      i++;
    } else if (unit >= 0xdc00 && unit <= 0xdfff) {
      return false;
    }
  }
  return true;
}

/** Decode request bytes as strict UTF-8. Returns null for bad UTF-8. */
export function decodeUtf8(bytes: Uint8Array): string | null {
  try {
    return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
  } catch {
    return null;
  }
}

/** Parse JSON text that must be one object. It never throws. */
export function parseObject(text: string): Result<Record<string, unknown>> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    return refuse(400, "bad_request", "the request body is not valid JSON");
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return refuse(400, "bad_request", "the request body must be one JSON object");
  }
  return { ok: true, value: parsed as Record<string, unknown> };
}

/** Validate the JSON text of `POST .../messages`. It never throws. */
export function parseSendBody(text: string): Result<SendInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  for (const key of Object.keys(input)) {
    if (BROKER_FIELDS.has(key)) {
      return refuse(400, "bad_request", `the field "${key}" is set by the broker only`);
    }
    if (!CLIENT_FIELDS.has(key)) {
      return refuse(400, "bad_request", "the request has an unknown field");
    }
  }
  const kind = input["kind"] ?? "msg";
  if (kind !== "msg" && kind !== "command" && kind !== "ack") {
    return refuse(400, "bad_request", 'a client can send only kind "msg", "command" or "ack"');
  }
  const to = input["to"] ?? "all";
  if (typeof to !== "string" || (!TO_RE.test(to) && !/^web-console:[a-z0-9][a-z0-9._-]{0,31}$/.test(to))) {
    return refuse(400, "bad_request", 'the field "to" must be "all", "group:<name>" or an agent id');
  }
  const body = input["body"];
  if (typeof body !== "string") {
    return refuse(400, "bad_request", 'the field "body" must be a string');
  }
  if (body.length > MAX_BODY_BYTES) {
    return refuse(413, "too_large", `the message body is longer than ${MAX_BODY_BYTES} bytes`);
  }
  if (!isWellFormed(body)) {
    return refuse(400, "bad_request", "the message body is not valid UTF-8");
  }
  if (body.includes("\u0000")) {
    return refuse(400, "bad_request", "the message body has a NUL character");
  }
  if (new TextEncoder().encode(body).length > MAX_BODY_BYTES) {
    return refuse(413, "too_large", `the message body is longer than ${MAX_BODY_BYTES} bytes`);
  }
  // The nonce is required (docs/protocol.md, section 6): a send without it
  // could give a second message after a retry.
  const nonce = input["nonce"];
  if (typeof nonce !== "string" || !NONCE_RE.test(nonce)) {
    return refuse(400, "bad_request", 'the field "nonce" is required: 8 to 64 characters of A-Z a-z 0-9 _ -');
  }
  const command = input["command"];
  if (kind === "command") {
    if (!isCommand(command) || body.trim() === "")
      return refuse(400, "bad_request", "a command needs a name, string arguments and plain body text");
  } else if (command !== undefined) return refuse(400, "bad_request", "only a command can have command data");
  const reply = input["reply_to"];
  if (
    (reply !== undefined && (typeof reply !== "number" || !Number.isSafeInteger(reply) || reply < 1)) ||
    (kind === "ack" && reply === undefined)
  )
    return refuse(400, "bad_request", "reply_to must be a positive safe integer; ack requires it");
  if (input["human"] !== undefined && (typeof input["human"] !== "boolean" || kind !== "msg"))
    return refuse(400, "bad_request", "human must be a boolean on a msg");
  if (input["notify"] !== undefined && (typeof input["notify"] !== "boolean" || kind !== "msg"))
    return refuse(400, "bad_request", "notify must be a boolean on a msg");
  return {
    ok: true,
    value: {
      to,
      body,
      nonce,
      ...(kind === "command" && isCommand(command) ? { kind, command } : {}),
      ...(kind === "ack" ? { kind } : {}),
      ...(typeof reply === "number" ? { reply_to: reply } : {}),
      ...(input["human"] === undefined ? {} : { human: input["human"] }),
      // `notify: false` is the same as no field, so the log never keeps it.
      ...(input["notify"] === true ? { notify: true as const } : {}),
    },
  };
}

/** A fleet defines command semantics. The broker bounds the structured data only. */
export function isCommand(value: unknown): value is { cmd: string; args: string[] } {
  if (typeof value !== "object" || value === null || Array.isArray(value)) return false;
  const record = value as Record<string, unknown>;
  const { cmd, args } = record;
  return (
    Object.keys(record).length === 2 &&
    typeof cmd === "string" &&
    /^[a-z][a-z0-9_-]{0,63}$/.test(cmd) &&
    Array.isArray(args) &&
    args.length <= 32 &&
    args.every(
      (arg: unknown) =>
        typeof arg === "string" &&
        isWellFormed(arg) &&
        !arg.includes("\u0000") &&
        new TextEncoder().encode(arg).length <= 256,
    )
  );
}

function parseSeq(text: string): number | null {
  if (!SEQ_RE.test(text)) return null;
  const value = Number(text);
  return Number.isSafeInteger(value) ? value : null;
}

/** Validate the query of `GET .../messages`. An unknown parameter is refused, so a token can never be in a URL. */
export function parseReplayQuery(params: URLSearchParams): Result<ReplayQuery> {
  let after = 0;
  let limit = DEFAULT_REPLAY_LIMIT;
  const seen = new Set<string>();
  for (const [key, value] of params) {
    if (seen.has(key)) return refuse(400, "bad_request", "a query parameter is given two times");
    seen.add(key);
    const number = parseSeq(value);
    if (key === "after") {
      if (number === null) return refuse(400, "bad_request", '"after" must be a whole number, 0 or more');
      after = number;
    } else if (key === "limit") {
      if (number === null || number < 1 || number > MAX_REPLAY_LIMIT) {
        return refuse(400, "bad_request", `"limit" must be a whole number from 1 to ${MAX_REPLAY_LIMIT}`);
      }
      limit = number;
    } else {
      return refuse(400, "bad_request", "unknown query parameter");
    }
  }
  return { ok: true, value: { after, limit } };
}

/** Validate one WebSocket frame of a client. It never throws. */
export function parseClientFrame(frame: string | ArrayBuffer): Result<ClientFrame> {
  if (typeof frame !== "string") {
    return refuse(400, "bad_request", "a frame must be JSON text, not binary");
  }
  // The limit is in bytes of UTF-8. A string has never more UTF-16 units
  // than bytes, so the first test refuses a huge frame without an encode.
  if (frame.length > MAX_REQUEST_BYTES || new TextEncoder().encode(frame).length > MAX_REQUEST_BYTES) {
    return refuse(413, "too_large", `a frame is longer than ${MAX_REQUEST_BYTES} bytes`);
  }
  const object = parseObject(frame);
  if (!object.ok) return object;
  const input = object.value;
  const keys = Object.keys(input);
  if (input["op"] === "heartbeat" && keys.length === 1) {
    return { ok: true, value: { op: "heartbeat" } };
  }
  if (input["op"] === "subscribe" && keys.every((key) => key === "op" || key === "after")) {
    const after = input["after"] ?? 0;
    if (typeof after !== "number" || !Number.isSafeInteger(after) || after < 0) {
      return refuse(400, "bad_request", '"after" must be a whole number, 0 or more');
    }
    return { ok: true, value: { op: "subscribe", after } };
  }
  return refuse(400, "bad_request", 'a frame must be {"op":"subscribe","after":<seq>} or {"op":"heartbeat"}');
}
