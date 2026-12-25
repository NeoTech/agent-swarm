// Token form, roles, limits and the input rules of the token routes by docs/protocol.md (section 13); design from NeoTech/agent-swarm#6 and NeoTech/agent-swarm#19 (items 2 to 4), Bearer scheme per RFC 6750.

import { githubLogin } from "./github_login.js";
import { clientVersion } from "./client_versions.js";
import { PEM_PRIVATE_KEY_SOURCE, REGISTRATION_TOKEN_SOURCE, holdsJitConfig } from "./github_secrets.js";
import { MAX_BODY_BYTES, type Result, refuse } from "./protocol.js";
import { isAgentId, isWellFormed } from "./validate.js";

/** The agent roles inherit permissions in this order. */
const AGENT_ROLES = ["reader", "sender", "worker", "coordinator", "admin"] as const;
export const ROLES = [...AGENT_ROLES, "channel-admin", "bridge", "console", "ci-reporter"] as const;
export type Role = (typeof ROLES)[number];

/**
 * What a request does. Each action has the lowest role that can do it.
 * `identify` (the identity route) tells the caller its own role, so each role
 * has it, also `channel-admin`.
 */
export type Action =
  | "stream"
  | "console"
  | "metrics"
  | "identify"
  | "profile"
  | "presence"
  | "read"
  | "list_leases"
  | "send"
  | "notify"
  | "lease"
  | "bridge"
  | "force_release"
  | "audit"
  | "admin"
  | "recover"
  | "report_main"
  | "preflight"
  | "churn_clear";
const NEEDS: Record<Exclude<Action, "bridge">, (typeof AGENT_ROLES)[number]> = {
  stream: "reader",
  console: "admin",
  identify: "reader",
  profile: "reader",
  presence: "reader",
  read: "reader",
  list_leases: "reader",
  send: "sender",
  // A message that rings the console bell of a person (NeoTech/agent-swarm#228): a sender script cannot flood a bell.
  notify: "worker",
  lease: "worker",
  force_release: "coordinator",
  audit: "coordinator",
  admin: "admin",
  metrics: "admin",
  recover: "admin",
  // The post-merge result of a base (NeoTech/agent-swarm#190): the narrow role `ci-reporter`, or an admin.
  report_main: "admin",
  // The last `coor preflight` result of the caller (NeoTech/agent-swarm#265): each agent role, no console or service role.
  preflight: "reader",
  // Clear one item of the Churning box (NeoTech/agent-swarm#332): an admin, or a person in the console. No other agent role.
  churn_clear: "admin",
};

export function isRole(value: unknown): value is Role {
  return typeof value === "string" && (ROLES as readonly string[]).includes(value);
}

/** True if a caller with `role` can do `action`. */
export function permits(role: Role, action: Action): boolean {
  // The GitHub bridge (NeoTech/agent-swarm#202) holds `github:<login>` leases on its own route, reads the lease list and its role. Nothing else.
  if (role === "bridge") return action === "bridge" || action === "list_leases" || action === "identify";
  if (action === "bridge") return false;
  // The post-merge workflow (NeoTech/agent-swarm#190) reports the result of a base and reads its role. Nothing else:
  // a leaked token can hold merges, but it cannot read, send, take a lease or clear a hold.
  if (role === "ci-reporter") return action === "report_main" || action === "identify";
  if (role === "console")
    return [
      "console",
      "identify",
      "read",
      "list_leases",
      "send",
      "presence",
      "metrics",
      "audit",
      "churn_clear",
    ].includes(action);
  if (action === "console") return false;
  // A channel-admin reads the audit lines of its own channel (NeoTech/agent-swarm#155).
  if (role === "channel-admin")
    return action === "admin" || action === "audit" || action === "identify" || action === "presence";
  return AGENT_ROLES.indexOf(role) >= AGENT_ROLES.indexOf(NEEDS[action]);
}

