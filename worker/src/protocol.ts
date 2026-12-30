// Wire constants of docs/protocol.md (message envelope v1, limits, errors); design from NeoTech/agent-swarm#11 (Research 4/7).

export const PROTOCOL_VERSION = 1;

/** The fields of a message envelope, in the order of docs/protocol.md. */
export const ENVELOPE_FIELDS = ["v", "seq", "ts", "channel", "from", "to", "kind", "body"] as const;

export const MESSAGE_KINDS = ["msg", "lease", "event", "command", "ack"] as const;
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

/** A lease with no heartbeat for this time expires (docs/protocol.md, section 8). */
export const LEASE_TTL_MS = 15 * 60 * 1000;
/** The hard limit of the review lock (docs/protocol.md, section 9). */
export const REVIEW_LIMIT_MS = 90 * 60 * 1000;
/** The hard age limit of a build slot lease `file:build/<host>/<n>`: heartbeats stop renewing it after this time (docs/protocol.md, section 30; NeoTech/agent-swarm#409). */
export const BUILD_LIMIT_MS = 3 * 60 * 60 * 1000;
/** The most module paths on one lease. */
export const MAX_MODULES = 32;
/** The most characters of a module path or of the path in a `file:` key. */
export const MAX_PATH_CHARS = 256;
/** The most live leases of one channel. */
export const MAX_LEASES = 1000;
/** The most candidates of one dispatcher request (docs/protocol.md, section 14). */
export const MAX_CANDIDATES = 50;
/** The largest lane limit and the largest `used` count of a dispatcher request. */
export const MAX_LANE_COUNT = 1000;

/** `coordinator` is only the kind of the key `coordinator:main` (NeoTech/agent-swarm#192). */
export const LEASE_KINDS = ["work", "review", "research", "file", "fixup", "coordinator"] as const;
export type LeaseKind = (typeof LEASE_KINDS)[number];
export type LeaseOp = "take" | "release" | "expire";

/** The sender of a message that no agent caused (an expiry, a warning). No token can have this agent id. */
export const BROKER_AGENT = "broker";
/** The event name of the module overlap warning. */
export const OVERLAP_EVENT = "lease_overlap";

/** The lease object of docs/protocol.md (section 7): in answers, and as `lease` in a `lease` message. */
export interface LeaseInfo {
  op: LeaseOp;
  key: string;
  kind: LeaseKind;
  holder: string;
  lease_id: string;
  modules: string[];
  /** The pull request of the review lock, or the linked pull request of an issue or file lease. */
  pr?: number;
  /** The linked branch of an issue lease (NeoTech/agent-swarm#188). */
  branch?: string;
  /** Only on a lease that the dispatcher gave (docs/protocol.md, section 14). */
  lane?: string;
  expires_at: string;
  /** Only on a release with a reason: the holder's own reason, or the reason of a forced release (issue #264). */
  reason?: string;
  taken_at?: string;
  hard_limit?: string | null;
  /** Only on a `file:pr/<N>` take that its holder has not confirmed: it ends at this time (#589). */
  start_limit?: string;
  overlap: string[];
}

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
  /** The version of the shape of this kind, or of this event for kind `event` (schema/kinds.json, #516). The broker sets it. */
  kind_v: number;
  /** Current display metadata. It grants no access and is not part of the stored identity. */
  from_display_name?: string;
  to_display_name?: string;
  operator?: { github_id: number; login: string };
  nonce?: string;
  human?: boolean;
  /** An agent asks the console bell to count this text message (section 23). It grants no authority. */
  notify?: true;
  reply_to?: number;
  lease?: LeaseInfo;
  event?: string;
  command?: { cmd: string; args: string[] };
  /** Only on an `update` command: the verified role of the sender, written by the broker (#274). */
  authority?: Authority;
  /** Only on a `FREEZE` or `UNFREEZE` of a sender that can send one, written by the broker (#523). */
  may_freeze?: true;
}

/** The sender role that the broker stamps on an update order (NeoTech/agent-swarm#274). */
export type Authority = "admin" | "maintainer";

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
