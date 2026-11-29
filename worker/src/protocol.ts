// Wire constants of docs/protocol.md (message envelope v1, limits, errors); design from NeoTech/agent-swarm#11 (Research 4/7).

export const PROTOCOL_VERSION = 1;

/** The fields of a message envelope, in the order of docs/protocol.md. */
export const ENVELOPE_FIELDS = ["v", "seq", "ts", "channel", "from", "to", "kind", "body"] as const;

export const MESSAGE_KINDS = ["msg", "lease", "event"] as const;
export type MessageKind = (typeof MESSAGE_KINDS)[number];

/** The largest message body, in bytes of UTF-8. */
export const MAX_BODY_BYTES = 8 * 1024;
/** The largest request body and the largest WebSocket frame from a client, in bytes. */
export const MAX_REQUEST_BYTES = 16 * 1024;
/** The largest and the default replay page. */
export const MAX_REPLAY_LIMIT = 500;
export const DEFAULT_REPLAY_LIMIT = 100;
/** The most kept messages that one `subscribe` sends before the live stream. */
export const MAX_STREAM_BACKLOG = 1000;
/** The log keeps a message for 14 days. */
export const RETENTION_MS = 14 * 24 * 60 * 60 * 1000;

/** One stored message of a channel log (docs/protocol.md, "Message envelope"). */
export interface Envelope {
  v: typeof PROTOCOL_VERSION;
  seq: number;
  ts: string;
  channel: string;
  from: string;
  to: string;
  kind: MessageKind;
  body: string;
  nonce?: string;
}

export interface ErrorBody {
  error: { code: string; message: string };
}

/** A refusal: the HTTP status, the code of docs/protocol.md ("Errors") and a text with no secret. */
export interface Refusal {
  status: number;
  code: string;
  message: string;
}

export type Result<T> = { ok: true; value: T } | { ok: false; refusal: Refusal };

export function refuse(status: number, code: string, message: string): { ok: false; refusal: Refusal } {
  return { ok: false, refusal: { status, code, message } };
}

/** A JSON error answer with the format of docs/protocol.md ("Errors"). */
export function errorResponse(status: number, code: string, message: string): Response {
  const body: ErrorBody = { error: { code, message } };
  return Response.json(body, { status });
}

export function refusalResponse(refusal: Refusal): Response {
  return errorResponse(refusal.status, refusal.code, refusal.message);
}