/** The limits of one token (NeoTech/agent-swarm#19, item 4). */
export interface Limits {
  /** Stored messages in one minute. */
  messages_per_minute: number;
  /** The largest message body, in bytes of UTF-8. */
  body_bytes: number;
  /** Open streams at one time. */
  streams: number;
  /** Leases held at one time. The lease code of NeoTech/agent-swarm#7 reads it. */
  leases: number;
}

/** The largest value that an admin can give for each limit. */
export const LIMIT_CAPS: Limits = { messages_per_minute: 6000, body_bytes: MAX_BODY_BYTES, streams: 32, leases: 256 };
const LIMIT_KEYS = ["messages_per_minute", "body_bytes", "streams", "leases"] as const;

/** The limits of a new token when the admin gives none. */
export function defaultLimits(role: Role): Limits {
  const sends = permits(role, "send");
  // A ci-reporter has no stream (NeoTech/agent-swarm#190). Each other role keeps its old default.
  const streams = role === "ci-reporter" ? 0 : 4;
  // A bridge holds one lease for each live outside claim of the repository (NeoTech/agent-swarm#202).
  const leases = role === "bridge" ? 64 : permits(role, "force_release") ? 32 : permits(role, "lease") ? 8 : 0;
  return { messages_per_minute: sends ? 60 : 0, body_bytes: MAX_BODY_BYTES, streams, leases };
}

/** A token lives 90 days when the admin gives no time, and never more than 365 days. */
export const DEFAULT_TTL_DAYS = 90;
export const MAX_TTL_DAYS = 365;
export const DAY_MS = 24 * 60 * 60 * 1000;
/** The most tokens of one agent, and of one channel, that are not revoked and not expired. */
export const MAX_TOKENS_PER_AGENT = 8;
export const MAX_TOKENS_PER_CHANNEL = 512;
/** The shortest admin secret that the broker accepts. */
export const MIN_ADMIN_SECRET_LEN = 32;

/** `coor1.<token id>.<secret>`: 16 hex characters, then 32 random bytes in base64url. */
export const TOKEN_RE = /^coor1\.([0-9a-f]{16})\.[A-Za-z0-9_-]{43}$/;
/**
 * The same form in a longer text, to keep a token out of the log: a broker
 * token, a GitHub token, a PEM private key header and a GitHub registration
 * token (#304, condition C7).
 */
const TOKEN_IN_TEXT_RE = new RegExp(
  [
    String.raw`coor1\.[0-9a-f]{16}\.[A-Za-z0-9_-]{43}`,
    String.raw`(?:gh[opusr]_|github_pat_)[A-Za-z0-9_]{20,}`,
    PEM_PRIVATE_KEY_SOURCE,
    REGISTRATION_TOKEN_SOURCE,
  ].join("|"),
);
export const TOKEN_ID_RE = /^[0-9a-f]{16}$/;
export const HASH_RE = /^[0-9a-f]{64}$/;
/** Agent ids that are addresses or broker names. No token can have one. */
const RESERVED_AGENTS = new Set(["all", "broker"]);

/** The text placed where a token was. The CLI scrubber uses the same text. */
export const SCRUBBED_TOKEN = "<token>";

/** `text` with each part of the token form replaced by `<token>`. Each stored and printed audit line goes through this rule (NeoTech/agent-swarm#155). */
export function scrubTokens(text: string): string {
  return text.replace(new RegExp(TOKEN_IN_TEXT_RE.source, "g"), SCRUBBED_TOKEN);
}

/**
 * True if one of the texts holds the form of a token, a private key or an
 * encoded JIT config. Each client text that the broker stores goes through
 * this rule (decision 6.10; #304, condition C7).
 */
export function holdsToken(...texts: (string | null | undefined)[]): boolean {
  return texts.some((text) => typeof text === "string" && (TOKEN_IN_TEXT_RE.test(text) || holdsJitConfig(text)));
}

/** The role of a new token when the admin names none: the role with the least permission (docs/permissions.md, section 4). */
export const DEFAULT_ROLE: Role = "reader";

/** The most characters of a reason (a forced release, a token issue, a revoke). */
export const MAX_REASON_CHARS = 200;

