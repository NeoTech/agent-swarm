// Lease input rules: keys, kinds, module paths and the overlap test of docs/protocol.md (sections 7 and 9); design from NeoTech/agent-swarm#11 (Research 4/7).

import { pathForm } from "./file_key.js";
import { LEASE_KINDS, type LeaseKind, MAX_MODULES, MAX_PATH_CHARS, type Result, refuse } from "./protocol.js";
import { MAX_REASON_CHARS, isReason } from "./token_rules.js";
import { isWellFormed, parseObject } from "./validate.js";

const ISSUE_KEY_RE = /^issue:([1-9][0-9]{0,9})$/;
const FILE_PR_KEY_RE = /^file:pr\/([1-9][0-9]{0,9})$/;
const FILE_PREFIX = "file:";
/**
 * The one coordinator key of a channel (NeoTech/agent-swarm#192). The hold and typed commands are channel-wide,
 * so one channel-wide key gives them. No other `coordinator:` key exists: a client cannot pick a free one.
 */
export const COORDINATOR_KEY = "coordinator:main";
/** The largest pull request number: 10 digits, as an issue number. */
const MAX_PR = 9_999_999_999;
const TAKE_FIELDS = new Set(["key", "kind", "modules", "pr", "branch", "start_within_s", "started"]);
/** The start limit of a PR take (NeoTech/agent-swarm#589): 1 minute to 1 hour. */
export const MIN_START_S = 60;
export const MAX_START_S = 3600;

export type KeyFamily = "issue" | "review" | "file" | "coordinator";

/** True for a base branch name of the queue: one form, no `..` and no `//`. */
export function isBranch(value: unknown): value is string {
  return (
    typeof value === "string" &&
    /^[A-Za-z0-9][A-Za-z0-9._/-]{0,199}$/.test(value) &&
    !value.includes("..") &&
    !value.includes("//")
  );
}

/** A validated take request of a client. */
export interface TakeInput {
  key: string;
  kind: LeaseKind;
  /** Sorted, with no repeat. Only an `issue:` lease has modules. */
  modules: string[];
  /** The review lock: its pull request (necessary). An issue or file lease: the linked pull request, or null. */
  pr: number | null;
  /** Only an issue lease has a linked branch (NeoTech/agent-swarm#188), or null. */
  branch: string | null;
  /** A new `file:pr/<N>` lease ends after this many milliseconds unless its holder confirms the start (#589), or null. */
  startWithinMs?: number | null;
  /** True: the holder confirms the start of its `file:pr/<N>` lease (#589). */
  started?: boolean;
}

/** Validate the start fields of #589: only on a `file:pr/<N>` key, and not both. */
function parseStart(
  input: Record<string, unknown>,
  key: string,
): Result<{ startWithinMs: number | null; started: boolean }> {
  const within = input["start_within_s"];
  const started = input["started"];
  if (within === undefined && started === undefined)
    return { ok: true, value: { startWithinMs: null, started: false } };
  if (filePrNumber(key) === null)
    return refuse(400, "bad_request", 'only a "file:pr/<N>" lease has "start_within_s" and "started"');
  if (within !== undefined && started !== undefined)
    return refuse(400, "bad_request", 'a take has "start_within_s" or "started", not both');
  if (started !== undefined && started !== true) return refuse(400, "bad_request", 'the field "started" must be true');
  if (
    within !== undefined &&
    (typeof within !== "number" || !Number.isSafeInteger(within) || within < MIN_START_S || within > MAX_START_S)
  )
    return refuse(
      400,
      "bad_request",
      `the field "start_within_s" must be a whole number from ${MIN_START_S} to ${MAX_START_S}`,
    );
  return {
    ok: true,
    value: { startWithinMs: typeof within === "number" ? within * 1000 : null, started: started === true },
  };
}

/** True for a pull request number of the protocol: a whole number from 1 to 10 digits. */
export function isPrNumber(value: unknown): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 1 && value <= MAX_PR;
}

/**
 * True for a path relative to the repository root in its one normal form:
 * parts divided by `/`, no empty part, no `.` or `..` part, no `\`, no
 * control character. One form for each path means that two keys or two
 * modules cannot name the same file with different text.
 */
