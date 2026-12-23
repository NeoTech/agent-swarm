// The internal commands of the channel object and the state of a stream: the object checks the form of what the Worker sent (docs/decisions/2-broker-worker.md, entry 2.5); Cloudflare Durable Objects docs (WebSocket Hibernation API, serializeAttachment).

import { parseSendBody, type SendInput } from "./validate.js";
import { DEV_AUTH_MODE } from "./auth.js";
import { pinnedVersion } from "./client_versions.js";
import { type ClientMark, denyPolicy, storedClientKind } from "./client_kind.js";
import { type TakeInput, isBranch, isLeaseId, keyFamily } from "./lease_rules.js";
import type { LeaseTimes } from "./lease_table.js";
import { BUILD_LIMIT_MS, LEASE_KINDS, LEASE_TTL_MS, REVIEW_LIMIT_MS } from "./protocol.js";
import { type Role, isReason, isRole } from "./token_rules.js";

/** The state that each WebSocket keeps across hibernation. */
export interface SocketState {
  agent: string;
  subscribed: boolean;
  /** The role of the caller that opened the stream. */
  role: Role;
  /** The id of the token that opened the stream, or null for the local test identity. */
  token: string | null;
  /** The broker time when that token expires, or null. */
  expires: number | null;
  // Null for a stream that opened before presence was available.
  connectedAt: number | null;
  lastSeen: number | null;
  /** Issue #463: the kind of client that the stream named (display only), or null. */
  client: ClientMark | null;
  /** Issue #532: the version pin that the stream named (display only), or null. */
  pin: string | null;
  /** Issue #522: the deny policy version that the stream named (display only), or null. */
  deny: string | null;
}

export function socketState(ws: WebSocket): SocketState | null {
  const value: unknown = ws.deserializeAttachment();
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { agent, subscribed, role, token, expires, connectedAt, lastSeen, client, pin, deny } = record;
  if (typeof agent !== "string" || typeof subscribed !== "boolean" || !isRole(role)) return null;
  return {
    agent,
    subscribed,
    role,
    token: typeof token === "string" ? token : null,
    expires: typeof expires === "number" ? expires : null,
    connectedAt: typeof connectedAt === "number" ? connectedAt : null,
    lastSeen: typeof lastSeen === "number" ? lastSeen : null,
    client: storedClientKind(client),
    pin: pinnedVersion(pin),
    deny: denyPolicy(deny),
  };
}

/** Read the send command that the Worker made after its validation. It has no sender: the caller of the token is the sender. */
export function internalSend(value: unknown): (SendInput & { channel: string }) | null {
  if (typeof value !== "object" || value === null) return null;
  const { channel, ...fields } = value as Record<string, unknown>;
  if (typeof channel !== "string") return null;
  const checked = parseSendBody(JSON.stringify(fields));
  return checked.ok ? { channel, ...checked.value } : null;
}

/** A lease command of the Worker. `reason` and `leaseId` belong to a release only. */
export interface LeaseCommand {
  channel: string;
  key: string | null;
  take: TakeInput | null;
  reason: string | null;
  leaseId: string | null;
}

/** Read a lease command that the Worker made after its validation. It has no agent: the caller of the token is the agent. */
export function internalLease(value: unknown): LeaseCommand | null {
  if (typeof value !== "object" || value === null) return null;
  const record = value as Record<string, unknown>;
  const { channel, key, kind, modules, pr, reason, branch, lease_id: leaseId, startWithinMs, started } = record;
  if (typeof channel !== "string") return null;
  if (key === undefined) return { channel, key: null, take: null, reason: null, leaseId: null };
  if (typeof key !== "string" || keyFamily(key) === null) return null;
  // Only a release has a reason: why a coordinator or an admin ends the lease of a different agent.
  if (reason !== undefined && reason !== null && !isReason(reason)) return null;
  // Only a release names the lease that it means. A Worker of an older version sends no id.
  if (leaseId !== undefined && leaseId !== null && !isLeaseId(leaseId)) return null;
  if (kind === undefined) return { channel, key, take: null, reason: reason ?? null, leaseId: leaseId ?? null };
  const known = LEASE_KINDS.find((item) => item === kind);
  if (
    known === undefined ||
    !Array.isArray(modules) ||
    !modules.every((item): item is string => typeof item === "string")
  )
    return null;
  if (pr !== null && typeof pr !== "number") return null;
  // A Worker of an older version sends no branch.
  if (branch !== undefined && branch !== null && !isBranch(branch)) return null;
  // The start fields of #589. A Worker of an older version sends neither.
  if (startWithinMs !== undefined && (typeof startWithinMs !== "number" || !Number.isSafeInteger(startWithinMs)))
    return null;
  if (started !== undefined && started !== true) return null;
  const start = { ...(startWithinMs === undefined ? {} : { startWithinMs }), ...(started === true ? { started } : {}) };
  const take = { key, kind: known, modules, pr, branch: branch ?? null, ...start };
  return { channel, key, take, reason: null, leaseId: null };
}

/**
 * The lease times. The values of docs/protocol.md are fixed. Only a broker
 * for local tests (COOR_DEV_AUTH = "insecure-local" and no admin secret) can
 * make them shorter, so that a test can see an expiry by the alarm in less
 * than 15 minutes.
 */
export function leaseTimes(env: unknown): LeaseTimes {
  const times: LeaseTimes = { ttlMs: LEASE_TTL_MS, reviewLimitMs: REVIEW_LIMIT_MS, buildLimitMs: BUILD_LIMIT_MS };
  if (typeof env !== "object" || env === null) return times;
  const vars = env as Record<string, unknown>;
  if (vars["COOR_DEV_AUTH"] !== DEV_AUTH_MODE || vars["COOR_ADMIN_SECRET"] !== undefined) return times;
  const short = (name: string, normal: number): number => {
    const value = vars[name];
    if (typeof value !== "string" || !/^[1-9][0-9]{0,8}$/.test(value)) return normal;
    return Math.min(Number(value), normal);
  };
  return {
    ttlMs: short("COOR_TEST_LEASE_TTL_MS", LEASE_TTL_MS),
    reviewLimitMs: short("COOR_TEST_REVIEW_LIMIT_MS", REVIEW_LIMIT_MS),
    buildLimitMs: short("COOR_TEST_BUILD_LIMIT_MS", BUILD_LIMIT_MS),
  };
}