/** True for a reason: one line of 1 to 200 characters, well-formed, no control character, not only spaces, and no text of the token form. */
export function isReason(value: unknown): value is string {
  if (typeof value !== "string" || value.length > MAX_REASON_CHARS || value.trim() === "" || !isWellFormed(value))
    return false;
  for (let i = 0; i < value.length; i++) {
    const unit = value.charCodeAt(i);
    if (unit < 0x20 || (unit >= 0x7f && unit <= 0x9f)) return false;
  }
  return !holdsToken(value);
}

const BAD_REASON = `the field "reason" must be one line of 1 to ${MAX_REASON_CHARS} characters with no token`;

export function isTokenAgent(value: unknown): value is string {
  return (
    typeof value === "string" &&
    isAgentId(value) &&
    !value.startsWith("web-console.") &&
    !value.startsWith("web-console-") &&
    !RESERVED_AGENTS.has(value)
  );
}

/** The GitHub account namespace and the optional name within it (issue #43). */
export const LOGIN_AGENT = /^gh-[1-9]\d*(?:\.|$)/;

export function isLoginAlias(value: unknown): value is string {
  return isTokenAgent(value) && value.length <= 44 && !/gh[ou]_[a-z0-9_]{20,}/i.test(value) && !holdsToken(value);
}

/** Who the Worker found at the edge. The channel object makes the caller from it. */
export type Credential = (
  | { kind: "web"; user: string; writable: boolean }
  | { kind: "token"; id: string; hash: string; seal?: string }
  | { kind: "dev"; agent: string; role: Role }
  | { kind: "secret" }
) & { client_version?: string | null };

/** Read the credential that the Worker sent to the channel object. Returns null for a bad value. */
export function decodeCredential(text: string | null): Credential | null {
  if (text === null) return null;
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return null;
  }
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { kind, id, hash, agent, role } = record;
  const metadata =
    record["client_version"] === undefined ? {} : { client_version: clientVersion(record["client_version"]) };
  if (
    kind === "web" &&
    typeof record["user"] === "string" &&
    /^[a-z0-9][a-z0-9._-]{0,31}$/.test(record["user"]) &&
    typeof record["writable"] === "boolean"
  )
    return { kind, user: record["user"], writable: record["writable"], ...metadata };
  if (kind === "secret") return { kind, ...metadata };
  if (kind === "dev" && isTokenAgent(agent) && isRole(role)) return { kind, agent, role, ...metadata };
  if (
    kind === "token" &&
    typeof id === "string" &&
    TOKEN_ID_RE.test(id) &&
    typeof hash === "string" &&
    HASH_RE.test(hash)
  ) {
    // The seal key opens the GitHub grant of a console session (#154). Only the Worker sets it.
    const seal = record["seal"];
    if (seal !== undefined && (typeof seal !== "string" || !/^[0-9a-f]{64}$/.test(seal))) return null;
    return { kind, id, hash, ...(seal === undefined ? {} : { seal }), ...metadata };
  }
  return null;
}

/** An authenticated caller. No field holds a secret. */
export interface Caller {
  /** The agent id. The broker writes it as `from`. Empty for the admin secret, which is not an agent. */
  agent: string;
  role: Role;
  /** The token id, or null for the admin secret and the local test identity. */
  token: string | null;
  /** The broker time when the token expires, or null. */
  expires: number | null;
  /** Null means no limit: the admin secret and the local test identity. */
  limits: Limits | null;
  /** The name in the token table and in a log line: who issued or revoked. */
  actor: string;
  fullDetails?: boolean;
  /** The old sender ID for an authenticated web console user, for retry lookup only. */
  legacySender?: string;
}

export interface IssueInput {
  agent: string;
  owner?: string;
  role: Role;
  ttl_days: number;
  limits: Limits;
  /** Why the admin issues the token. Only the audit line has it. */
  reason?: string;
}

/** `reason`: why the admin revokes. Only the audit line has it. */
export type RevokeInput = (
  | { token_id: string }
  | { agent: string }
  | { all: true }
  /** Each console session of one GitHub login (#154). */
  | { console_login: string }
) & { reason?: string };