export function isRepoPath(path: string): boolean {
  if (path.length === 0 || path.length > MAX_PATH_CHARS || !isWellFormed(path)) return false;
  for (let i = 0; i < path.length; i++) {
    const unit = path.charCodeAt(i);
    if (unit < 0x20 || (unit >= 0x7f && unit <= 0x9f) || unit === 0x5c) return false;
  }
  return path.split("/").every((part) => part !== "" && part !== "." && part !== "..");
}

/** The family of a lease key, or null for a bad key. */
export function keyFamily(key: string): KeyFamily | null {
  if (key === "review") return "review";
  if (ISSUE_KEY_RE.test(key)) return "issue";
  if (key.startsWith(FILE_PREFIX) && isRepoPath(key.slice(FILE_PREFIX.length))) return "file";
  if (key === COORDINATOR_KEY) return "coordinator";
  return null;
}

/** The pull request number of a `file:pr/<N>` lease key, or null. */
export function filePrNumber(key: string): number | null {
  const match = FILE_PR_KEY_RE.exec(key);
  return match === null ? null : Number(match[1]);
}

/** The issue number of an `issue:<N>` lease key, or null. */
export function issueNumber(key: string): number | null {
  const match = ISSUE_KEY_RE.exec(key);
  return match === null ? null : Number(match[1]);
}

/** True if one path is the other, or a folder that holds the other. `crates/post` does not overlap `crates/postfix`. */
export function pathsOverlap(a: string, b: string): boolean {
  if (a === b) return true;
  const [short, long] = a.length < b.length ? [a, b] : [b, a];
  return long.startsWith(`${short}/`);
}

/** The paths of `mine` that overlap a path of `theirs`, compared in one text form (file_key.ts). */
export function overlappingModules(mine: readonly string[], theirs: readonly string[]): string[] {
  const forms = theirs.map(pathForm);
  return mine.filter((path) => forms.some((other) => pathsOverlap(pathForm(path), other)));
}

function parseModules(value: unknown): Result<string[]> {
  if (value === undefined) return { ok: true, value: [] };
  if (!Array.isArray(value)) return refuse(400, "bad_request", 'the field "modules" must be a list of paths');
  if (value.length > MAX_MODULES) {
    return refuse(413, "too_large", `a lease has at most ${MAX_MODULES} modules`);
  }
  const paths = new Set<string>();
  for (const item of value as unknown[]) {
    if (typeof item !== "string" || !isRepoPath(item)) {
      return refuse(
        400,
        "bad_request",
        `a module must be a path relative to the repository root: 1 to ${MAX_PATH_CHARS} characters, parts divided by "/", no "." or ".." part`,
      );
    }
    paths.add(item);
  }
  return { ok: true, value: [...paths].sort() };
}

/** Validate the JSON text of `POST .../leases`. It never throws. */
export function parseTakeBody(text: string): Result<TakeInput> {
  const object = parseObject(text);
  if (!object.ok) return object;
  const input = object.value;
  for (const name of Object.keys(input)) {
    if (!TAKE_FIELDS.has(name)) return refuse(400, "bad_request", "the request has an unknown field");
  }
  const key = input["key"];
  const family = typeof key === "string" ? keyFamily(key) : null;
  if (typeof key !== "string" || family === null) {
    return refuse(
      400,
      "bad_request",
      'the field "key" must be "issue:<N>", "review", "file:<path>" or "coordinator:main"',
    );
  }
  const kind = LEASE_KINDS.find((known) => known === input["kind"]);
  if (kind === undefined) {
    return refuse(
      400,
      "bad_request",
      'the field "kind" must be "work", "research", "review", "fixup", "file" or "coordinator"',
    );
  }
  const fits =
    family === "issue"
      ? kind === "work" || kind === "research" || kind === "review" || kind === "fixup"
      : family === "review"
        ? kind === "review"
        : family === "coordinator"
          ? kind === "coordinator"
          : kind === "file";
  if (!fits) {
    return refuse(
      400,
      "bad_request",
      "the kind does not fit the key: issue:<N> is work, research, review or fixup, review is review, file:<path> is file, coordinator:main is coordinator",
    );
  }
  const modules = parseModules(input["modules"]);
  if (!modules.ok) return modules;
  const start = parseStart(input, key);
  if (!start.ok) return start;
  if (family !== "issue" && modules.value.length > 0) {
    return refuse(400, "bad_request", "only an issue lease has modules");
  }
  const pr = input["pr"];
  const branch = input["branch"];
  if (branch !== undefined && family !== "issue") {
    return refuse(400, "bad_request", 'only an issue lease has "branch"');
  }
  if (branch !== undefined && !isBranch(branch)) {
    return refuse(
      400,
      "bad_request",
      'the field "branch" must be a branch name: 1 to 200 characters of A-Z a-z 0-9 . _ / -, no ".." and no "//"',
    );
  }
  if (family === "review") {
    if (!isPrNumber(pr)) {
      return refuse(400, "bad_request", 'the review lock needs "pr": the number of the pull request');
    }
    return { ok: true, value: { key, kind, modules: [], pr, branch: null } };
  }
  // An issue lease (NeoTech/agent-swarm#188) and a file lease (NeoTech/agent-swarm#425: `file:pr/<N>` of the
  // agent that drives PR N) can name a pull request. It is a link, not the identity of the lease.
  if (family === "coordinator" && pr !== undefined) {
    return refuse(400, "bad_request", 'only the review lock, an issue lease and a file lease have "pr"');
  }
  if (pr !== undefined && !isPrNumber(pr)) {
    return refuse(400, "bad_request", 'the field "pr" must be the number of a pull request');
  }
  return {
    ok: true,
    value: {
      key,
      kind,
      modules: modules.value,
      pr: isPrNumber(pr) ? pr : null,
      branch: typeof branch === "string" ? branch : null,
      ...(start.value.startWithinMs === null ? {} : { startWithinMs: start.value.startWithinMs }),
      ...(start.value.started ? { started: true } : {}),
    },
  };
}

/** Validate the body of `POST .../heartbeat`: nothing, or an empty JSON object. It never throws. */
export function parseHeartbeatBody(text: string): Result<null> {
  if (text.trim() === "") return { ok: true, value: null };
  const object = parseObject(text);
  if (!object.ok) return object;
  if (Object.keys(object.value).length > 0) return refuse(400, "bad_request", "the heartbeat body must be {}");
  return { ok: true, value: null };
}

/** Decode and validate the key of `DELETE .../leases/<key>`. `segments` are the path parts after `leases`. */
export function parseKeyPath(segments: readonly string[]): Result<string> {
  const bad = refuse(400, "bad_request", "the lease key in the path is not valid: URL-encode the key");
  // A `/` of a file key must be `%2F`, so the key is exactly one path part.
  if (segments.length !== 1) return bad;
  let key: string;
  try {
    key = decodeURIComponent(segments[0] ?? "");
  } catch {
    return bad;
  }
  return keyFamily(key) === null ? bad : { ok: true, value: key };
}

/** The query of a release. Null: the request does not have the parameter. */
export interface ReleaseQuery {
  /** Why the lease ends. A coordinator must say it for the lease of a different agent. */
  reason: string | null;
  /** The lease that the caller means: a lease of the key with a different id stays (NeoTech/agent-swarm#566). */
  leaseId: string | null;
}

/** True for a text with the form of a lease id: that of a new lease, or of a lease from a backup. */
export function isLeaseId(value: unknown): value is string {
  return typeof value === "string" && /^[A-Za-z0-9_-]{1,100}$/.test(value);
}

/** Read the query of `DELETE .../leases/<key>`: at most one `reason` and at most one `lease_id`. */
export function parseReleaseQuery(params: URLSearchParams): Result<ReleaseQuery> {
  const names = [...params.keys()];
  if (new Set(names).size !== names.length || names.some((name) => name !== "reason" && name !== "lease_id"))
    return refuse(
      400,
      "bad_request",
      'a release takes only the query parameters "reason" and "lease_id", each one time',
    );
  const reason = params.get("reason");
  const leaseId = params.get("lease_id");
  if (leaseId !== null && !isLeaseId(leaseId))
    return refuse(400, "bad_request", "the lease_id must be 1 to 100 characters of A-Z a-z 0-9 _ -");
  if (reason !== null && !isReason(reason)) {
    return refuse(
      400,
      "bad_request",
      `the reason must be one line of 1 to ${MAX_REASON_CHARS} characters with no token`,
    );
  }
  return { ok: true, value: { reason, leaseId } };
}