function parseObject(text: string): Result<Record<string, unknown>> {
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

function wholeNumber(value: unknown, min: number, max: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= min && value <= max;
}

/** Validate the JSON text of `POST .../tokens`. It never throws. */
export function parseIssueBody(text: string): Result<IssueInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  for (const key of Object.keys(input)) {
    if (
      key !== "agent" &&
      key !== "role" &&
      key !== "ttl_days" &&
      key !== "limits" &&
      key !== "reason" &&
      key !== "owner"
    ) {
      return refuse(400, "bad_request", "the request has an unknown field");
    }
  }
  const agent = input["agent"];
  // Least privilege: a token with no named role is a reader.
  const role = input["role"] === undefined ? DEFAULT_ROLE : input["role"];
  const owner = input["owner"];
  if (owner !== undefined && !githubLogin(owner)) return refuse(400, "bad_request", "invalid owner login");
  const reason = input["reason"];
  if (reason !== undefined && !isReason(reason)) return refuse(400, "bad_request", BAD_REASON);
  if (!isTokenAgent(agent) || holdsToken(agent)) {
    return refuse(400, "bad_request", 'the field "agent" must be an agent id; "all" and "broker" are not permitted');
  }
  if (!isRole(role) || role === "console") {
    return refuse(400, "bad_request", `the field "role" must be one of: ${ROLES.join(", ")}`);
  }
  const ttl = input["ttl_days"] ?? DEFAULT_TTL_DAYS;
  if (!wholeNumber(ttl, 1, MAX_TTL_DAYS)) {
    return refuse(400, "bad_request", `the field "ttl_days" must be a whole number from 1 to ${MAX_TTL_DAYS}`);
  }
  const limits = defaultLimits(role);
  const given = input["limits"] ?? {};
  if (typeof given !== "object" || given === null || Array.isArray(given)) {
    return refuse(400, "bad_request", 'the field "limits" must be an object');
  }
  for (const [key, value] of Object.entries(given)) {
    const name = LIMIT_KEYS.find((known) => known === key);
    if (name === undefined) return refuse(400, "bad_request", 'the field "limits" has an unknown field');
    const min = name === "body_bytes" ? 1 : 0;
    if (!wholeNumber(value, min, LIMIT_CAPS[name])) {
      return refuse(
        400,
        "bad_request",
        `the limit "${name}" must be a whole number from ${min} to ${LIMIT_CAPS[name]}`,
      );
    }
    limits[name] = value;
  }
  return {
    ok: true,
    value: {
      agent,
      role,
      ttl_days: ttl,
      limits,
      ...(owner === undefined ? {} : { owner: owner.toLowerCase() }),
      ...(reason === undefined ? {} : { reason }),
    },
  };
}

/** Validate the JSON text of `POST .../tokens/revoke`: exactly one of `token_id`, `agent` and `all`, and an optional `reason`. It never throws. */
export function parseRevokeBody(text: string): Result<RevokeInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  const reason = input["reason"];
  if (reason !== undefined && !isReason(reason)) return refuse(400, "bad_request", BAD_REASON);
  const why = reason === undefined ? {} : { reason };
  const keys = Object.keys(input).filter((name) => name !== "reason");
  const key = keys[0];
  if (keys.length !== 1 || key === undefined) {
    return refuse(
      400,
      "bad_request",
      'the request must have exactly one of the fields "token_id", "agent", "console_login" and "all"',
    );
  }
  const value = input[key];
  if (key === "token_id" && typeof value === "string" && TOKEN_ID_RE.test(value))
    return { ok: true, value: { token_id: value, ...why } };
  if (key === "agent" && typeof value === "string" && isAgentId(value))
    return { ok: true, value: { agent: value, ...why } };
  if (key === "all" && value === true) return { ok: true, value: { all: true, ...why } };
  if (key === "console_login" && githubLogin(value)) return { ok: true, value: { console_login: value, ...why } };
  return refuse(
    400,
    "bad_request",
    'the request must have a good "token_id", a good "agent", a good "console_login" or "all": true',
  );
}
